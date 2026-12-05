//! `names chunk`: store a file permanently in LEZ transactions (`lez-chunk`), and read it back.
//!
//! `put` cuts the file into raw pieces (`lez_chunk_core`, 64 KiB by default), sends up to 8 piece
//! transactions concurrently to the `lez-chunk` program (advancing the account nonce locally and
//! waiting for each batch together), then sends a manifest transaction listing the piece
//! transactions. The file's address is a `lez-chunk` CID (CIDv1, multicodec `0x300c01`, sha2-256
//! of the manifest transaction hash, base58btc with prefix `z`). `get` and `verify` accept a CID,
//! `lezchunk:<hex>`, or bare hex, read the manifest and every piece back via `getTransaction` (no
//! wallet needed), and verify every leaf hash, the Merkle root, and the whole file's SHA-256.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use clap::Subcommand;
use common::{HashType, block::Block, transaction::LeeTransaction};
use lee::{
    PublicTransaction, Simulation,
    privacy_preserving_transaction::circuit::ProgramCatalog,
    program::Program,
    public_transaction::{Message as TxMessage, WitnessSet},
    simulate_public_transaction,
};
use lee_core::{
    account::{AccountId, Actor, Nonce},
    execution_state::Authority,
};
use lez_chunk_core::{
    DEFAULT_PIECE_SIZE, FORMAT_VERSION, Instruction, Manifest, PieceData, build_bundle,
    decode_cid, encode_cid, hex_decode_32, hex_encode, validate_manifest, verify_and_reassemble,
};
use sequencer_service_rpc::RpcClient;
use wallet::{
    AccountIdentity, AccountMention, FeeParams, WalletCore, WalletSequencerClient as _,
    config::WalletConfigOverrides,
    max_fee_for,
    program_facades::program_loader::ProgramLoader,
};

use crate::network::Network;
use crate::prover;
use crate::rpc::Rpc;

/// Legacy address prefix for stored files (`lezchunk:<64 lowercase hex>`), still accepted on read.
pub const ADDRESS_PREFIX: &str = "lezchunk:";

/// Environment variable overriding the `lez-chunk` program ID from the network profile.
pub const PROGRAM_ENV: &str = "LEZ_CHUNK_PROGRAM";

/// Measured cycles for a full 64 KiB `Piece` transaction on LEZ v0.4.1 (~284k cycles),
/// used when running without a compatible local `r0vm`.
const PIECE_UNCHECKED_CYCLES: u64 = 300_000;

/// Measured cycles for a `Manifest` transaction on LEZ v0.4.1, used without a compatible `r0vm`.
const MANIFEST_UNCHECKED_CYCLES: u64 = 200_000;

/// Sends of one transaction (or stalled batch rounds) before giving up.
const SEND_TRIES: usize = 3;

/// Maximum piece transactions sent concurrently before waiting for block inclusion.
pub const MAX_IN_FLIGHT: usize = 15;

/// Interval in seconds between batch inclusion polls.
const BATCH_POLL_INTERVAL_S: u64 = 3;

/// Minimum seconds to wait for a batch of pieces to land in blocks before retrying unconfirmed ones.
const BATCH_WAIT_S: u64 = 240;

#[derive(Subcommand, Debug, Clone)]
pub enum ChunkCommand {
    /// Store a file permanently on LEZ: one transaction per piece, then the manifest.
    Put {
        /// File to store on LEZ.
        file: PathBuf,
        /// Public account that signs and pays (defaults to this wallet's main public account).
        #[arg(long)]
        from: Option<String>,
        /// MIME type recorded in the manifest (guessed from extension when omitted).
        #[arg(long)]
        mime: Option<String>,
        /// Piece size in bytes (at most 65536).
        #[arg(long, default_value_t = DEFAULT_PIECE_SIZE)]
        piece_size: u32,
        /// Print one JSON progress line per piece, manifest and completion.
        #[arg(long)]
        json: bool,
        /// Where progress is kept so an interrupted put resumes (default: <file>.lezchunk.json).
        #[arg(long)]
        state: Option<PathBuf>,
        /// Simulate the first piece and print the cost, without sending.
        #[arg(long)]
        dry_run: bool,
    },
    /// Read a file back by its CID, `lezchunk:<hex>`, or bare hex address, verify it, and write it to `-o`.
    Get {
        /// File address (CID `z...`, `lezchunk:<64 hex>`, or `<64 hex>`).
        address: String,
        /// Output file path.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Read a file back by its CID, `lezchunk:<hex>`, or bare hex address and verify it without writing a file.
    Verify {
        /// File address (CID `z...`, `lezchunk:<64 hex>`, or `<64 hex>`).
        address: String,
    },
}

/// Parses a `lez-chunk` CID (`z...`), `lezchunk:<64 hex>`, `0x<64 hex>`, or bare `<64 hex>` address.
pub fn parse_address(input: &str) -> Result<HashType> {
    let trimmed = input.trim();
    if trimmed.starts_with('z') {
        let bytes = decode_cid(trimmed).map_err(|e| anyhow!("{input}: {e}"))?;
        return Ok(HashType(bytes));
    }
    let stripped = if trimmed.len() >= ADDRESS_PREFIX.len()
        && trimmed[..ADDRESS_PREFIX.len()].eq_ignore_ascii_case(ADDRESS_PREFIX)
    {
        &trimmed[ADDRESS_PREFIX.len()..]
    } else {
        trimmed
    };
    let bytes = hex_decode_32(stripped).map_err(|e| anyhow!("{input}: {e}"))?;
    Ok(HashType(bytes))
}

/// Formats a manifest transaction hash as a `lez-chunk` CID (`z...`).
pub fn format_address(hash: &HashType) -> String {
    encode_cid(&hash.0)
}

/// Whether a simulation failure message indicates a local `r0vm` / `risc0-zkvm` problem
/// (missing binary, version mismatch, failed server start) rather than a program refusal.
pub fn is_r0vm_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("r0vm") || lower.contains("risc0-zkvm")
}

/// Whether `error` (anywhere in its chain) came from the local `r0vm` / `risc0-zkvm` setup.
pub fn is_r0vm_error(error: &anyhow::Error) -> bool {
    is_r0vm_message(&format!("{error:#}"))
}

/// Returns up to `max_in_flight` piece indices in `0..total` that are not yet confirmed on chain.
pub fn next_piece_batch(
    total: u32,
    confirmed: &std::collections::BTreeMap<u32, String>,
    max_in_flight: usize,
) -> Vec<u32> {
    let cap = max_in_flight.max(1);
    (0..total)
        .filter(|i| !confirmed.contains_key(i))
        .take(cap)
        .collect()
}

/// Returns `base + offset` for consecutive transactions signed from the same account.
pub fn advance_nonce(base: Nonce, offset: usize) -> Nonce {
    Nonce(base.0.saturating_add(offset as u128))
}

/// Clears any local nonce override on `Rpc` when dropped.
struct NonceGuard(Rpc);

impl Drop for NonceGuard {
    fn drop(&mut self) {
        self.0.set_nonce_override(None);
    }
}

/// Parses a public account ID, accepting either `Public/<id>` or a bare `<id>`.
fn parse_public_account(input: &str) -> Result<AccountId> {
    let trimmed = input.trim();
    if trimmed.starts_with("Private/") {
        bail!("lez-chunk requires a public account, got {trimmed}");
    }
    let bare = trimmed.strip_prefix("Public/").unwrap_or(trimmed);
    bare.parse().map_err(|_| anyhow!("{trimmed} is not a public account ID"))
}

/// Default resume state path for `file`: `<file>.lezchunk.json`.
pub fn default_state_path(file: &Path) -> PathBuf {
    let mut os = OsString::from(file.as_os_str());
    os.push(".lezchunk.json");
    PathBuf::from(os)
}

/// Guesses a MIME media type from `path`'s extension when `--mime` is omitted.
pub fn guess_mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("csv") => "text/csv; charset=utf-8",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("zip") => "application/zip",
        Some("gz") => "application/gzip",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Resolves the `lez-chunk` program ID from `LEZ_CHUNK_PROGRAM` or the network profile.
fn resolve_program(net: &Network) -> Result<Option<AccountId>> {
    if let Ok(env_id) = std::env::var(PROGRAM_ENV) {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            return parse_public_account(trimmed).map(Some);
        }
    }
    match net.lez_chunk.as_deref() {
        Some(id) => parse_public_account(id)
            .with_context(|| format!("programs.lez_chunk in the network profile {} isn't an account id", net.source))
            .map(Some),
        None => Ok(None),
    }
}

/// Dispatches `names chunk <put|get|verify>`.
pub async fn run(
    command: ChunkCommand,
    rpc_url: &str,
    net: &Network,
    overrides: Option<WalletConfigOverrides>,
) -> Result<()> {
    let expected_program = resolve_program(net)?;
    match command {
        ChunkCommand::Put { file, from, mime, piece_size, json, state, dry_run } => {
            let program = expected_program.ok_or_else(|| {
                anyhow!(
                    "the network profile {} names no lez_chunk program: set {PROGRAM_ENV} or add programs.lez_chunk to the profile",
                    net.source
                )
            })?;
            let state_path = state.unwrap_or_else(|| default_state_path(&file));
            let mime = mime.unwrap_or_else(|| guess_mime(&file).to_owned());
            put(&file, from.as_deref(), &mime, piece_size, json, &state_path, dry_run, program, overrides).await
        }
        ChunkCommand::Get { address, out } => {
            let hash = parse_address(&address)?;
            let (manifest, bytes) = fetch(rpc_url, expected_program, hash).await?;
            std::fs::write(&out, &bytes).with_context(|| format!("writing {}", out.display()))?;
            println!(
                "ok: {} ({} bytes, {} pieces) written to {}",
                manifest.filename,
                bytes.len(),
                manifest.total,
                out.display()
            );
            Ok(())
        }
        ChunkCommand::Verify { address } => {
            let hash = parse_address(&address)?;
            let (manifest, bytes) = fetch(rpc_url, expected_program, hash).await?;
            println!(
                "ok: {} ({} bytes, {} pieces), root {}, sha256 {}",
                manifest.filename,
                bytes.len(),
                manifest.total,
                hex_encode(&manifest.root),
                hex_encode(&manifest.file_sha256)
            );
            Ok(())
        }
    }
}

// --- reads ----------------------------------------------------------------------------------

/// The lez-chunk instruction carried by transaction `hash`, with the program it was sent to.
async fn instruction_of(rpc: &Rpc, hash: HashType) -> Result<(Instruction, AccountId, u64)> {
    let (tx, block) = RpcClient::get_transaction(rpc, hash)
        .await
        .context("getTransaction")?
        .ok_or_else(|| anyhow!("transaction {} is not on the chain", hex_encode(&hash.0)))?;
    let LeeTransaction::Public(tx) = tx else {
        bail!("transaction {} is not a public transaction", hex_encode(&hash.0));
    };
    let root = &tx.message().execution.root;
    let instruction: Instruction = borsh::from_slice(&root.message)
        .map_err(|_| anyhow!("transaction {} does not carry a lez-chunk instruction", hex_encode(&hash.0)))?;
    Ok((instruction, root.to.program_account_id, block))
}

/// Reads the manifest and every piece, verifies them all, and returns `(manifest, raw_bytes)`.
async fn fetch(rpc_url: &str, expected_program: Option<AccountId>, manifest_hash: HashType) -> Result<(Manifest, Vec<u8>)> {
    let rpc = Rpc::new(rpc_url, None)?;
    let (instruction, program, _) = instruction_of(&rpc, manifest_hash).await?;
    let Instruction::Manifest(manifest) = instruction else {
        bail!("{} is a piece, not a manifest", hex_encode(&manifest_hash.0));
    };
    if let Some(expected) = expected_program {
        if program != expected {
            bail!(
                "{} was sent to program {program}, not {expected}",
                hex_encode(&manifest_hash.0)
            );
        }
    }
    validate_manifest(&manifest).map_err(|e| anyhow!("manifest: {e}"))?;
    let mut pieces = Vec::with_capacity(manifest.piece_txs.len());
    for (i, piece_hash) in manifest.piece_txs.iter().enumerate() {
        let (instruction, to, _) = instruction_of(&rpc, HashType(*piece_hash)).await?;
        if to != program {
            bail!("piece {i} was sent to program {to}, not the manifest's {program}");
        }
        pieces.push(PieceData::from_instruction(instruction).map_err(|e| anyhow!("piece {i}: {e}"))?);
    }
    let bytes = verify_and_reassemble(&manifest, &pieces).map_err(|e| anyhow!("check failed: {e}"))?;
    Ok((manifest, bytes))
}

// --- put & resume state ---------------------------------------------------------------------

/// Progress of one `put`, so an interrupted upload resumes where it stopped.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct PutState {
    pub root: String,
    pub piece_size: u32,
    /// Piece index → included transaction hash (64 lowercase hex).
    pub sent: std::collections::BTreeMap<u32, String>,
    pub manifest: Option<String>,
}

/// Loads an existing resume state file or initializes a fresh one; fails if the file belongs
/// to a different payload root or piece size.
pub fn load_state(path: &Path, root: &str, piece_size: u32) -> Result<PutState> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let state: PutState = serde_json::from_slice(&bytes)
                .with_context(|| format!("reading {}", path.display()))?;
            if state.root != root || state.piece_size != piece_size {
                bail!("{} is for another file or piece size; move it away to start over", path.display());
            }
            Ok(state)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(PutState { root: root.to_owned(), piece_size, ..Default::default() })
        }
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

/// Saves resume state atomically (write temp file, rename) so a crash never leaves half-JSON.
pub fn save_state(path: &Path, state: &PutState) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(state)?;
    let mut tmp = OsString::from(path.as_os_str());
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, &bytes).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("updating {}", path.display()))?;
    Ok(())
}

/// Emits one flushed JSON line to stdout.
fn emit_json(value: &serde_json::Value) {
    println!("{value}");
    let _ = std::io::stdout().flush();
}

async fn actor_state(wallet: &WalletCore<Rpc>, account: AccountId, program: AccountId) -> Result<Vec<u8>> {
    let view = wallet
        .get_account_view(Actor::new(account, program))
        .await
        .context("reading from the sequencer")?;
    Ok(view.map_or_else(Vec::new, |found| found.data.actor_state(program).to_vec()))
}

/// Runs the transaction against current chain state without sending it. Returns cycles.
async fn simulate(
    wallet: &WalletCore<Rpc>,
    mentions: &[AccountMention],
    message: &[u8],
    program: (AccountId, Program),
) -> Result<u64> {
    prover::to_run()?;
    let actors: Vec<Actor> = mentions.iter().map(AccountMention::actor).collect();
    let mut states = std::collections::HashMap::new();
    for actor in &actors {
        states.insert(*actor, actor_state(wallet, actor.account_id, actor.program_account_id).await?.into());
    }
    let signers: Vec<AccountId> = mentions
        .iter()
        .filter(|m| m.authorizes && m.identity.public_account_id().is_some())
        .map(|m| m.identity.account_id())
        .filter(|a| wallet.get_account_initial_key(*a).is_some())
        .collect();
    let nonces = wallet.get_accounts_nonces(&signers).await?;
    let public_actors = mentions.iter().map(|m| {
        let authority = if m.authorizes && signers.contains(&m.identity.account_id()) {
            Authority::Signer
        } else {
            Authority::None
        };
        (m.actor(), authority)
    });
    let tx = TxMessage::new(
        actors[0],
        message.to_vec(),
        public_actors,
        signers.iter().copied().zip(nonces).collect(),
        None,
        Vec::new(),
    );
    let tx = PublicTransaction::new(tx, WitnessSet::from_raw_parts(Vec::new()));
    let simulation = Simulation { public_actor_states: states, admitted_accounts: None };
    let catalog: ProgramCatalog = std::iter::once(program).collect();
    let budget = RpcClient::get_fee_state(wallet.client()).await?.max_gas_exec;
    let (cycles, result) = tokio::task::spawn_blocking(move || {
        crate::quietly(|| simulate_public_transaction(&tx, &simulation, &catalog, budget))
    })
    .await?;
    result.map_err(|e| anyhow!("refused: {e}"))?;
    Ok(cycles)
}

/// Waits for `hash` to be included and verifies it did not revert.
async fn finish(wallet: &WalletCore<Rpc>, hash: HashType) -> Result<(u64, Option<u128>)> {
    let polled = tokio::time::timeout(
        std::time::Duration::from_secs(crate::INCLUSION_WAIT_S.max(180)),
        wallet.poll_transaction(hash),
    )
    .await;
    let (_, block_id) = match polled {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => return Err(anyhow!(crate::not_included(hash, None))).context(error.to_string()),
        Err(_) => bail!(crate::not_included(hash, Some(crate::INCLUSION_WAIT_S.max(180)))),
    };
    let block = wallet
        .get_block(block_id)
        .await?
        .ok_or_else(|| anyhow!("block {block_id} is missing"))?;
    let reverted = block
        .body
        .transactions
        .iter()
        .position(|t| t.hash() == hash)
        .is_some_and(|p| block.body.is_reverted(p));
    if reverted {
        bail!(
            "{} was included in block {block_id} but reverted; its fee was charged",
            hex_encode(&hash.0)
        );
    }
    Ok((block_id, crate::landed_in(&block, &hash).and_then(|landed| landed.fee)))
}

/// Measures execution cycles via local simulation when `prover::can_run()`, falling back to
/// `unchecked_cycles` if the local `r0vm` / `risc0-zkvm` installation is missing or incompatible.
/// A refusal by the program itself still returns `Err`.
async fn measure_cycles(
    wallet: &WalletCore<Rpc>,
    mentions: &[AccountMention],
    message: &[u8],
    program: (AccountId, Program),
    unchecked_cycles: u64,
) -> Result<(u64, u64)> {
    if prover::can_run() {
        match simulate(wallet, mentions, message, program).await {
            Ok(cycles) => return Ok((cycles, crate::gas_limit_for(cycles))),
            Err(error) if is_r0vm_error(&error) => {
                eprintln!(
                    "local r0vm simulation unavailable ({error:#}); using measured cycles ({unchecked_cycles})"
                );
                return Ok((unchecked_cycles, crate::unchecked_limit(unchecked_cycles)));
            }
            Err(error) => return Err(error),
        }
    }
    Ok((unchecked_cycles, crate::unchecked_limit(unchecked_cycles)))
}

/// Simulates (when `prover::can_run()`, with r0vm fallback), sends, and waits for one
/// transaction carrying `instruction`. Returns `(hash, block, cycles, block_fee)`.
async fn send_one(
    wallet: &mut WalletCore<Rpc>,
    from: AccountId,
    program: (AccountId, Program),
    instruction: &Instruction,
) -> Result<(HashType, u64, u64, Option<u128>)> {
    let message = borsh::to_vec(instruction)?;
    let mentions = vec![AccountIdentity::Public(from).select_program_actor_state(program.0)];
    let unchecked_cycles = match instruction {
        Instruction::Piece { .. } => PIECE_UNCHECKED_CYCLES,
        Instruction::Manifest(_) => MANIFEST_UNCHECKED_CYCLES,
    };
    let mut last = anyhow!("not sent");
    for attempt in 1..=SEND_TRIES {
        wallet.client().set_nonce_override(None);
        let (cycles, limit) =
            match measure_cycles(wallet, &mentions, &message, program.clone(), unchecked_cycles).await {
                Ok(measured) => measured,
                Err(e) => {
                    last = e.context("measuring the fee");
                    eprintln!("  attempt {attempt} failed: {last:#}");
                    continue;
                }
            };
        wallet.set_fee_params(FeeParams {
            gas_limit: Some(limit),
            max_fee: Some(max_fee_for(limit)),
            ..Default::default()
        });
        let sent = wallet.send_pub_tx(mentions.clone(), 0, message.clone()).await;
        wallet.set_fee_params(FeeParams::default());
        match sent {
            Ok(hash) => match finish(wallet, hash).await {
                Ok((block, fee)) => return Ok((hash, block, cycles, fee)),
                Err(e) => last = e,
            },
            Err(e) => last = anyhow!("the sequencer refused it: {e:?}"),
        }
        eprintln!("  attempt {attempt} failed: {last}");
    }
    Err(last)
}

#[allow(clippy::too_many_arguments)]
async fn put(
    file: &Path,
    from: Option<&str>,
    mime: &str,
    piece_size: u32,
    json_out: bool,
    state_path: &Path,
    dry_run: bool,
    program_id: AccountId,
    overrides: Option<WalletConfigOverrides>,
) -> Result<()> {
    let data = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let bundle = build_bundle(&data, piece_size).map_err(|e| anyhow!(e))?;
    let root_hex = hex_encode(&bundle.root);
    let filename = file
        .file_name()
        .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());

    let from = match from {
        Some(spec) => parse_public_account(spec)?,
        None => crate::default_public_account()?,
    };

    let mut wallet = crate::open_wallet(overrides, !dry_run, false).await?;
    if wallet.get_account_initial_key(from).is_none() {
        bail!("this wallet holds no key for Public/{from}");
    }
    let bytecode = ProgramLoader(&wallet)
        .program(program_id)
        .await
        .context("reading the lez-chunk program from the sequencer")?
        .ok_or_else(|| anyhow!("{program_id} is not a deployed program"))?;
    let program = (program_id, bytecode);

    if dry_run {
        let first = Instruction::Piece {
            root: bundle.root,
            index: 0,
            total: bundle.total,
            data: bundle.pieces[0].clone(),
        };
        let message = borsh::to_vec(&first)?;
        let mentions = vec![AccountIdentity::Public(from).select_program_actor_state(program.0)];
        let (cycles, _) =
            measure_cycles(&wallet, &mentions, &message, program.clone(), PIECE_UNCHECKED_CYCLES)
                .await?;
        let quote = RpcClient::get_fee_state(wallet.client()).await?;
        let stor_fee = message.len() as u128 * u128::from(quote.base_fee_stor);
        let exec_fee = u128::from(cycles) * u128::from(quote.base_fee_exec);
        let piece_fee = stor_fee.saturating_add(exec_fee);
        let total_fee = piece_fee.saturating_mul(u128::from(bundle.total).saturating_add(1));
        if json_out {
            emit_json(&serde_json::json!({
                "event": "dry_run",
                "filename": filename,
                "mime": mime,
                "total_size": bundle.total_size,
                "piece_size": bundle.piece_size,
                "total": bundle.total,
                "root": root_hex,
                "piece0_bytes": message.len(),
                "piece0_cycles": cycles,
                "estimated_piece_fee": piece_fee.to_string(),
                "estimated_total_fee": total_fee.to_string(),
            }));
        } else {
            println!("{filename}: {} bytes → {} pieces, root {root_hex}", bundle.total_size, bundle.total);
            println!(
                "piece 0: {} message bytes, {cycles} cycles; fee ≈ {} storage + {} execution (base fees {} / {})",
                message.len(),
                stor_fee,
                exec_fee,
                quote.base_fee_stor,
                quote.base_fee_exec
            );
            println!("dry run: nothing sent");
        }
        return Ok(());
    }

    if json_out {
        emit_json(&serde_json::json!({
            "event": "start",
            "filename": filename,
            "mime": mime,
            "total_size": bundle.total_size,
            "piece_size": bundle.piece_size,
            "total": bundle.total,
            "root": root_hex,
        }));
    } else {
        println!("{filename}: {} bytes → {} pieces, root {root_hex}", bundle.total_size, bundle.total);
    }

    let mut state = load_state(state_path, &root_hex, piece_size)?;
    let balance_before = wallet.get_account_balance(from).await.ok();
    // About 2.8M LEZ per full piece today (storage + execution): refuse before sending anything when the
    // account clearly can't pay for what is still to send, so an upload never stops halfway for money.
    let to_send = u128::from(bundle.total).saturating_sub(state.sent.len() as u128) + 1;
    let needed = to_send * 3_000_000;
    if let Some(balance) = balance_before {
        if balance < needed {
            anyhow::bail!("{from} holds {balance} LEZ; storing this file needs about {needed} ({to_send} transactions). Add LEZ and try again; nothing was sent");
        }
    }
    let mut summed_fees: u128 = 0;

    // Emit resumed progress for pieces already confirmed in blocks from a previous run.
    let resumed_count = u32::try_from(state.sent.len()).unwrap_or(bundle.total);
    for (i, piece) in bundle.pieces.iter().enumerate() {
        let index = u32::try_from(i)?;
        if let Some(existing) = state.sent.get(&index) {
            let piece_num = index + 1;
            if json_out {
                emit_json(&serde_json::json!({
                    "event": "piece",
                    "index": index,
                    "piece": piece_num,
                    "total": bundle.total,
                    "sent": resumed_count,
                    "in_block": resumed_count,
                    "bytes": piece.len(),
                    "tx": existing,
                    "resumed": true,
                }));
            } else {
                println!("piece {piece_num}/{}: already in {existing}", bundle.total);
            }
        }
    }

    // Measure piece cycles once using the first unsent piece (largest remaining piece);
    // local r0vm failures fall back to PIECE_UNCHECKED_CYCLES while program refusals still stop.
    let first_unsent = next_piece_batch(bundle.total, &state.sent, 1).into_iter().next();
    if let Some(sample_idx) = first_unsent {
        let mentions = vec![AccountIdentity::Public(from).select_program_actor_state(program.0)];
        let sample_ix = Instruction::Piece {
            root: bundle.root,
            index: sample_idx,
            total: bundle.total,
            data: bundle.pieces[sample_idx as usize].clone(),
        };
        let sample_msg = borsh::to_vec(&sample_ix)?;
        let (piece_cycles, piece_limit) = measure_cycles(
            &wallet,
            &mentions,
            &sample_msg,
            program.clone(),
            PIECE_UNCHECKED_CYCLES,
        )
        .await?;

        // Send pieces in concurrent batches of up to MAX_IN_FLIGHT, incrementing the local
        // account nonce without waiting between pieces, then polling all in-flight pieces
        // together. On any refusal or timeout, re-read the on-chain nonce and resend only
        // pieces not yet confirmed in a block.
        let mut stalled_rounds: usize = 0;
        let mut last_error: Option<anyhow::Error> = None;

        loop {
            let batch = next_piece_batch(bundle.total, &state.sent, MAX_IN_FLIGHT);
            if batch.is_empty() {
                break;
            }

            wallet.client().set_nonce_override(None);
            let nonces = wallet
                .get_accounts_nonces(&[from])
                .await
                .context("reading account nonce before sending pieces")?;
            let base_nonce = *nonces
                .first()
                .ok_or_else(|| anyhow!("missing nonce for Public/{from}"))?;

            let mut in_flight: Vec<(u32, HashType)> = Vec::with_capacity(batch.len());
            let mut send_refused: Option<anyhow::Error> = None;

            {
                let rpc_handle = wallet.client().clone();
                let _guard = NonceGuard(rpc_handle.clone());
                wallet.set_fee_params(FeeParams {
                    gas_limit: Some(piece_limit),
                    max_fee: Some(max_fee_for(piece_limit)),
                    ..Default::default()
                });
                for (offset, &index) in batch.iter().enumerate() {
                    let instruction = Instruction::Piece {
                        root: bundle.root,
                        index,
                        total: bundle.total,
                        data: bundle.pieces[index as usize].clone(),
                    };
                    let message = borsh::to_vec(&instruction)?;
                    let nonce = advance_nonce(base_nonce, offset);
                    rpc_handle.set_nonce_override(Some((from, nonce)));
                    match wallet.send_pub_tx(mentions.clone(), 0, message).await {
                        Ok(hash) => {
                            in_flight.push((index, hash));
                            let confirmed_now = u32::try_from(state.sent.len()).unwrap_or(bundle.total);
                            let sent_now = confirmed_now.saturating_add(u32::try_from(in_flight.len()).unwrap_or(0));
                            let piece_num = index + 1;
                            let hash_hex = hex_encode(&hash.0);
                            if json_out {
                                emit_json(&serde_json::json!({
                                    "event": "sent",
                                    "index": index,
                                    "piece": piece_num,
                                    "total": bundle.total,
                                    "sent": sent_now,
                                    "in_block": confirmed_now,
                                    "tx": hash_hex,
                                }));
                            } else {
                                println!(
                                    "piece {piece_num}/{}: submitted {hash_hex} ({sent_now} of {} sent, {confirmed_now} in a block)",
                                    bundle.total,
                                    bundle.total
                                );
                            }
                        }
                        Err(error) => {
                            let err = anyhow!(
                                "piece {}/{}: the sequencer refused it: {error:?}",
                                index + 1,
                                bundle.total
                            );
                            eprintln!("  {err}");
                            send_refused = Some(err);
                            break;
                        }
                    }
                }
                wallet.set_fee_params(FeeParams::default());
            }

            if in_flight.is_empty() {
                stalled_rounds += 1;
                let err = send_refused
                    .unwrap_or_else(|| anyhow!("no pieces were accepted by the sequencer"));
                last_error = Some(err);
                if stalled_rounds >= SEND_TRIES {
                    return Err(last_error.unwrap());
                }
                tokio::time::sleep(std::time::Duration::from_secs(BATCH_POLL_INTERVAL_S)).await;
                continue;
            }

            let confirmed_before = state.sent.len();
            let wait_secs = crate::INCLUSION_WAIT_S.max(BATCH_WAIT_S);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_secs);
            let mut pending = in_flight;
            let mut revert_error: Option<anyhow::Error> = None;

            while !pending.is_empty() {
                let mut blocks: std::collections::BTreeMap<u64, Block> =
                    std::collections::BTreeMap::new();
                let mut still_pending: Vec<(u32, HashType)> = Vec::with_capacity(pending.len());
                let mut remaining_in_flight = u32::try_from(pending.len()).unwrap_or(0);

                for (index, hash) in pending {
                    let found = match RpcClient::get_transaction(wallet.client(), hash).await {
                        Ok(found) => found,
                        Err(error) => {
                            eprintln!("  poll error for piece {}/{}: {error}", index + 1, bundle.total);
                            still_pending.push((index, hash));
                            continue;
                        }
                    };
                    let Some((_tx, block_id)) = found else {
                        still_pending.push((index, hash));
                        continue;
                    };
                    if !blocks.contains_key(&block_id) {
                        match wallet.get_block(block_id).await {
                            Ok(Some(b)) => {
                                blocks.insert(block_id, b);
                            }
                            Ok(None) | Err(_) => {
                                still_pending.push((index, hash));
                                continue;
                            }
                        }
                    }
                    let block = blocks.get(&block_id).expect("just inserted");
                    remaining_in_flight = remaining_in_flight.saturating_sub(1);
                    let reverted = block
                        .body
                        .transactions
                        .iter()
                        .position(|t| t.hash() == hash)
                        .is_some_and(|p| block.body.is_reverted(p));
                    let hash_hex = hex_encode(&hash.0);
                    let piece_num = index + 1;
                    if reverted {
                        let err = anyhow!(
                            "piece {piece_num}/{} ({hash_hex}) was included in block {block_id} but reverted; its fee was charged",
                            bundle.total
                        );
                        eprintln!("  {err}");
                        revert_error = Some(err);
                        continue;
                    }
                    if let Some(paid) = crate::landed_in(block, &hash).and_then(|landed| landed.fee) {
                        summed_fees = summed_fees.saturating_add(paid);
                    }
                    state.sent.insert(index, hash_hex.clone());
                    save_state(state_path, &state)?;
                    let confirmed_now = u32::try_from(state.sent.len()).unwrap_or(bundle.total);
                    let sent_now = confirmed_now.saturating_add(remaining_in_flight);
                    let piece_len = bundle.pieces[index as usize].len();
                    if json_out {
                        emit_json(&serde_json::json!({
                            "event": "piece",
                            "index": index,
                            "piece": piece_num,
                            "total": bundle.total,
                            "sent": sent_now,
                            "in_block": confirmed_now,
                            "bytes": piece_len,
                            "tx": hash_hex,
                            "block": block_id,
                            "cycles": piece_cycles,
                            "resumed": false,
                        }));
                    } else {
                        println!(
                            "piece {piece_num}/{}: {} bytes in block {block_id} ({piece_cycles} cycles), tx {hash_hex}",
                            bundle.total,
                            piece_len
                        );
                    }
                }

                pending = still_pending;
                if pending.is_empty() {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    let missing: Vec<String> =
                        pending.iter().map(|(i, _)| (i + 1).to_string()).collect();
                    let err = anyhow!(
                        "pieces [{}] were not included within {wait_secs}s; re-reading nonce to retry",
                        missing.join(", ")
                    );
                    eprintln!("  {err}");
                    last_error = Some(err);
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(BATCH_POLL_INTERVAL_S)).await;
            }

            if state.sent.len() > confirmed_before {
                stalled_rounds = 0;
            } else {
                stalled_rounds += 1;
                if let Some(err) = revert_error.or(send_refused) {
                    last_error = Some(err);
                }
                if stalled_rounds >= SEND_TRIES {
                    return Err(last_error.unwrap_or_else(|| {
                        anyhow!("pieces did not land in a block after {SEND_TRIES} attempts")
                    }));
                }
            }
        }
    }

    let piece_txs = (0..bundle.total)
        .map(|i| parse_address(&state.sent[&i]).map(|h| h.0))
        .collect::<Result<Vec<_>>>()?;
    let manifest = Manifest {
        version: FORMAT_VERSION,
        root: bundle.root,
        total_size: bundle.total_size,
        piece_size: bundle.piece_size,
        total: bundle.total,
        file_sha256: bundle.file_sha256,
        filename: filename.clone(),
        mime: mime.to_owned(),
        piece_txs,
    };
    validate_manifest(&manifest).map_err(|e| anyhow!("manifest: {e}"))?;

    let manifest_hash = if let Some(existing) = &state.manifest {
        let hash = parse_address(existing)?;
        if json_out {
            emit_json(&serde_json::json!({
                "event": "manifest",
                "tx": hex_encode(&hash.0),
                "resumed": true,
            }));
        } else {
            println!("manifest: already in {}", hex_encode(&hash.0));
        }
        hash
    } else {
        let (hash, block, cycles, fee) =
            send_one(&mut wallet, from, program.clone(), &Instruction::Manifest(manifest))
                .await
                .context("manifest")?;
        if let Some(paid) = fee {
            summed_fees = summed_fees.saturating_add(paid);
        }
        let hash_hex = hex_encode(&hash.0);
        state.manifest = Some(hash_hex.clone());
        save_state(state_path, &state)?;
        if json_out {
            emit_json(&serde_json::json!({
                "event": "manifest",
                "tx": hash_hex,
                "block": block,
                "cycles": cycles,
                "resumed": false,
            }));
        } else {
            println!("manifest in block {block}, tx {hash_hex}");
        }
        hash
    };

    let balance_after = wallet.get_account_balance(from).await.ok();
    let fee_spent = match (balance_before, balance_after) {
        (Some(before), Some(after)) if before >= after => before - after,
        _ => summed_fees,
    };
    let manifest_hex = hex_encode(&manifest_hash.0);
    let cid = format_address(&manifest_hash);
    if json_out {
        emit_json(&serde_json::json!({
            "event": "done",
            "cid": cid,
            "hash": manifest_hex,
            "address": cid,
            "manifest": manifest_hex,
            "filename": filename,
            "mime": mime,
            "total": bundle.total,
            "total_size": bundle.total_size,
            "root": root_hex,
            "sha256": hex_encode(&bundle.file_sha256),
            "fee": fee_spent.to_string(),
        }));
    } else {
        println!("spent {fee_spent} LEZ in fees");
        println!("cid: {cid}");
        println!("read it back: names chunk get {cid} -o <file>");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    const SAMPLE_HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const VECTOR_HEX: &str = "582c077edf5fa6cef0ae8fcb53d6784d45f26560fff9a1d2003dfb6b802509e5";
    const VECTOR_CID: &str = "zz3MgqSM51NLftJAXR78DJxXHjVKvugoDyb1fcqPqWemgNZVEAxNp";

    #[test]
    fn address_parsing_accepts_cid_prefixed_0x_and_bare_hex() {
        let from_cid = parse_address(VECTOR_CID).unwrap();
        let from_prefixed = parse_address(&format!("lezchunk:{VECTOR_HEX}")).unwrap();
        let from_upper = parse_address(&format!("LEZCHUNK:{}", VECTOR_HEX.to_ascii_uppercase())).unwrap();
        let from_0x = parse_address(&format!("0x{VECTOR_HEX}")).unwrap();
        let from_bare = parse_address(VECTOR_HEX).unwrap();
        assert_eq!(from_cid, from_prefixed);
        assert_eq!(from_prefixed, from_upper);
        assert_eq!(from_upper, from_0x);
        assert_eq!(from_0x, from_bare);
        assert_eq!(format_address(&from_bare), VECTOR_CID);
        assert!(parse_address("lezchunk:abcd").is_err());
        assert!(parse_address("z1234").is_err());
        assert!(parse_address("not-hex").is_err());
    }

    #[test]
    fn r0vm_error_classifier_distinguishes_local_r0vm_from_program_refusal() {
        assert!(is_r0vm_message(
            "Your installation of the r0vm server is not compatible with this version of risc0-zkvm. r0vm server version: 3.0.5"
        ));
        assert!(is_r0vm_message("cannot run r0vm binary"));
        assert!(is_r0vm_message("RISC0-ZKVM prover mismatch"));
        assert!(is_r0vm_error(&anyhow!("local R0VM failed").context("simulation failed")));

        assert!(!is_r0vm_message("refused: Guest panicked: piece data must not be empty"));
        assert!(!is_r0vm_message("refused: empty file is refused"));
        assert!(!is_r0vm_message("the sequencer refused it: insufficient balance"));
        assert!(!is_r0vm_error(&anyhow!("refused: invalid manifest").context("piece 1/2")));
    }

    #[test]
    fn concurrent_piece_batches_cap_at_max_in_flight_and_skip_confirmed() {
        let mut confirmed = std::collections::BTreeMap::new();
        assert_eq!(next_piece_batch(20, &confirmed, MAX_IN_FLIGHT), (0..15).collect::<Vec<u32>>());

        // Pieces 0, 1, 3 confirmed on chain; 2 and 4..7 were not included and must be resent first.
        confirmed.insert(0, SAMPLE_HEX.to_owned());
        confirmed.insert(1, SAMPLE_HEX.to_owned());
        confirmed.insert(3, SAMPLE_HEX.to_owned());
        assert_eq!(next_piece_batch(20, &confirmed, MAX_IN_FLIGHT), vec![2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17]);

        for i in 0..20 {
            confirmed.insert(i, SAMPLE_HEX.to_owned());
        }
        assert!(next_piece_batch(20, &confirmed, MAX_IN_FLIGHT).is_empty());

        let base = Nonce(41);
        assert_eq!(advance_nonce(base, 0), Nonce(41));
        assert_eq!(advance_nonce(base, 7), Nonce(48));
    }

    #[test]
    fn state_file_roundtrips_and_refuses_mismatched_file() {
        let dir = std::env::temp_dir().join(format!("names-chunk-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("upload.lezchunk.json");

        let mut state = load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE).unwrap();
        assert!(state.sent.is_empty());
        assert_eq!(state.manifest, None);

        state.sent.insert(0, SAMPLE_HEX.to_owned());
        state.manifest = Some(SAMPLE_HEX.to_owned());
        save_state(&path, &state).unwrap();

        let reloaded = load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE).unwrap();
        assert_eq!(reloaded, state);

        // Another file root or piece size is refused rather than overwriting progress.
        assert!(load_state(&path, &"ff".repeat(32), DEFAULT_PIECE_SIZE).is_err());
        assert!(load_state(&path, SAMPLE_HEX, 4096).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_state_path_and_mime_guessing() {
        assert_eq!(
            default_state_path(Path::new("/tmp/photo.png")),
            PathBuf::from("/tmp/photo.png.lezchunk.json")
        );
        assert_eq!(
            default_state_path(Path::new("/tmp/README")),
            PathBuf::from("/tmp/README.lezchunk.json")
        );
        assert_eq!(guess_mime(Path::new("cat.PNG")), "image/png");
        assert_eq!(guess_mime(Path::new("doc.pdf")), "application/pdf");
        assert_eq!(guess_mime(Path::new("notes.txt")), "text/plain; charset=utf-8");
        assert_eq!(guess_mime(Path::new("blob.unknown")), "application/octet-stream");
    }

    #[test]
    fn public_account_parser_refuses_private() {
        assert!(parse_public_account("Private/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE").is_err());
        assert_eq!(
            parse_public_account("Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE").unwrap(),
            parse_public_account("G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE").unwrap()
        );
    }

    #[test]
    fn cli_parses_chunk_subcommands() {
        let cli = crate::Cli::try_parse_from([
            "names",
            "chunk",
            "put",
            "/tmp/a.png",
            "--from",
            "Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE",
            "--mime",
            "image/png",
            "--piece-size",
            "32768",
            "--json",
            "--state",
            "/tmp/a.state.json",
            "--dry-run",
        ])
        .unwrap();
        assert!(crate::runs_off_home(&cli.command));
        match cli.command {
            crate::Command::Chunk(ChunkCommand::Put { file, from, mime, piece_size, json, state, dry_run }) => {
                assert_eq!(file, PathBuf::from("/tmp/a.png"));
                assert_eq!(from.as_deref(), Some("Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE"));
                assert_eq!(mime.as_deref(), Some("image/png"));
                assert_eq!(piece_size, 32768);
                assert!(json);
                assert_eq!(state, Some(PathBuf::from("/tmp/a.state.json")));
                assert!(dry_run);
            }
            _ => panic!("expected chunk put"),
        }

        let get = crate::Cli::try_parse_from([
            "names",
            "chunk",
            "get",
            &format!("lezchunk:{SAMPLE_HEX}"),
            "-o",
            "/tmp/out.bin",
        ])
        .unwrap();
        assert!(matches!(get.command, crate::Command::Chunk(ChunkCommand::Get { .. })));

        let get_cid = crate::Cli::try_parse_from(["names", "chunk", "get", VECTOR_CID, "-o", "/tmp/out.bin"]).unwrap();
        assert!(matches!(get_cid.command, crate::Command::Chunk(ChunkCommand::Get { .. })));

        let verify = crate::Cli::try_parse_from(["names", "chunk", "verify", VECTOR_CID]).unwrap();
        assert!(matches!(verify.command, crate::Command::Chunk(ChunkCommand::Verify { .. })));
    }
}
