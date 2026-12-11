//! `names chunk`: store a file permanently in LEZ transactions (`lez-chunk`), and read it back.
//!
//! `put` compresses the whole file with zstd when that makes it at least 5% smaller (`--compress
//! auto`, ChunkTech format v2), cuts the stored bytes into raw pieces (`lez_chunk_core`, 64 KiB by
//! default), sends up to 15 piece transactions concurrently to the `lez-chunk` program the network
//! profile writes to (the first in `programs.lez_chunk`; advancing the account nonce locally and
//! waiting for each batch together), then sends a manifest transaction listing the piece
//! transactions: version 1 for a raw file in pieces of at most 64 KiB (readable by every reader),
//! version 2 otherwise. The file's address is a `lez-chunk` CID (CIDv1, multicodec `0x300c01`, sha2-256
//! of the manifest transaction hash, base58btc with prefix `z`). `get` and `verify` accept a CID,
//! `lezchunk:<hex>`, or bare hex, read the manifest and every piece back via `getTransaction` (no
//! wallet needed) from any program in `programs.lez_chunk`, and verify every leaf hash, the Merkle
//! root, the stored length, then (version 2) decompress with a cap of `original_size` and check
//! the file's length and SHA-256. Versions 1 and 2 are both read.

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
    DEFAULT_PIECE_SIZE, ENCODING_NONE, ENCODING_ZSTD, Instruction, MAX_PIECE, MAX_PIECE_V1, Manifest, PieceData,
    Prepared, VERSION_1, VERSION_2, decode_cid, encode_cid, hex_decode_32, hex_encode, prepare, validate_manifest,
    verify_and_reassemble,
};
use sequencer_service_rpc::{FeeStateQuote, RpcClient};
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

/// Environment variable overriding the `lez-chunk` programs from the network profile: one
/// program ID, then the only one written to and read from.
pub const PROGRAM_ENV: &str = "LEZ_CHUNK_PROGRAM";

/// Measured cycles for a full 64 KiB `Piece` transaction on LEZ v0.4.1 with the version 1
/// program (~284k cycles; the version 2 program takes ~105k), used when running without a
/// compatible local `r0vm`. Scaled by piece size: [`unchecked_piece_cycles`].
const PIECE_UNCHECKED_CYCLES: u64 = 300_000;

/// Transaction bytes besides the message (header, fee declaration, Schnorr witness), for fee
/// estimates: 66,054 charged bytes − 65,581 message bytes for a 64 KiB piece at nonce 0, measured
/// with `charged_bytes()` (ChunkTech v2 bench, 2026-12-07).
pub const TX_OVERHEAD: usize = 473;

/// `--compress auto` stores the zstd form only when it is at least this much smaller (percent).
pub const AUTO_COMPRESS_MIN_GAIN: u64 = 5;

/// The balance a put needs before it starts: the fee estimate for what is still to send times
/// this (percent), as base fees rise when blocks fill.
const BALANCE_MARGIN_PERCENT: u128 = 125;

/// Measured cycles for a `Manifest` transaction on LEZ v0.4.1, used without a compatible `r0vm`.
const MANIFEST_UNCHECKED_CYCLES: u64 = 200_000;

/// Sends of one transaction (or stalled batch rounds) before giving up.
const SEND_TRIES: usize = 3;

/// Maximum 64 KiB piece transactions sent concurrently before waiting for block inclusion
/// (about one block of data, 1 MB). Bigger pieces send fewer at once: [`max_in_flight`].
pub const MAX_IN_FLIGHT: usize = 15;

/// Whether to compress a file with zstd before cutting it into pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Default)]
pub enum Compress {
    /// zstd when it makes the file at least 5% smaller.
    #[default]
    Auto,
    /// Always zstd (manifest version 2).
    On,
    /// Never: store the file as is.
    Off,
}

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
        /// Piece size in bytes (at most 458752; above 65536 writes a version 2 manifest, which
        /// only format v2 readers read). 64 KiB costs about the same per byte.
        #[arg(long, default_value_t = DEFAULT_PIECE_SIZE)]
        piece_size: u32,
        /// Compress the whole file with zstd first (manifest version 2): `auto` when it makes
        /// the file at least 5% smaller.
        #[arg(long, value_enum, default_value_t = Compress::Auto)]
        compress: Compress,
        /// Print one JSON progress line per piece, manifest and completion.
        #[arg(long)]
        json: bool,
        /// Where progress is kept so an interrupted put resumes (default: <file>.lezchunk.json).
        #[arg(long)]
        state: Option<PathBuf>,
        /// Simulate the first piece and print the cost, without sending.
        #[arg(long)]
        dry_run: bool,
        /// Refuse before sending anything if the estimated total fee exceeds this amount (LEZ).
        #[arg(long)]
        max_fee: Option<u128>,
    },
    /// Plan storing several files one after another (a folder): how each is stored and what the
    /// whole costs, about and at most. Reads only the fee state: no wallet key, no simulation.
    Plan {
        /// Files, in the order they would be stored.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// The size in bytes of a further small file stored after them, raw (a folder's links
        /// list, made once the files' CIDs are known). Repeat for each.
        #[arg(long = "extra-bytes")]
        extra_bytes: Vec<u64>,
        /// Piece size in bytes, as for `put`.
        #[arg(long, default_value_t = DEFAULT_PIECE_SIZE)]
        piece_size: u32,
        /// Compression, as for `put`.
        #[arg(long, value_enum, default_value_t = Compress::Auto)]
        compress: Compress,
        /// Print the plan as one JSON line.
        #[arg(long)]
        json: bool,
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

/// How many pieces of `piece_size` bytes are sent at once: [`MAX_IN_FLIGHT`] 64 KiB pieces fill
/// about one block, so bigger pieces send proportionally fewer (at least one).
pub fn max_in_flight(piece_size: u32) -> usize {
    let per_block = MAX_IN_FLIGHT * MAX_PIECE_V1 / (piece_size.max(1) as usize);
    per_block.clamp(1, MAX_IN_FLIGHT)
}

/// Cycles assumed for a piece of `len` bytes when `r0vm` can't measure them:
/// [`PIECE_UNCHECKED_CYCLES`] per 64 KiB (the version 1 program, an upper bound for version 2).
pub fn unchecked_piece_cycles(len: usize) -> u64 {
    let scaled = (PIECE_UNCHECKED_CYCLES as u128 * len as u128).div_ceil(MAX_PIECE_V1 as u128);
    u64::try_from(scaled).unwrap_or(u64::MAX).max(MANIFEST_UNCHECKED_CYCLES)
}

/// The raw and (when it works) zstd forms of `data` cut in `piece_size` pieces.
pub fn candidates(data: &[u8], piece_size: u32) -> Result<(Prepared, Option<Prepared>)> {
    if piece_size == 0 || piece_size as usize > MAX_PIECE {
        bail!("--piece-size must be in 1..={MAX_PIECE}");
    }
    let raw = prepare(data, piece_size, ENCODING_NONE).map_err(|e| anyhow!(e))?;
    let zstd = prepare(data, piece_size, ENCODING_ZSTD).ok();
    Ok((raw, zstd))
}

/// Which form to store: `auto` takes zstd only when it is at least [`AUTO_COMPRESS_MIN_GAIN`]
/// percent smaller.
pub fn choose<'a>(compress: Compress, raw: &'a Prepared, zstd: &'a Option<Prepared>) -> &'a Prepared {
    match (compress, zstd) {
        (Compress::Off, _) | (_, None) => raw,
        (Compress::On, Some(z)) => z,
        (Compress::Auto, Some(z)) => {
            if u128::from(z.bundle.total_size) * 100
                <= u128::from(raw.bundle.total_size) * u128::from(100 - AUTO_COMPRESS_MIN_GAIN)
            {
                z
            } else {
                raw
            }
        }
    }
}

/// Version 1 when every reader can read it (raw, pieces of at most 64 KiB), else version 2.
pub fn manifest_version(p: &Prepared) -> u8 {
    if p.encoding == ENCODING_NONE && p.bundle.piece_size as usize <= MAX_PIECE_V1 {
        VERSION_1
    } else {
        VERSION_2
    }
}

// ── Fee plans: what a put is expected to be charged, and the most it can be ─────────────
//
// LEZ bills a public transaction its cycles (clamped to its gas limit) at the execution base
// fee and its bytes at the storage base fee, both of the block it lands in. Before 0.20.5 the
// plan priced every transaction at the cycles assumed without `r0vm` (200,000 at least, the
// version 1 program's), which is what the gas LIMIT is made from, not what is charged: a
// 2.5 KiB piece ran 8,845 cycles and showed about 19x what was paid. The limit still decides
// the most a transaction can be charged; the expected cycles decide "about".

/// Bytes a one-signer public transaction is billed for besides its message (`gas_stor` minus
/// the message's length on every receipt of the 2026-12-07 headless test, pieces and
/// manifests alike; `charged_bytes()` counts 33 more).
pub const BILLED_TX_OVERHEAD: u64 = 440;

/// Expected cycles of a `Piece` of `len` bytes on the version 2 program (`Gh1q…CRVb`), fitted
/// to testnet receipts of 2026-12-07: 64 bytes ran 5,145 cycles, 213 ran 5,337, 2,519 ran
/// 8,845 and 51,200 ran 83,112 (about 105,000 for 64 KiB, as the ChunkTech v2 bench found).
/// Only for "about": gas limits stay on [`unchecked_piece_cycles`] or a simulation. The
/// version 1 program runs about 2.7 times this; a profile writing to it shows a low "about"
/// (its "at most" still holds, being made from the version 1 figures).
pub fn expected_piece_cycles(len: usize) -> u64 {
    5_050 + (len as u64).saturating_mul(61).div_ceil(40)
}

/// Expected cycles of a `Manifest` of `pieces` pieces on the version 2 program (receipts of
/// 2026-12-07: 8,060 to 8,275 for one piece, 8,616 for two).
pub fn expected_manifest_cycles(pieces: u32) -> u64 {
    7_900 + 400 * u64::from(pieces)
}

/// The billed bytes of the `Piece` transaction carrying `len` bytes (tag, root, index, total,
/// length prefix, data, plus [`BILLED_TX_OVERHEAD`]).
pub fn piece_tx_bytes(len: usize) -> u64 {
    (1 + 32 + 4 + 4 + 4 + len as u64) + BILLED_TX_OVERHEAD
}

/// The billed bytes of `p`'s manifest transaction, from the manifest itself (its piece hashes
/// are all the same length, so zeros stand in for them).
pub fn manifest_tx_bytes(p: &Prepared, version: u8, filename: &str, mime: &str) -> Result<u64> {
    let probe = p
        .manifest(version, filename.to_owned(), mime.to_owned(), vec![[0; 32]; p.bundle.total as usize])
        .map_err(|e| anyhow!("manifest: {e}"))?;
    Ok(borsh::to_vec(&Instruction::Manifest(probe))?.len() as u64 + BILLED_TX_OVERHEAD)
}

/// One transaction of a plan: billed bytes, expected cycles, and the gas limit it is sent with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxCost {
    pub bytes: u64,
    pub cycles: u64,
    pub limit: u64,
}

/// The gas a put sends with and expects: per piece (`piece_cycles`, `piece_limit`, `None`
/// cycles = [`expected_piece_cycles`] of each piece) and for the manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PutGas {
    pub piece_cycles: Option<u64>,
    pub piece_limit: u64,
    pub manifest_cycles: u64,
    pub manifest_limit: u64,
}

impl PutGas {
    /// What a put sends with when it can't run `r0vm` (the Basecamp module's case): the limits
    /// made from the version 1 program's cycles, the version 2 program's expected cycles.
    pub fn unchecked(p: &Prepared) -> Self {
        let largest = p.bundle.pieces.iter().map(Vec::len).max().unwrap_or(0);
        PutGas {
            piece_cycles: None,
            piece_limit: crate::unchecked_limit(unchecked_piece_cycles(largest)),
            manifest_cycles: expected_manifest_cycles(p.bundle.total),
            manifest_limit: crate::unchecked_limit(MANIFEST_UNCHECKED_CYCLES),
        }
    }
}

/// The transactions storing `p`, block by block as `put` sends them: its pieces
/// [`max_in_flight`] to a block, then the manifest in a block of its own.
pub fn upload_blocks(p: &Prepared, manifest_bytes: u64, gas: PutGas) -> Vec<Vec<TxCost>> {
    let per_block = max_in_flight(p.bundle.piece_size).max(1);
    let mut blocks: Vec<Vec<TxCost>> = p
        .bundle
        .pieces
        .chunks(per_block)
        .map(|batch| {
            batch
                .iter()
                .map(|data| TxCost {
                    bytes: piece_tx_bytes(data.len()),
                    cycles: gas.piece_cycles.unwrap_or_else(|| expected_piece_cycles(data.len())),
                    limit: gas.piece_limit,
                })
                .collect()
        })
        .collect();
    blocks.push(vec![TxCost { bytes: manifest_bytes, cycles: gas.manifest_cycles, limit: gas.manifest_limit }]);
    blocks
}

/// What a plan costs: `about` is the expected charge (expected cycles at the base fees the
/// upload's own blocks lead to, nobody else's counted), `at_most` the most it can be charged
/// (every transaction's whole gas limit, with both base fees climbing as fast as LEZ lets them,
/// 12.5% a block, from the next block's ceiling; each transaction capped at the `max_fee` it
/// declares). A put that stalls while others fill blocks can climb further, up to those caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FeePlan {
    pub about: u128,
    pub at_most: u128,
    pub blocks: u64,
}

/// Prices `blocks` (in order, one after another) from `quote`. See [`FeePlan`].
pub fn plan_fees(blocks: &[Vec<TxCost>], quote: &FeeStateQuote) -> FeePlan {
    use fee_core::market;
    let next = |fee: u64, used: u64, target: u64, damping: u64, lo: u64, hi: u64| {
        market::next_base_fee(fee, used, target, damping, lo, hi)
    };
    let (mut exec, mut stor) = (quote.base_fee_exec, quote.base_fee_stor);
    let mut exec_hi = quote.next_base_fee_exec_ceiling.max(exec);
    let mut stor_hi = quote.next_base_fee_stor_ceiling.max(stor);
    let mut plan = FeePlan::default();
    for block in blocks {
        let (mut used_exec, mut used_stor) = (0u64, 0u64);
        for tx in block {
            let charged = tx.cycles.min(tx.limit);
            plan.about = plan.about.saturating_add(
                u128::from(charged) * u128::from(exec) + u128::from(tx.bytes) * u128::from(stor),
            );
            let worst = u128::from(tx.limit) * u128::from(exec_hi) + u128::from(tx.bytes) * u128::from(stor_hi);
            plan.at_most = plan.at_most.saturating_add(worst.min(max_fee_for(tx.limit)));
            used_exec = used_exec.saturating_add(charged);
            used_stor = used_stor.saturating_add(tx.bytes);
        }
        plan.blocks += 1;
        exec = next(exec, used_exec, market::TARGET_GAS_EXEC, market::D_EXEC, market::BASE_FEE_EXEC_MIN, market::BASE_FEE_EXEC_MAX);
        stor = next(stor, used_stor, market::TARGET_GAS_STOR, market::D_STOR, market::BASE_FEE_STOR_MIN, market::BASE_FEE_STOR_MAX);
        exec_hi = next(exec_hi, market::MAX_GAS_EXEC, market::TARGET_GAS_EXEC, market::D_EXEC, market::BASE_FEE_EXEC_MIN, market::BASE_FEE_EXEC_MAX);
        stor_hi = next(stor_hi, market::MAX_GAS_STOR, market::TARGET_GAS_STOR, market::D_STOR, market::BASE_FEE_STOR_MIN, market::BASE_FEE_STOR_MAX);
    }
    plan
}

fn encoding_name(encoding: u8) -> &'static str {
    match encoding {
        ENCODING_NONE => "raw",
        ENCODING_ZSTD => "zstd",
        _ => "unknown encoding",
    }
}

/// One line saying whether the file is compressed, e.g. `compressed with zstd, 748544 → 86832
/// bytes, 88.4% smaller (auto, on at ≥5% smaller)`.
pub fn describe_choice(compress: Compress, raw: &Prepared, chosen: &Prepared) -> String {
    let why = match compress {
        Compress::Auto => format!("auto, on at ≥{AUTO_COMPRESS_MIN_GAIN}% smaller"),
        Compress::On => "--compress on".into(),
        Compress::Off => "--compress off".into(),
    };
    if chosen.encoding == ENCODING_ZSTD {
        let gain = 100.0 * (1.0 - chosen.bundle.total_size as f64 / raw.bundle.total_size as f64);
        format!(
            "compressed with zstd, {} → {} bytes, {gain:.1}% smaller ({why})",
            raw.bundle.total_size, chosen.bundle.total_size
        )
    } else {
        format!("not compressed ({why})")
    }
}

/// `version 2, zstd: 86832 bytes stored` or `version 1, raw`.
fn describe_encoding(m: &Manifest) -> String {
    if m.encoding == ENCODING_ZSTD {
        format!("version {}, zstd: {} bytes stored", m.version, m.total_size)
    } else {
        format!("version {}, raw", m.version)
    }
}

/// Filename and MIME type of a folder's links list (as the Basecamp module stores it).
const LINKS_FILENAME: &str = "lns-links";
const LINKS_MIME: &str = "text/vnd.logos.lns-links";

/// One file of a [`plan_files`] plan: what is stored and its transactions.
struct Planned {
    name: String,
    original_size: u64,
    stored_size: u64,
    compressed: bool,
    pieces: u32,
    version: u8,
    blocks: Vec<Vec<TxCost>>,
}

fn plan_one(name: &str, mime: &str, data: &[u8], piece_size: u32, compress: Compress) -> Result<Planned> {
    let (raw, zstd) = candidates(data, piece_size)?;
    let chosen = choose(compress, &raw, &zstd);
    let version = manifest_version(chosen);
    let manifest_bytes = manifest_tx_bytes(chosen, version, name, mime)?;
    Ok(Planned {
        name: name.to_owned(),
        original_size: chosen.original_size,
        stored_size: chosen.bundle.total_size,
        compressed: chosen.encoding == ENCODING_ZSTD,
        pieces: chosen.bundle.total,
        version,
        blocks: upload_blocks(chosen, manifest_bytes, PutGas::unchecked(chosen)),
    })
}

/// `names chunk plan`: every file (then each `extra_bytes` links list, priced raw) stored one
/// after another as the module's folder job does, without `r0vm` (so at the limits it sends with).
fn plan_files(
    files: &[PathBuf],
    extra_bytes: &[u64],
    piece_size: u32,
    compress: Compress,
    quote: &FeeStateQuote,
    json_out: bool,
) -> Result<()> {
    let mut planned = Vec::with_capacity(files.len() + extra_bytes.len());
    for file in files {
        let data = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        let name = file.file_name().map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
        planned.push(plan_one(&name, guess_mime(file), &data, piece_size, compress)?);
    }
    for &len in extra_bytes {
        let len = usize::try_from(len).ok().filter(|n| (1..=MAX_LINKS_PLAN_BYTES).contains(n));
        let len = len.ok_or_else(|| anyhow!("--extra-bytes must be 1 to {MAX_LINKS_PLAN_BYTES}"))?;
        // A links list is priced as if stored raw (zstd only ever makes it smaller).
        planned.push(plan_one(LINKS_FILENAME, LINKS_MIME, &vec![0x5a; len], piece_size, Compress::Off)?);
    }
    let blocks: Vec<Vec<TxCost>> = planned.iter().flat_map(|p| p.blocks.iter().cloned()).collect();
    let fees = plan_fees(&blocks, quote);
    let original_size: u64 = planned.iter().map(|p| p.original_size).sum();
    let stored_size: u64 = planned.iter().map(|p| p.stored_size).sum();
    let pieces: u64 = planned.iter().map(|p| u64::from(p.pieces)).sum();
    let compressed_files = planned.iter().filter(|p| p.compressed).count();
    if json_out {
        let items = |list: &[Planned]| -> Vec<serde_json::Value> {
            list.iter()
                .map(|p| {
                    serde_json::json!({
                        "name": p.name,
                        "original_size": p.original_size,
                        "stored_size": p.stored_size,
                        "compressed": p.compressed,
                        "total": p.pieces,
                        "version": p.version,
                    })
                })
                .collect()
        };
        emit_json(&serde_json::json!({
            "event": "plan",
            "files": items(&planned[..files.len()]),
            "extra": items(&planned[files.len()..]),
            "original_size": original_size,
            "stored_size": stored_size,
            "compressed_files": compressed_files,
            "total": pieces,
            "base_fee_exec": quote.base_fee_exec,
            "base_fee_stor": quote.base_fee_stor,
            "estimated_blocks": fees.blocks,
            "estimated_total_fee": fees.about.to_string(),
            "estimated_total_fee_at_most": fees.at_most.to_string(),
        }));
    } else {
        for p in &planned {
            let how = if p.compressed { format!("zstd, {} bytes stored", p.stored_size) } else { "raw".to_owned() };
            println!("{}: {} bytes, {how}, {} pieces, manifest version {}", p.name, p.original_size, p.pieces, p.version);
        }
        println!(
            "{} files: {original_size} bytes, {stored_size} stored, {pieces} pieces, about {} blocks",
            planned.len(),
            fees.blocks
        );
        println!(
            "fee: about {} LEZ, at most {} (base fees {} / {}); nothing sent",
            fees.about, fees.at_most, quote.base_fee_stor, quote.base_fee_exec
        );
    }
    Ok(())
}

/// The largest `--extra-bytes` taken (a links list is at most 2 MiB).
const MAX_LINKS_PLAN_BYTES: usize = 2 * 1024 * 1024;

/// Takes the uploading account's turn for one batch (or the manifest), letting any Send or
/// registration step from the same account go first (`turn::How::Polite`). Says so as it
/// pauses and resumes: `{"event":"paused","for":"send"}` / `{"event":"resumed"}` with `--json`.
fn take_upload_turn(account: &str, json_out: bool, paused_any: &mut bool) -> Result<crate::turn::Turn> {
    let how = crate::turn::How::Polite { max_pause: crate::turn::UPLOAD_MAX_PAUSE };
    crate::turn::take(&crate::turn::wallet_dir()?, account, how, |waiting| {
        let (event, line) = match waiting {
            crate::turn::Waiting::Paused => ("paused", "paused: another transaction from this account goes first"),
            crate::turn::Waiting::Resumed => ("resumed", "resumed"),
            crate::turn::Waiting::ForTurn => return,
        };
        if waiting == crate::turn::Waiting::Paused {
            *paused_any = true;
        }
        let _ = std::io::stdout().flush();
        if json_out {
            emit_json(&serde_json::json!({ "event": event, "for": "send" }));
        } else {
            println!("{line}");
        }
    })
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

/// The `lez-chunk` programs: `LEZ_CHUNK_PROGRAM` (one, replacing the list) or the network
/// profile's `programs.lez_chunk`. Writes go to the first; reads accept any. Empty: none named.
fn resolve_programs(net: &Network) -> Result<Vec<AccountId>> {
    if let Ok(env_id) = std::env::var(PROGRAM_ENV) {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            return parse_public_account(trimmed).map(|id| vec![id]);
        }
    }
    net.lez_chunk
        .iter()
        .map(|id| {
            parse_public_account(id)
                .with_context(|| format!("programs.lez_chunk in the network profile {} lists {id}, which isn't an account id", net.source))
        })
        .collect()
}

/// Dispatches `names chunk <put|plan|get|verify>`.
pub async fn run(
    command: ChunkCommand,
    rpc_url: &str,
    net: &Network,
    overrides: Option<WalletConfigOverrides>,
) -> Result<()> {
    let programs = resolve_programs(net)?;
    match command {
        ChunkCommand::Put {
            file,
            from,
            mime,
            piece_size,
            compress,
            json,
            state,
            dry_run,
            max_fee,
        } => {
            let program = programs.first().copied().ok_or_else(|| {
                anyhow!(
                    "the network profile {} names no lez_chunk program: set {PROGRAM_ENV} or add programs.lez_chunk to the profile",
                    net.source
                )
            })?;
            let state_path = state.unwrap_or_else(|| default_state_path(&file));
            let mime = mime.unwrap_or_else(|| guess_mime(&file).to_owned());
            let opts = PutOptions {
                mime: &mime,
                piece_size,
                compress,
                json_out: json,
                state_path: &state_path,
                dry_run,
                max_fee,
            };
            put(&file, from.as_deref(), &opts, program, overrides).await
        }
        ChunkCommand::Plan { files, extra_bytes, piece_size, compress, json } => {
            let rpc = Rpc::new(rpc_url, None)?;
            let quote = RpcClient::get_fee_state(&rpc).await.context("reading the fee state from the sequencer")?;
            plan_files(&files, &extra_bytes, piece_size, compress, &quote, json)
        }
        ChunkCommand::Get { address, out } => {
            let hash = parse_address(&address)?;
            let rpc = Rpc::new(rpc_url, None)?;
            let (manifest, bytes) = fetch(&rpc, &programs, hash).await?;
            std::fs::write(&out, &bytes).with_context(|| format!("writing {}", out.display()))?;
            println!(
                "ok: {} ({} bytes, {} pieces, {}) written to {}",
                manifest.filename,
                bytes.len(),
                manifest.total,
                describe_encoding(&manifest),
                out.display()
            );
            Ok(())
        }
        ChunkCommand::Verify { address } => {
            let hash = parse_address(&address)?;
            let rpc = Rpc::new(rpc_url, None)?;
            let (manifest, bytes) = fetch(&rpc, &programs, hash).await?;
            println!(
                "ok: {} ({} bytes, {} pieces, {}), root {}, sha256 {}",
                manifest.filename,
                bytes.len(),
                manifest.total,
                describe_encoding(&manifest),
                hex_encode(&manifest.root),
                hex_encode(&manifest.file_sha256)
            );
            Ok(())
        }
    }
}

// --- reads ----------------------------------------------------------------------------------

/// The lez-chunk instruction a transaction carries, with the program it was sent to.
fn instruction_in(tx: LeeTransaction, hash: HashType) -> Result<(Instruction, AccountId)> {
    let LeeTransaction::Public(tx) = tx else {
        bail!("transaction {} is not a public transaction", hex_encode(&hash.0));
    };
    let root = &tx.message().execution.root;
    let instruction: Instruction = borsh::from_slice(&root.message)
        .map_err(|_| anyhow!("transaction {} does not carry a lez-chunk instruction", hex_encode(&hash.0)))?;
    Ok((instruction, root.to.program_account_id))
}

/// Where transactions are read from: the sequencer, or saved `getTransaction` answers in tests.
pub trait TxSource {
    /// The transaction `hash` (`None`: not on the chain).
    fn transaction(&self, hash: HashType) -> impl std::future::Future<Output = Result<Option<LeeTransaction>>> + Send;
}

impl TxSource for Rpc {
    async fn transaction(&self, hash: HashType) -> Result<Option<LeeTransaction>> {
        let tx = RpcClient::get_transaction(self, hash)
            .await
            .context("getTransaction")?
            .map(|(tx, _block)| tx);
        // The answer must be the transaction asked for: its hash is what binds the file address
        // to the manifest, and through it to every piece. A sequencer could otherwise answer
        // with another manifest whose pieces all check out.
        if let Some(tx) = &tx {
            if tx.hash() != hash {
                bail!(
                    "the sequencer answered with another transaction than {}",
                    hex_encode(&hash.0)
                );
            }
        }
        Ok(tx)
    }
}

/// The lez-chunk instruction carried by transaction `hash`, with the program it was sent to.
async fn instruction_of<S: TxSource>(source: &S, hash: HashType) -> Result<(Instruction, AccountId)> {
    let tx = source
        .transaction(hash)
        .await?
        .ok_or_else(|| anyhow!("transaction {} is not on the chain", hex_encode(&hash.0)))?;
    instruction_in(tx, hash)
}

/// Reads the manifest and every piece, verifies them all (versions 1 and 2), and returns
/// `(manifest, file)`. The manifest must have been sent to one of `programs` (any program when
/// the list is empty), and every piece to the manifest's program.
pub async fn fetch<S: TxSource>(source: &S, programs: &[AccountId], manifest_hash: HashType) -> Result<(Manifest, Vec<u8>)> {
    let (instruction, program) = instruction_of(source, manifest_hash).await?;
    let Instruction::Manifest(manifest) = instruction else {
        bail!("{} is a piece, not a manifest", hex_encode(&manifest_hash.0));
    };
    if !programs.is_empty() && !programs.contains(&program) {
        let listed: Vec<String> = programs.iter().map(ToString::to_string).collect();
        bail!(
            "{} was sent to program {program}, which is not a lez-chunk program of this network ({})",
            hex_encode(&manifest_hash.0),
            listed.join(", ")
        );
    }
    validate_manifest(&manifest).map_err(|e| anyhow!("manifest: {e}"))?;
    let mut pieces = Vec::with_capacity(manifest.piece_txs.len());
    for (i, piece_hash) in manifest.piece_txs.iter().enumerate() {
        let (instruction, to) = instruction_of(source, HashType(*piece_hash)).await?;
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
    /// The lez-chunk program the pieces went to: a reader takes pieces only from the manifest's
    /// program, so a resumed upload must not change it. Absent in files from before format v2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

/// Loads an existing resume state file or initializes a fresh one; fails if the file belongs
/// to a different payload root (stored bytes) or piece size, or its pieces went to another
/// program than `program`.
pub fn load_state(path: &Path, root: &str, piece_size: u32, program: &str) -> Result<PutState> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut state: PutState = serde_json::from_slice(&bytes)
                .with_context(|| format!("reading {}", path.display()))?;
            if state.root != root || state.piece_size != piece_size {
                bail!("{} is for another file or piece size; move it away to start over", path.display());
            }
            let started = !state.sent.is_empty() || state.manifest.is_some();
            match state.program.as_deref() {
                Some(was) if was != program => bail!(
                    "{} is an upload to the lez-chunk program {was}, not {program}; move it away to start over",
                    path.display()
                ),
                None if started => bail!(
                    "{} is an upload from before lez-chunk format v2, to another program; move it away to start over",
                    path.display()
                ),
                _ => {}
            }
            state.program = Some(program.to_owned());
            Ok(state)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(PutState { root: root.to_owned(), piece_size, program: Some(program.to_owned()), ..Default::default() })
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
    measure_or_assume(wallet, mentions, message, program, unchecked_cycles)
        .await
        .map(|(cycles, limit, _)| (cycles, limit))
}

/// [`measure_cycles`], also telling whether the cycles were simulated (`true`) or assumed.
async fn measure_or_assume(
    wallet: &WalletCore<Rpc>,
    mentions: &[AccountMention],
    message: &[u8],
    program: (AccountId, Program),
    unchecked_cycles: u64,
) -> Result<(u64, u64, bool)> {
    if prover::can_run() {
        match simulate(wallet, mentions, message, program).await {
            Ok(cycles) => return Ok((cycles, crate::gas_limit_for(cycles), true)),
            Err(error) if is_r0vm_error(&error) => {
                eprintln!(
                    "local r0vm simulation unavailable ({error:#}); using measured cycles ({unchecked_cycles})"
                );
                return Ok((unchecked_cycles, crate::unchecked_limit(unchecked_cycles), false));
            }
            Err(error) => return Err(error),
        }
    }
    Ok((unchecked_cycles, crate::unchecked_limit(unchecked_cycles), false))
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
        Instruction::Piece { data, .. } => unchecked_piece_cycles(data.len()),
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

/// What `names chunk put` was asked besides the file, the payer and the program.
#[derive(Debug, Clone, Copy)]
pub struct PutOptions<'a> {
    pub mime: &'a str,
    pub piece_size: u32,
    pub compress: Compress,
    pub json_out: bool,
    pub state_path: &'a Path,
    pub dry_run: bool,
    pub max_fee: Option<u128>,
}

/// Piece 0 of `p`, as sent.
fn first_piece(p: &Prepared) -> Instruction {
    Instruction::Piece { root: p.bundle.root, index: 0, total: p.bundle.total, data: p.bundle.pieces[0].clone() }
}

/// Runs the manifest against the program before any piece is paid for, so a program that
/// refuses it (the version 1 program takes only version 1 manifests with pieces of at most
/// 65536 bytes) costs nothing. Skipped when the local `r0vm` can't run. The manifest's
/// simulated cycles, `None` when it wasn't run.
async fn preflight_manifest(
    wallet: &WalletCore<Rpc>,
    mentions: &[AccountMention],
    program: (AccountId, Program),
    chosen: &Prepared,
    version: u8,
    filename: &str,
    mime: &str,
) -> Result<Option<u64>> {
    if !prover::can_run() {
        return Ok(None);
    }
    let probe = chosen
        .manifest(version, filename.to_owned(), mime.to_owned(), vec![[0; 32]; chosen.bundle.total as usize])
        .map_err(|e| anyhow!("manifest: {e}"))?;
    let message = borsh::to_vec(&Instruction::Manifest(probe))?;
    match simulate(wallet, mentions, &message, program).await {
        Ok(cycles) => Ok(Some(cycles)),
        Err(error) if is_r0vm_error(&error) => Ok(None),
        Err(error) => Err(error.context(format!(
            "the lez-chunk program refuses this version {version} manifest (the version 1 program takes only version 1 with pieces of at most {MAX_PIECE_V1} bytes); nothing was sent"
        ))),
    }
}

async fn put(
    file: &Path,
    from: Option<&str>,
    opts: &PutOptions<'_>,
    program_id: AccountId,
    overrides: Option<WalletConfigOverrides>,
) -> Result<()> {
    let PutOptions {
        mime,
        piece_size,
        compress,
        json_out,
        state_path,
        dry_run,
        max_fee,
    } = *opts;
    let data = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let (raw, zstd) = candidates(&data, piece_size)?;
    let chosen = choose(compress, &raw, &zstd);
    let version = manifest_version(chosen);
    let compressed = chosen.encoding == ENCODING_ZSTD;
    let choice = describe_choice(compress, &raw, chosen);
    let bundle = &chosen.bundle;
    let root_hex = hex_encode(&bundle.root);
    let original_size = chosen.original_size;
    let original_sha_hex = hex_encode(&chosen.original_sha256);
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
    let mentions = vec![AccountIdentity::Public(from).select_program_actor_state(program.0)];
    let quote = RpcClient::get_fee_state(wallet.client()).await?;
    let (base_stor, base_exec) = (u128::from(quote.base_fee_stor), u128::from(quote.base_fee_exec));

    if dry_run {
        // Each form (raw, and zstd when it compresses): piece 0 simulated when `r0vm` runs
        // here (else the version 2 program's expected cycles), the gas limits a put sends with,
        // and the fee that comes to (`about`) and the most it can be (`at_most`).
        let manifest_sim = preflight_manifest(&wallet, &mentions, program.clone(), chosen, version, &filename, mime).await?;
        let mut forms: Vec<(&Prepared, usize, u64, bool, FeePlan)> = Vec::new();
        for p in std::iter::once(&raw).chain(zstd.as_ref()) {
            let message = borsh::to_vec(&first_piece(p))?;
            let unchecked = unchecked_piece_cycles(p.bundle.pieces[0].len());
            let (cycles, limit, measured) =
                measure_or_assume(&wallet, &mentions, &message, program.clone(), unchecked).await?;
            let form_version = manifest_version(p);
            let mut gas = PutGas::unchecked(p);
            gas.piece_limit = limit;
            if measured {
                gas.piece_cycles = Some(cycles);
            }
            if let (true, Some(sim)) = (std::ptr::eq(p, chosen), manifest_sim) {
                gas.manifest_cycles = sim;
                gas.manifest_limit = crate::gas_limit_for(sim);
            }
            let manifest_bytes = manifest_tx_bytes(p, form_version, &filename, mime)?;
            let plan = plan_fees(&upload_blocks(p, manifest_bytes, gas), &quote);
            let piece0_cycles = gas.piece_cycles.unwrap_or_else(|| expected_piece_cycles(p.bundle.pieces[0].len()));
            forms.push((p, message.len(), piece0_cycles, measured, plan));
        }
        let (_, piece0_bytes, cycles, measured, plan) = *forms
            .iter()
            .find(|(p, ..)| std::ptr::eq(*p, chosen))
            .expect("the chosen form is one of the forms");
        let piece_fee = u128::from(piece_tx_bytes(chosen.bundle.pieces[0].len()))
            .saturating_mul(base_stor)
            .saturating_add(u128::from(cycles).saturating_mul(base_exec));
        let form = |p: &Prepared| {
            forms.iter().find(|(f, ..)| std::ptr::eq(*f, p)).map(|(f, _, cycles, _, plan)| {
                serde_json::json!({
                    "encoding": encoding_name(f.encoding),
                    "stored_size": f.bundle.total_size,
                    "total": f.bundle.total,
                    "piece0_cycles": cycles,
                    "estimated_total_fee": plan.about.to_string(),
                    "estimated_total_fee_at_most": plan.at_most.to_string(),
                })
            })
        };
        if json_out {
            emit_json(&serde_json::json!({
                "event": "dry_run",
                "filename": filename,
                "mime": mime,
                "total_size": original_size,
                "original_size": original_size,
                "stored_size": bundle.total_size,
                "compressed": compressed,
                "encoding": encoding_name(chosen.encoding),
                "version": version,
                "program": program_id.to_string(),
                "piece_size": bundle.piece_size,
                "total": bundle.total,
                "root": root_hex,
                "sha256": original_sha_hex,
                "piece0_bytes": piece0_bytes,
                "piece0_cycles": cycles,
                "piece0_cycles_simulated": measured,
                "base_fee_exec": quote.base_fee_exec,
                "base_fee_stor": quote.base_fee_stor,
                "estimated_blocks": plan.blocks,
                "estimated_piece_fee": piece_fee.to_string(),
                "estimated_total_fee": plan.about.to_string(),
                "estimated_total_fee_at_most": plan.at_most.to_string(),
                "raw": form(&raw),
                "zstd": zstd.as_ref().and_then(form),
            }));
        } else {
            println!("{filename}: {original_size} bytes; {choice}");
            println!(
                "storing {} bytes → {} pieces, root {root_hex}, manifest version {version}, program {program_id}",
                bundle.total_size, bundle.total
            );
            for (p, _, cycles, measured, plan) in &forms {
                let mark = if std::ptr::eq(*p, chosen) { " ← this one" } else { "" };
                let how = if *measured { "simulated" } else { "expected" };
                println!(
                    "fee, {}: {} pieces, about {} LEZ, at most {} ({cycles} cycles for piece 0, {how}; base fees {base_stor} / {base_exec}){mark}",
                    encoding_name(p.encoding),
                    p.bundle.total,
                    plan.about,
                    plan.at_most
                );
            }
            println!("dry run: nothing sent");
        }
        return Ok(());
    }

    if json_out {
        emit_json(&serde_json::json!({
            "event": "start",
            // Takes its account's turn per batch (0.21.16): a Send from the same account may
            // start beside it and goes at the next gap.
            "turns": true,
            "filename": filename,
            "mime": mime,
            "total_size": original_size,
            "original_size": original_size,
            "stored_size": bundle.total_size,
            "compressed": compressed,
            "encoding": encoding_name(chosen.encoding),
            "version": version,
            "program": program_id.to_string(),
            "piece_size": bundle.piece_size,
            "total": bundle.total,
            "root": root_hex,
        }));
    } else {
        println!("{filename}: {original_size} bytes; {choice}");
        println!(
            "storing {} bytes → {} pieces, root {root_hex}, manifest version {version}, program {program_id}",
            bundle.total_size, bundle.total
        );
    }

    let mut state = load_state(state_path, &root_hex, piece_size, &program_id.to_string())?;
    let balance_before = wallet.get_account_balance(from).await.ok();
    // Whether the upload paused for another transaction from its account: the balance then
    // also moved by that, so what the upload spent is summed from its own receipts instead.
    let mut paused_for_others = false;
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

    // A program that refuses the manifest (version 2 sent to the version 1 program) is found
    // before any piece is paid for.
    if state.manifest.is_none() {
        preflight_manifest(&wallet, &mentions, program.clone(), chosen, version, &filename, mime).await?;
    }

    // Measure piece cycles once using the first unsent piece (largest remaining piece);
    // local r0vm failures fall back to the unchecked cycles while program refusals still stop.
    let first_unsent = next_piece_batch(bundle.total, &state.sent, 1).into_iter().next();
    if let Some(sample_idx) = first_unsent {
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
            unchecked_piece_cycles(bundle.pieces[sample_idx as usize].len()),
        )
        .await?;

        // Refuse before sending anything when the account clearly can't pay for what is still
        // to send (the estimate at today's base fees, with a margin), so an upload never stops
        // halfway for money.
        let unsent_bytes: u128 = (0..bundle.total)
            .filter(|i| !state.sent.contains_key(i))
            .map(|i| (1 + 44 + bundle.pieces[i as usize].len() + TX_OVERHEAD) as u128)
            .sum();
        let to_send = u128::from(bundle.total).saturating_sub(state.sent.len() as u128) + 1;
        let manifest_bytes = (TX_OVERHEAD + 600 + 32 * bundle.pieces.len()) as u128;
        let estimate = (unsent_bytes + manifest_bytes)
            .saturating_mul(base_stor)
            .saturating_add(u128::from(piece_cycles).saturating_mul(to_send).saturating_mul(base_exec));
        let needed = estimate.saturating_mul(BALANCE_MARGIN_PERCENT) / 100;
        if let Some(cap) = max_fee {
            if estimate > cap {
                bail!(
                    "storing this file is estimated to cost about {estimate} LEZ, over the --max-fee limit of {cap} LEZ; nothing was sent"
                );
            }
        }
        if let Some(balance) = balance_before {
            if balance < needed {
                bail!("{from} holds {balance} LEZ; storing this file needs about {needed} ({to_send} transactions). Add LEZ and try again; nothing more was sent");
            }
        }

        // Send pieces in concurrent batches of up to MAX_IN_FLIGHT, incrementing the local
        // account nonce without waiting between pieces, then polling all in-flight pieces
        // together. On any refusal or timeout, re-read the on-chain nonce and resend only
        // pieces not yet confirmed in a block.
        let mut stalled_rounds: usize = 0;
        let mut last_error: Option<anyhow::Error> = None;
        let from_text = from.to_string();

        loop {
            let batch = next_piece_batch(bundle.total, &state.sent, max_in_flight(bundle.piece_size));
            if batch.is_empty() {
                break;
            }

            // The account's turn for this batch (0.21.16): a Send or a registration step from
            // the same account that asked goes first, here, between batches.
            let _turn = take_upload_turn(&from_text, json_out, &mut paused_for_others)?;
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
    let manifest: Manifest = chosen
        .manifest(version, filename.clone(), mime.to_owned(), piece_txs)
        .map_err(|e| anyhow!("manifest: {e}"))?;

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
        let turn = take_upload_turn(&from.to_string(), json_out, &mut paused_for_others)?;
        let (hash, block, cycles, fee) =
            send_one(&mut wallet, from, program.clone(), &Instruction::Manifest(manifest))
                .await
                .context("manifest")?;
        drop(turn);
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
        (Some(before), Some(after)) if before >= after && !paused_for_others => before - after,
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
            "total_size": original_size,
            "stored_size": bundle.total_size,
            "compressed": compressed,
            "encoding": encoding_name(chosen.encoding),
            "version": version,
            "program": program_id.to_string(),
            "root": root_hex,
            "sha256": original_sha_hex,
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
    const V2_PROGRAM: &str = "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb";
    const V1_PROGRAM: &str = "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE";

    /// Deterministic bytes that don't compress (xorshift).
    fn noise(len: usize) -> Vec<u8> {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    /// Text that compresses well, like a site bundle.
    fn site_text(len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut i = 0u32;
        while out.len() < len {
            out.extend_from_slice(format!("<li><a href=\"/posts/{i}.html\">Post number {i}</a></li>\n").as_bytes());
            i += 1;
        }
        out.truncate(len);
        out
    }

    fn manifest_for(p: &Prepared, version: u8) -> Manifest {
        let txs = (0..p.bundle.total).map(|i| lez_chunk_core::sha256(&i.to_le_bytes())).collect();
        p.manifest(version, "site.tar".into(), "application/x-tar".into(), txs).unwrap()
    }

    #[test]
    fn put_plan_compresses_a_compressible_file_into_a_v2_manifest() {
        let data = site_text(300_000);
        let (raw, zstd) = candidates(&data, DEFAULT_PIECE_SIZE).unwrap();
        let zstd_form = zstd.as_ref().expect("zstd form");
        let chosen = choose(Compress::Auto, &raw, &zstd);
        assert!(std::ptr::eq(chosen, zstd_form), "auto takes zstd when it saves at least 5%");
        assert_eq!(chosen.encoding, ENCODING_ZSTD);
        assert!(chosen.bundle.total < raw.bundle.total, "{} pieces vs {}", chosen.bundle.total, raw.bundle.total);
        assert_eq!(manifest_version(chosen), VERSION_2);
        assert_eq!((chosen.original_size, chosen.original_sha256), (data.len() as u64, lez_chunk_core::sha256(&data)));
        assert!(describe_choice(Compress::Auto, &raw, chosen).starts_with(&format!("compressed with zstd, {} → ", data.len())));

        // The manifest it writes reads back to the original file.
        let manifest = manifest_for(chosen, manifest_version(chosen));
        assert_eq!((manifest.version, manifest.encoding, manifest.original_size), (VERSION_2, ENCODING_ZSTD, data.len() as u64));
        assert_eq!(manifest.total_size, chosen.bundle.total_size, "total_size is the stored size");
        let bytes = borsh::to_vec(&Instruction::Manifest(manifest.clone())).unwrap();
        let Instruction::Manifest(decoded) = borsh::from_slice::<Instruction>(&bytes).unwrap() else { panic!("a manifest") };
        assert_eq!(decoded, manifest);
        let pieces: Vec<&[u8]> = chosen.bundle.pieces.iter().map(Vec::as_slice).collect();
        assert_eq!(lez_chunk_core::verify_raw_pieces(&manifest, &pieces).unwrap(), data);

        // The fee plan counts the stored bytes: compressing costs less, about and at most.
        let price = |p: &Prepared| {
            let bytes = manifest_tx_bytes(p, manifest_version(p), "site.tar", "application/x-tar").unwrap();
            plan_fees(&upload_blocks(p, bytes, PutGas::unchecked(p)), &quote(8))
        };
        let (zplan, rplan) = (price(chosen), price(&raw));
        assert!(zplan.about < rplan.about && zplan.at_most < rplan.at_most, "{zplan:?} vs {rplan:?}");

        // Off keeps it raw (version 1 at 64 KiB pieces); On always compresses.
        assert!(std::ptr::eq(choose(Compress::Off, &raw, &zstd), &raw));
        assert_eq!(manifest_version(&raw), VERSION_1);
        assert!(std::ptr::eq(choose(Compress::On, &raw, &zstd), zstd_form));
    }

    #[test]
    fn small_incompressible_files_still_get_a_v1_manifest() {
        let data = noise(70_000);
        let (raw, zstd) = candidates(&data, DEFAULT_PIECE_SIZE).unwrap();
        let chosen = choose(Compress::Auto, &raw, &zstd);
        assert!(std::ptr::eq(chosen, &raw), "zstd doesn't save 5% on noise");
        assert_eq!((chosen.encoding, chosen.bundle.total, manifest_version(chosen)), (ENCODING_NONE, 2, VERSION_1));
        let manifest = manifest_for(chosen, VERSION_1);
        // Exactly the version 1 layout: no encoding or original_size on the wire.
        let v1_len = 1 + 32 + 8 + 4 + 4 + 32 + (4 + 8) + (4 + 17) + 4 + 32 * 2;
        assert_eq!(borsh::to_vec(&manifest).unwrap().len(), v1_len);
        assert_eq!(manifest.file_sha256, lez_chunk_core::sha256(&data));
        assert!(describe_choice(Compress::Auto, &raw, chosen).starts_with("not compressed"));

        // Raw in pieces over 64 KiB needs version 2 (version 1 readers stop at 64 KiB).
        let (big, _) = candidates(&data, 131_072).unwrap();
        assert_eq!((big.bundle.total, manifest_version(&big)), (1, VERSION_2));
        assert!(candidates(&data, MAX_PIECE as u32 + 1).is_err());
        assert!(candidates(&data, MAX_PIECE as u32).is_ok());
    }

    #[test]
    fn auto_compression_needs_five_percent() {
        // Mostly noise with a compressible tail: whether zstd saves 5% decides.
        for (noise_len, text_len, expect_zstd) in [(95_000, 5_000, false), (60_000, 40_000, true)] {
            let mut data = noise(noise_len);
            data.extend(site_text(text_len));
            let (raw, zstd) = candidates(&data, DEFAULT_PIECE_SIZE).unwrap();
            let z = zstd.as_ref().unwrap();
            let saves = z.bundle.total_size * 100 <= raw.bundle.total_size * 95;
            assert_eq!(saves, expect_zstd, "{noise_len}+{text_len}: {} → {}", raw.bundle.total_size, z.bundle.total_size);
            assert_eq!(choose(Compress::Auto, &raw, &zstd).encoding == ENCODING_ZSTD, expect_zstd);
        }
    }

    fn quote(base: u64) -> FeeStateQuote {
        FeeStateQuote {
            height: 9_126,
            base_fee_exec: base,
            base_fee_stor: base,
            next_base_fee_exec_floor: base,
            next_base_fee_exec_ceiling: base + 1,
            next_base_fee_stor_floor: base,
            next_base_fee_stor_ceiling: base + 1,
            max_gas_exec: fee_core::market::MAX_GAS_EXEC,
            max_gas_stor: fee_core::market::MAX_GAS_STOR,
        }
    }

    /// The 2026-12-07 headless test's receipts (`getTransactionReceipt`, program Gh1q…CRVb,
    /// base fees 8 / 8): a piece's billed bytes are exact and its cycles close.
    #[test]
    fn piece_and_manifest_costs_match_the_testnet_receipts() {
        // (piece bytes, gas_exec, gas_stor)
        for (len, cycles, billed) in [(64, 5_145, 549), (101, 5_167, 586), (213, 5_337, 698), (332, 5_530, 817), (2_519, 8_845, 3_004), (51_200, 83_112, 51_685)] {
            assert_eq!(piece_tx_bytes(len), billed, "{len} bytes");
            let expected = expected_piece_cycles(len);
            assert!(expected >= cycles && expected - cycles <= cycles / 50 + 60, "{len} bytes: {expected} vs {cycles}");
        }
        // Manifests: random.bin (version 1, raw, 1 piece) billed 600 bytes, 8,129 cycles; a
        // version 2 manifest of compressible.txt 616 bytes, 8,275 cycles; site-text.tar (two
        // pieces) 644 bytes, 8,616 cycles.
        let (raw, _) = candidates(&noise(51_200), DEFAULT_PIECE_SIZE).unwrap();
        assert_eq!(manifest_tx_bytes(&raw, VERSION_1, "random.bin", "application/octet-stream").unwrap(), 600);
        let (_, zstd) = candidates(&site_text(102_420), DEFAULT_PIECE_SIZE).unwrap();
        let z = zstd.unwrap();
        assert_eq!(z.bundle.total, 1);
        assert_eq!(manifest_tx_bytes(&z, VERSION_2, "compressible.txt", "text/plain; charset=utf-8").unwrap(), 616);
        for (pieces, cycles) in [(1, 8_275), (2, 8_616)] {
            let expected = expected_manifest_cycles(pieces);
            assert!(expected >= cycles && expected - cycles <= 400, "{pieces}: {expected} vs {cycles}");
        }
    }

    /// Journeys 02 and 03 of the 2026-12-07 headless test: 0.20.4 showed 3,233,136 and
    /// 4,172,584 LEZ; 165,920 and 1,148,208 were paid. "about" is now within 1%, and "at most"
    /// covers what was held from the payer while they ran (limit and bytes at base fee 8).
    #[test]
    fn about_is_close_to_what_was_paid_and_at_most_covers_the_reserve() {
        let q = quote(8);
        let (_, zstd) = candidates(&site_text(102_420), DEFAULT_PIECE_SIZE).unwrap();
        let z = zstd.unwrap();
        // The stored size of journey 02 (2,519 bytes) stands in for this text's.
        let blocks = vec![
            vec![TxCost { bytes: piece_tx_bytes(2_519), cycles: expected_piece_cycles(2_519), limit: 600_000 }],
            vec![TxCost { bytes: 616, cycles: expected_manifest_cycles(1), limit: 600_000 }],
        ];
        let plan = plan_fees(&blocks, &q);
        assert!(plan.about.abs_diff(165_920) * 100 <= 165_920, "{plan:?}");
        assert!(plan.at_most >= (600_000 + 3_004) * 8 + (600_000 + 616) * 8, "{plan:?}");
        assert_eq!(plan.blocks, 2);
        // The same through PutGas::unchecked for the real text: the limits a put sends with.
        let gas = PutGas::unchecked(&z);
        assert_eq!((gas.piece_limit, gas.manifest_limit), (600_000, 600_000));
        let raw = candidates(&noise(51_200), DEFAULT_PIECE_SIZE).unwrap().0;
        let bytes = manifest_tx_bytes(&raw, VERSION_1, "random.bin", "application/octet-stream").unwrap();
        let plan = plan_fees(&upload_blocks(&raw, bytes, PutGas::unchecked(&raw)), &q);
        assert!(plan.about.abs_diff(1_148_208) * 100 <= 1_148_208, "{plan:?}");
        assert!(plan.at_most > plan.about * 5, "{plan:?}");
    }

    /// Full blocks of pieces raise the storage base fee the next block pays; "at most" climbs
    /// as fast as LEZ allows and never passes the max_fee each transaction declares.
    #[test]
    fn fees_climb_over_a_long_upload() {
        let data = noise(30 * 65_536);
        let (raw, _) = candidates(&data, DEFAULT_PIECE_SIZE).unwrap();
        let bytes = manifest_tx_bytes(&raw, VERSION_1, "big.bin", "application/octet-stream").unwrap();
        let blocks = upload_blocks(&raw, bytes, PutGas::unchecked(&raw));
        assert_eq!(blocks.iter().map(Vec::len).collect::<Vec<_>>(), vec![15, 15, 1]);
        let plan = plan_fees(&blocks, &quote(8));
        let flat: u128 = blocks.iter().flatten().map(|tx| u128::from(tx.cycles + tx.bytes) * 8).sum();
        assert!(plan.about > flat, "the second block pays a higher storage fee");
        let caps: u128 = blocks.iter().flatten().map(|tx| max_fee_for(tx.limit)).sum();
        let at_eight: u128 = blocks.iter().flatten().map(|tx| u128::from(tx.limit + tx.bytes) * 8).sum();
        assert!(plan.at_most > at_eight && plan.at_most <= caps, "{plan:?}");
    }

    #[test]
    fn bigger_pieces_send_fewer_at_once_and_assume_more_cycles() {
        assert_eq!(max_in_flight(DEFAULT_PIECE_SIZE), MAX_IN_FLIGHT);
        assert_eq!(max_in_flight(1024), MAX_IN_FLIGHT);
        assert_eq!(max_in_flight(131_072), 7);
        assert_eq!(max_in_flight(MAX_PIECE as u32), 2);
        assert_eq!(unchecked_piece_cycles(65_536), PIECE_UNCHECKED_CYCLES);
        assert_eq!(unchecked_piece_cycles(MAX_PIECE), 7 * PIECE_UNCHECKED_CYCLES);
        assert_eq!(unchecked_piece_cycles(10), MANIFEST_UNCHECKED_CYCLES);
    }

    /// Saved `getTransaction` answers (`[base64 transaction, block]`) from the live testnet.
    struct Saved(std::collections::HashMap<String, serde_json::Value>);

    impl TxSource for Saved {
        async fn transaction(&self, hash: HashType) -> Result<Option<LeeTransaction>> {
            let Some(answer) = self.0.get(&hex_encode(&hash.0)) else { return Ok(None) };
            let (tx, _block): (LeeTransaction, u64) = serde_json::from_value(answer.clone())?;
            assert_eq!(tx.hash(), hash, "the saved transaction is the one asked for");
            Ok(Some(tx))
        }
    }

    fn live_v2_fixture() -> (Saved, HashType) {
        let text = include_str!("../tests/fixtures/chunk-v2-live-site-text.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let txs = fixture["transactions"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        (Saved(txs), parse_address(fixture["manifest"].as_str().unwrap()).unwrap())
    }

    /// The first v2 file on the testnet (site-text.tar, 748,544 bytes stored as 86,832 zstd bytes
    /// in 2 pieces, program Gh1q…CRVb), read through the same path as `names chunk get`.
    #[test]
    fn reads_the_live_v2_file_from_saved_transactions() {
        let (saved, manifest_hash) = live_v2_fixture();
        assert_eq!(format_address(&manifest_hash), "zz3MgqSM5AzPQMtbnmETiw71PuVnGmx9U83j8AyonzxCZD1dAipc7");
        let program = |id: &str| parse_public_account(id).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();

        let (manifest, bytes) = rt.block_on(fetch(&saved, &[program(V2_PROGRAM), program(V1_PROGRAM)], manifest_hash)).unwrap();
        assert_eq!((manifest.version, manifest.encoding), (VERSION_2, ENCODING_ZSTD));
        assert_eq!((manifest.total_size, manifest.total, manifest.original_size), (86_832, 2, 748_544));
        assert_eq!(manifest.filename, "site-text.tar");
        assert_eq!(bytes.len(), 748_544);
        assert_eq!(hex_encode(&lez_chunk_core::sha256(&bytes)), "6ef034f7a7ac2823cae7dcd51521237508048df3a7ecee44d720d5e18307d9da");
        assert_eq!(describe_encoding(&manifest), "version 2, zstd: 86832 bytes stored");

        // Any program is accepted with no list; a list without the file's program refuses it.
        assert!(rt.block_on(fetch(&saved, &[], manifest_hash)).is_ok());
        let refused = rt.block_on(fetch(&saved, &[program(V1_PROGRAM)], manifest_hash)).unwrap_err();
        assert!(format!("{refused:#}").contains("not a lez-chunk program of this network"), "{refused:#}");

        // A piece is not a manifest, and a missing transaction is said plainly.
        let piece = HashType(manifest.piece_txs[0]);
        assert!(format!("{:#}", rt.block_on(fetch(&saved, &[], piece)).unwrap_err()).contains("is a piece, not a manifest"));
        let mut gone = Saved(saved.0.clone());
        gone.0.remove(&hex_encode(&manifest.piece_txs[1]));
        assert!(format!("{:#}", rt.block_on(fetch(&gone, &[], manifest_hash)).unwrap_err()).contains("is not on the chain"));
    }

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
        let dir = crate::test_support::TempDir::new("chunk");
        let path = dir.join("state").join("upload.lezchunk.json");

        let mut state = load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE, V2_PROGRAM).unwrap();
        assert!(state.sent.is_empty());
        assert_eq!(state.manifest, None);

        state.sent.insert(0, SAMPLE_HEX.to_owned());
        state.manifest = Some(SAMPLE_HEX.to_owned());
        save_state(&path, &state).unwrap();

        let reloaded = load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE, V2_PROGRAM).unwrap();
        assert_eq!(reloaded, state);

        // Another file root or piece size is refused rather than overwriting progress.
        assert!(load_state(&path, &"ff".repeat(32), DEFAULT_PIECE_SIZE, V2_PROGRAM).is_err());
        assert!(load_state(&path, SAMPLE_HEX, 4096, V2_PROGRAM).is_err());
        // Pieces sent to one program are never finished on another: a reader takes pieces only
        // from the manifest's program.
        let other = load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE, V1_PROGRAM).unwrap_err();
        assert!(format!("{other:#}").contains("move it away"), "{other:#}");
        // A state file from before format v2 names no program: refused once anything was sent.
        let mut old = serde_json::to_value(&state).unwrap();
        old.as_object_mut().unwrap().remove("program");
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE, V2_PROGRAM).is_err());
        old["sent"] = serde_json::json!({});
        old["manifest"] = serde_json::Value::Null;
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let fresh = load_state(&path, SAMPLE_HEX, DEFAULT_PIECE_SIZE, V2_PROGRAM).unwrap();
        assert_eq!(fresh.program.as_deref(), Some(V2_PROGRAM));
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
            "--max-fee",
            "25000000",
        ])
        .unwrap();
        assert!(crate::runs_off_home(&cli.command));
        match cli.command {
            crate::Command::Chunk(ChunkCommand::Put {
                file,
                from,
                mime,
                piece_size,
                compress,
                json,
                state,
                dry_run,
                max_fee,
            }) => {
                assert_eq!(
                    compress,
                    Compress::Auto,
                    "compression is on when it helps unless asked otherwise"
                );
                assert_eq!(file, PathBuf::from("/tmp/a.png"));
                assert_eq!(from.as_deref(), Some("Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE"));
                assert_eq!(mime.as_deref(), Some("image/png"));
                assert_eq!(piece_size, 32768);
                assert!(json);
                assert_eq!(state, Some(PathBuf::from("/tmp/a.state.json")));
                assert!(dry_run);
                assert_eq!(max_fee, Some(25_000_000));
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

        // 0.20.5: the folder sheet's plan, every file at once.
        let plan = crate::Cli::try_parse_from([
            "names", "chunk", "plan", "--json", "--extra-bytes", "300", "--extra-bytes", "90", "--", "/tmp/a.html", "/tmp/b.css",
        ])
        .unwrap();
        match plan.command {
            crate::Command::Chunk(ChunkCommand::Plan { files, extra_bytes, piece_size, compress, json }) => {
                assert_eq!(files, vec![PathBuf::from("/tmp/a.html"), PathBuf::from("/tmp/b.css")]);
                assert_eq!(extra_bytes, vec![300, 90]);
                assert_eq!((piece_size, compress, json), (DEFAULT_PIECE_SIZE, Compress::Auto, true));
            }
            _ => panic!("expected chunk plan"),
        }
        assert!(crate::Cli::try_parse_from(["names", "chunk", "plan", "--json"]).is_err(), "a plan needs files");
    }
}
