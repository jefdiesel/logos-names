//! `names`: command-line client for the Logos Names registry.
//!
//! Signing and fee payment go through the LEZ wallet, so the wallet home
//! (`LEE_WALLET_HOME_DIR`, default `~/.lee/wallet`) must hold the key of the
//! account that owns the name. `names wallet` is that wallet's own command line,
//! built in, so nothing else needs installing.
//!
//! The chain never sees a name: every command derives the name's identifier and
//! key here, and what the name resolves to is sealed and opened on this side.

use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use clock_core::{CLOCK_PROGRAM_ACCOUNT_ID, ClockAccountData, clock_account_id};
use common::{HashType, transaction::LeeTransaction};
use lee::{
    PublicTransaction, Simulation,
    privacy_preserving_transaction::circuit::ProgramCatalog,
    program::Program,
    public_transaction::{Message as TxMessage, WitnessSet},
    simulate_public_transaction,
};
use lee_core::{
    NullifierPublicKey, PrivateAccountKind,
    account::{AccountId, Actor},
    execution_state::Authority,
    program::{PROGRAM_LOADER_ACCOUNT_ID, PdaSeed, ProgramHeader},
};
use names_core::{
    GRACE_MS, Instruction, LengthProof, MAX_COMMIT_AGE_MS, MIN_COMMIT_AGE_MS, MODE_DEPOSIT, MODE_FEE,
    LEGACY_SUFFIX, Message as RegistryMessage, NAME_SUFFIX, PUBLIC_MIN_COMMIT_AGE_MS,
    PUBLIC_TIME_WINDOW_MS, SiteDirOp, TERM_PERMANENT, TIER_LOCKED, TIER_THREE, TIME_WINDOW_MS, NameId,
    commitment_seed, deposit_address, name_seeds, nft_token_address, nft_token_id, price_tier_for_len,
    sale_split, settings_seed, shortlist, split_subname, subname_page_address, subname_record_address,
    tiered_id, NameRecord, Page, Settings, commitment,
    normalize_name, owner_tag, page_address, record_address, settings_address,
    validate_name,
};
use names_seal::{
    Derived, PageContent, Profile, TextRecord, derive, open_page, open_profile, seal_page,
    seal_profile, validate_page, validate_profile, validate_text_key,
};
use program_loader_core::LoaderActorState as _;
use rpc::Rpc;
use wallet::{
    AccountIdentity, AccountMention, FeeParams, PASSWORD_ENV_VAR, WalletCore, WalletSequencerClient as _,
    account::AccountIdWithPrivacy,
    config::{SequencerConnectionData, WalletConfigOverrides},
    max_fee_for,
    program_facades::{
        CreditDelivery, native_token_transfer::NativeTokenTransfer, program_loader::ProgramLoader,
    },
    utils::{fetch_config_path, fetch_persistent_storage_path, read_password},
};

/// This wallet's own accounts and names, kept next to the wallet so commands don't
/// need account IDs. Written by `names setup` and `names register`.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Defaults {
    public: Option<String>,
    private: Option<String>,
    #[serde(default)]
    names: Vec<String>,
    /// Commitments made but not yet revealed, by name, so an interrupted
    /// `register` picks up where it stopped.
    #[serde(default)]
    pending: std::collections::BTreeMap<String, Pending>,
    /// Names to make public as soon as their registration finishes (`--public`). A name stays
    /// here until it is public, so a conversion that stopped is not forgotten.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    then_public: Vec<String>,
    /// Why making a name public stopped, by name, for `names mine` and the app.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    public_failed: std::collections::BTreeMap<String, String>,
    /// The public account funded for a name's gas by a `make-public` that stopped before
    /// handing the name to it, by name: the next try uses it instead of funding another.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    gas_accounts: std::collections::BTreeMap<String, String>,
    /// Registrations finishing in the background (`names register` without `--wait`), by
    /// name: the process's id, until it ends. The Basecamp module counts them as busy, since
    /// they prove and save the wallet (wallet-job-allowed-while-detached-registration-pending).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    background: std::collections::BTreeMap<String, u32>,
    /// This wallet's anonymous name, held by its own private account (`names anon`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anon: Option<String>,
    /// The token program `names token` uses when `--token-program` is not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token_program: Option<String>,
    /// Nicknames for this wallet's accounts, by `Public/<id>` or `Private/<id>`, shown in
    /// the app (`names module account-label`). The LEZ wallet's own labels can't be changed
    /// or removed once set, so these are kept here.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    labels: std::collections::BTreeMap<String, String>,
    /// Per-token public holding accounts (`token:<first 8 of definition>`), keyed by token
    /// definition account ID -> public account ID, for Logos's official token program.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    token_accounts: std::collections::BTreeMap<String, String>,
    /// How long, in milliseconds, this computer last took to prove a private commit or
    /// registration, so the next one claims a time that allows for it (`proving_lead`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proof_ms: Option<u64>,
}

/// How far ahead of the chain's time a private commit or registration claims its time, for a
/// proof that took `measured` milliseconds last time. The program takes one only in a block
/// dated in `[claimed, claimed + TIME_WINDOW_MS)`, and the proof is made after the time is
/// claimed, so a proof longer than the window always arrived too late. Claiming later moves
/// the window to where the proof ends: half a window short of the last proof, so one that
/// runs up to five minutes faster or slower than last time still lands. A later claim gives
/// nothing away: no block dated before it takes the call, so a commitment still really waits
/// MIN_COMMIT_AGE_MS, and a reveal still waits for the commitment to be that old before its
/// proof begins. One that arrives early is dropped and charged nothing, like a late one.
fn proving_lead(measured: Option<u64>) -> u64 {
    const MAX_LEAD_MS: u64 = 60 * 60 * 1000;
    measured.map_or(0, |ms| ms.saturating_sub(TIME_WINDOW_MS / 2)).min(MAX_LEAD_MS)
}

/// How long proving takes here, in words: as measured last time, when there is a measurement.
fn proving_words() -> String {
    match load_defaults().proof_ms {
        Some(ms) => format!("about {} minutes, as last time", ms.div_ceil(60_000).max(1)),
        None => "a few minutes".to_owned(),
    }
}

/// Whether `name` is queued to be made public (`then_public`), as its registration goes on. A
/// new commitment says it afresh from `public` (`--public`), so a `--public` that was refused
/// before its commitment leaves nothing behind for a later plain registration to act on. A
/// resumed one keeps what was asked when it was made, and `--public` can still ask it now.
fn queue_public(then_public: &mut Vec<String>, name: &str, public: bool, fresh: bool) {
    let queued = then_public.iter().any(|queued| queued == name);
    if public && !queued {
        then_public.push(name.to_owned());
    } else if !public && fresh && queued {
        then_public.retain(|queued| queued != name);
    }
}

/// How long a commitment must wait before its reveal: 5 minutes for a public
/// `CommitPublic`, 15 minutes for a private `Commit`.
fn commit_wait_ms(public: bool) -> u64 {
    if public { PUBLIC_MIN_COMMIT_AGE_MS } else { MIN_COMMIT_AGE_MS }
}

/// How long a commit or reveal's claimed timestamp stays valid: 1 minute for a public
/// transaction, 10 minutes for a private one.
fn commit_window_ms(public: bool) -> u64 {
    if public { PUBLIC_TIME_WINDOW_MS } else { TIME_WINDOW_MS }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Pending {
    owner: String,
    secret: String,
    made: u64,
    /// Whether this commitment was sent publicly (`CommitPublic`, 5-minute wait).
    /// Entries saved before v0.4.0 omit this field and default to `false` (15-minute wait).
    #[serde(default)]
    public: bool,
    /// Why the last reveal gave up, so `names mine` can say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}

fn defaults_path() -> Result<PathBuf> {
    Ok(fetch_persistent_storage_path()?.with_file_name("names.json"))
}

/// How far `names register` goes before it returns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Finish {
    /// Commit, wait, reveal (`--wait`).
    Wait,
    /// Commit, then a background `names register --wait` finishes it.
    Background,
    /// Commit and stop (`--commit-only`): a later `register --wait` resumes it.
    CommitOnly,
}

/// Holds names.json for one read-modify-write: the lock beside the wallet that every save of
/// the wallet takes too (`wallet_lock`), or none when there is no wallet folder yet.
fn defaults_lock() -> Result<Option<std::fs::File>> {
    let storage = fetch_persistent_storage_path()?;
    if storage.parent().is_some_and(|dir| dir.exists()) {
        wallet_lock(&storage).map(Some)
    } else {
        Ok(None)
    }
}

fn load_defaults() -> Defaults {
    defaults_path()
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_defaults(defaults: &Defaults) -> Result<()> {
    std::fs::write(defaults_path()?, serde_json::to_vec_pretty(defaults)?)?;
    Ok(())
}

/// Where the locked-name list (SPEC.md §8.1) is published: one fixed file per list, named
/// by its root, so a release can never swap it. Only registering needs it, so it isn't built
/// into the CLI: the first registration downloads it (about 61 MB) and keeps it. Everyone gets
/// the same whole file, so nobody learns which name a registration is for.
const SHORTLIST_URL: &str =
    "https://github.com/jefdiesel/logos-names/releases/download/shortlist-9778bed4/shortlist.bin";
/// The most the list may be: a download larger than this is refused.
const MAX_SHORTLIST: u64 = 128 * 1024 * 1024;

/// Where the list is kept once downloaded: `NAMES_SHORTLIST` if set (a file you already have,
/// such as the repository's `shortlist/shortlist.bin`), else the user's cache folder, under the
/// root it must have.
fn shortlist_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("NAMES_SHORTLIST") {
        return Ok(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| anyhow!("no home folder for the locked-name list"))?;
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| {
        if cfg!(target_os = "macos") { home.join("Library/Caches") } else { home.join(".cache") }
    });
    Ok(cache.join("logos-names").join(format!("shortlist-{}.bin", hex::encode(&names_core::SHORTLIST_ROOT[..4]))))
}

/// Downloads the list to `path`: to a temporary file beside it, renamed once it is whole.
/// It is checked against the program's root by [`short_list`] before any use.
fn download_shortlist(path: &std::path::Path) -> Result<()> {
    let url = std::env::var("NAMES_SHORTLIST_URL").unwrap_or_else(|_| SHORTLIST_URL.to_owned());
    eprintln!("downloading the list of locked names (about 61 MB, once; only registering needs it) from {url}");
    let dir = path.parent().ok_or_else(|| anyhow!("no folder for the locked-name list"))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let bytes = ureq::get(&url)
        .call()
        .with_context(|| format!("cannot download the locked-name list from {url}"))?
        .body_mut()
        .with_config()
        .limit(MAX_SHORTLIST)
        .read_to_vec()
        .context("the locked-name list download broke off")?;
    let partial = path.with_extension("part");
    std::fs::write(&partial, &bytes).with_context(|| format!("cannot write {}", partial.display()))?;
    std::fs::rename(&partial, path).with_context(|| format!("cannot keep {}", path.display()))?;
    Ok(())
}

/// Reads and verifies a locked-name list from `path`. When `drop_on_mismatch` is true (a
/// downloaded cache copy, not `NAMES_SHORTLIST`), a wrong or damaged file is removed so the
/// next try downloads it again.
fn load_shortlist_file(path: &std::path::Path, drop_on_mismatch: bool) -> Result<shortlist::ShortList> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    if bytes.len() % 33 != 0 {
        bail!("{} is not a locked-name list", path.display());
    }
    let leaves = bytes
        .chunks_exact(33)
        .map(|chunk| shortlist::Leaf { id: chunk[..32].try_into().expect("32 bytes"), tier: chunk[32] })
        .collect();
    let list = shortlist::ShortList::from_sorted_leaves(leaves).map_err(|reason| anyhow!("{reason}"))?;
    if list.root() != names_core::SHORTLIST_ROOT {
        // A wrong or damaged file: drop the cached copy so the next try downloads it again.
        if drop_on_mismatch {
            let _ = std::fs::remove_file(path);
        }
        bail!("{} is not the list the registry program commits to (its root differs)", path.display());
    }
    Ok(list)
}

/// The locked-name list, read once: downloaded the first time a registration needs it, and
/// refused unless it rebuilds to the root the registry program has built in.
fn short_list() -> Result<&'static shortlist::ShortList> {
    static LIST: std::sync::OnceLock<Result<shortlist::ShortList, String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let load = || -> Result<shortlist::ShortList> {
            let path = shortlist_path()?;
            if !path.is_file() {
                if std::env::var_os("NAMES_SHORTLIST").is_some() {
                    bail!("NAMES_SHORTLIST names {}, which isn't a file", path.display());
                }
                download_shortlist(&path)?;
            }
            load_shortlist_file(&path, std::env::var_os("NAMES_SHORTLIST").is_none())
        };
        load().map_err(|error| format!("{error:#}"))
    })
    .as_ref()
    .map_err(|reason| anyhow!("the locked-name list: {reason}"))
}

/// The proof of where `id` sits relative to the short-name list, and its tier.
/// A public holder's account on its name's profile, when the profile has none: a name is an
/// address (SPEC.md §5). A private holder is never written, which would unmask it; its
/// receiving keys are its address. An account already there (a shop's) is kept. Returns
/// whether it was added.
fn complete_account(profile: &mut Profile, holder: AccountId, holder_private: bool) -> bool {
    if holder_private || profile.account.is_some() {
        return false;
    }
    profile.account = Some(holder.into_value());
    true
}

fn length_proof_with(list: &shortlist::ShortList, id: &NameId) -> Result<(LengthProof, u8)> {
    let proof = list.prove(id).map_err(|reason| anyhow!("no length proof: {reason}"))?;
    let tier = shortlist::verify(&names_core::SHORTLIST_ROOT, id, &proof)
        .map_err(|reason| anyhow!("the length proof does not hold: {reason}"))?;
    Ok((proof, tier))
}

fn length_proof(id: &NameId) -> Result<(LengthProof, u8)> {
    length_proof_with(short_list()?, id)
}

fn register_log(name: &str) -> Result<PathBuf> {
    Ok(fetch_persistent_storage_path()?.with_file_name(format!("names-register-{name}.log")))
}

fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    hex::decode(text).ok()?.try_into().ok()
}

/// The account a command uses when none is given: the setup's private account.
fn default_private() -> Result<AccountId> {
    load_defaults()
        .private
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| anyhow!("no account given and none set up; run `names setup` first, or pass one"))
}

/// The text entry linking a name to a Logos account (an AccountLog address).
const LOGOS_ACCOUNT_KEY: &str = "logos.account";

/// The programs' accounts `names bridge` refuses: the network profile's registry and its
/// retired ones (a bridge to one lands where nobody can use it,
/// cli-bridge-retired-registry-account-accepted), and the ones named by `--program` and
/// `--token-program`.
fn bridge_sinks(net: &network::Network, program: Option<AccountId>, token_program: Option<AccountId>) -> Vec<AccountId> {
    net.registry.iter().chain(&net.retired_registries).filter_map(|program| program.parse().ok()).chain(program).chain(token_program).collect()
}

#[derive(Parser)]
#[command(
    name = "names",
    // The LEZ line this CLI speaks: the Names module runs only a CLI marked LEZ v0.4 on LEZ 0.4.
    version = concat!(env!("CARGO_PKG_VERSION"), " (LEZ ", env!("NAMES_LEZ_TAG"), ")"),
    about = "Register and resolve Logos names",
    long_about = "Register and resolve Logos names on the Logos Execution Zone (LEZ).\n\n\
        Looking a name up needs no setup. Anything that changes the chain signs and pays \
        through the LEZ wallet, built in as `names wallet`, whose keys live in \
        LEE_WALLET_HOME_DIR (default ~/.lee/wallet).\n\n\
        Getting started, holding a name anonymously:\n  \
        names resolve jef\n  \
        names setup                                (makes a public and a private account)\n  \
        fund the public account with testnet tokens from your LEZ wallet (or `names bridge`)\n  \
        names setup                                (again: moves some to the private account)\n  \
        names register <name>\n\n\
        The chain never sees a name, and never sees a private holder: names are turned \
        into identifiers and keys on this machine, and a private holder's changes are \
        proven here. Guide: https://logos-names.wrapit.workers.dev/"
)]
struct Cli {
    /// Account ID of the deployed registry program. Defaults to the one on the public LEZ testnet.
    #[arg(long, env = "LOGOS_NAMES_PROGRAM", global = true)]
    program: Option<AccountId>,

    /// Sequencer to use. Defaults to the public LEZ testnet, unless `--program` is
    /// given, in which case the wallet's own config decides.
    #[arg(long, env = "LOGOS_NAMES_RPC", global = true)]
    rpc: Option<String>,

    /// Account ID of the token program `names token` uses. Falls back to `token_program` in
    /// `names.json` next to the wallet, then the network profile's `programs.token`.
    #[arg(long, env = "NAMES_TOKEN_PROGRAM", global = true, value_parser = parse_account)]
    token_program: Option<AccountId>,

    /// Account ID of the Associated Token Account (ATA) program. Defaults to the network
    /// profile's `programs.ata`.
    #[arg(long, env = "NAMES_ATA_PROGRAM", global = true, value_parser = parse_account)]
    ata_program: Option<AccountId>,

    /// Account ID of the testnet faucet (`token_mint_authority`) program. Defaults to the
    /// network profile's `programs.faucet`.
    #[arg(long, env = "NAMES_FAUCET_PROGRAM", global = true, value_parser = parse_account)]
    faucet_program: Option<AccountId>,

    /// Account ID of the AMM program `names swap` uses. Defaults to the network profile's
    /// `programs.amm`.
    #[arg(long, env = "NAMES_AMM_PROGRAM", global = true, value_parser = parse_account)]
    amm_program: Option<AccountId>,

    /// Account ID of the live AMM config PDA `names swap` uses. Defaults to the network
    /// profile's `programs.amm_config`.
    #[arg(long, env = "NAMES_AMM_CONFIG", global = true, value_parser = parse_account)]
    amm_config: Option<AccountId>,

    /// Account ID of the wLEZ wrapper program `names wrap` and `names unwrap` use. Defaults to
    /// the network profile's `wrapped_native.program`.
    #[arg(long, env = "NAMES_WLEZ_PROGRAM", global = true, value_parser = parse_account)]
    wlez_program: Option<AccountId>,

    /// The LEZ zone this command runs on, instead of the one in use: `home`, a zone's
    /// name, or its channel (`names zone list` shows them). Not together with `--rpc`.
    #[arg(long, env = "LOGOS_NAMES_ZONE", global = true)]
    zone: Option<String>,

    /// Account ID of the NFT program `names nft` uses (Logos's reference NFT program). None
    /// is built in: every deployment is a different program (docs/wallet/NFT.md).
    #[arg(long, env = "NAMES_NFT_PROGRAM", global = true, value_parser = parse_account)]
    nft_program: Option<AccountId>,

    /// The network profile: a name (`lez-testnet`, `local`, ... or your own file in
    /// ~/.config/logos-names/networks/<name>.json) or a path to one. It gives the sequencer,
    /// the LEZ version, the pinned zone and the registry; `--rpc` and `--program` still win.
    #[arg(long, env = "LOGOS_NAMES_NETWORK", global = true)]
    network: Option<String>,

    /// How to speak to the token program: `prototype` is the one in `wallet-tokens/`.
    #[arg(long, env = "NAMES_TOKEN_CODEC", global = true, default_value = "prototype", value_parser = tokens::CODECS)]
    token_codec: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Set up this machine: a wallet with a public and a private account. Fund the
    /// public one with testnet tokens and run it again, and it moves some of them to
    /// the private account; after that, `register` and `pay` need no account arguments.
    Setup {
        /// How much of the public account's tokens to move to the private account.
        /// The default covers a few names' deposits and private changes: on LEZ 0.4 each
        /// private transaction reserves its fee in the proof, about 5,400,000 at the
        /// lowest base fees. Default 50,000,000; asked for and not made, it is an error.
        #[arg(long, value_parser = parse_shield, allow_hyphen_values = true)]
        shield: Option<u128>,
    },
    /// Show this wallet's accounts and balances.
    Balance {
        /// Read no public account's balance (0.21.18): each public line says `not-read`. The
        /// catch-up with the chain, the private balances and the payments waiting are as
        /// before; none of those sends an account id. The Basecamp module reads each public
        /// account on its own, spaced, so one read never names every account together.
        #[arg(long)]
        no_public: bool,
    },
    /// Claim the payments waiting for this wallet: a payment to your name's private keys
    /// waits as a pending credit until you claim it. Each claim is a private transaction
    /// (several minutes of proving) whose fee another private account of yours pays.
    Receive {
        /// The private account that pays each claim's fee; by default the one holding the most.
        #[arg(long, value_parser = parse_account)]
        fee_from: Option<AccountId>,
        /// Only list what is waiting.
        #[arg(long)]
        list: bool,
        /// Claim even what is worth less than claiming it costs (a small fee refund).
        #[arg(long)]
        all: bool,
    },
    /// List the names this wallet holds. A name someone transferred to you is listed
    /// once you `--add` it: the chain is checked that this wallet holds it.
    Mine {
        /// A name this wallet holds but doesn't list yet, such as one transferred to it.
        #[arg(long, value_parser = parse_name)]
        add: Option<String>,
        /// Also look for held names nothing lists yet: the names ported into this registry
        /// (one read each), so a name handed or transferred here shows without `--add`.
        #[arg(long)]
        discover: bool,
    },
    /// Claim a name that is unregistered or has lapsed, paying the registry's price.
    Register {
        #[arg(value_parser = parse_name)]
        name: String,
        /// Account that will own the name and pay for it; the wallet must hold its
        /// key. Defaults to the private account from `names setup`, which never
        /// appears on chain; each change then takes a proof of a few minutes.
        #[arg(long, value_parser = parse_account)]
        owner: Option<AccountId>,
        /// How long to hold the name: 30d, 1y, 5y or permanent.
        #[arg(long, default_value = "1y", value_parser = parse_term)]
        term: u8,
        /// Claim this time, in milliseconds, instead of reading the chain's clock.
        #[arg(long, hide = true)]
        now: Option<u64>,
        /// Stay until the name is registered. Without it, `register` returns once
        /// the commitment is made and finishes in the background (`names mine`
        /// shows when it's done).
        #[arg(long)]
        wait: bool,
        /// Make the commitment and stop, with nothing left running: a later `register` (with
        /// `--wait`) for the same owner resumes it and reveals once it is old enough. Prints
        /// `reveal-ready-at <ms>` (the chain time the reveal may be sent from). The Basecamp
        /// module runs the two steps as two short jobs, so the wallet is free in between.
        #[arg(long, conflicts_with = "wait")]
        commit_only: bool,
        /// Once registered (privately), move it to a new public account funded
        /// privately for gas, as `names make-public` does: its posts then take one
        /// block, and nothing links that account to you.
        #[arg(long)]
        public: bool,
    },
    /// Hold a name for longer (30d, 1y, 5y or permanent). Anyone may pay for it.
    Renew {
        #[arg(value_parser = parse_name)]
        name: String,
        /// How long to add: 30d, 1y, 5y or permanent.
        #[arg(long, default_value = "1y", value_parser = parse_term)]
        term: u8,
        /// Account that pays; the wallet must hold its key. Defaults to the owner.
        #[arg(long, value_parser = parse_account)]
        payer: Option<AccountId>,
    },
    /// Set the registry's admin, treasury, prices, premium and NFT program. The first
    /// settings are signed by the registry program's own account (the wallet must hold the
    /// program's key) and bind the NFT program for good; afterwards the admin's key signs.
    Configure {
        #[arg(long)]
        admin: AccountId,
        /// Account the fees are paid to.
        #[arg(long)]
        treasury: AccountId,
        /// Prices in base units separated by commas: 12 values (3 length tiers x 4 terms:
        /// 30d,1y,5y,permanent), 4 values (all tiers), or 3 legacy values (30d,1y,5y).
        #[arg(long, value_delimiter = ',', default_value = "0,0,0,0")]
        prices: Vec<u128>,
        /// `deposit` (names are held by a refundable deposit) or `fee` (names are
        /// rented for a term and fees go to the treasury).
        #[arg(long, default_value = "deposit", value_parser = ["deposit", "fee"])]
        mode: String,
        /// Deposits in base units for a normal name and a three-character name,
        /// separated by a comma (deposit mode).
        #[arg(long, value_delimiter = ',', default_value = "0,0")]
        deposits: Vec<u128>,
        /// Starting day-0 falling re-release premium for lapsed names (0 disables).
        #[arg(long, default_value_t = 0, value_parser = parse_shield, allow_hyphen_values = true)]
        premium_start: u128,
        /// The tied `lez_nft` v3 program ID (permanently bound on initial configure).
        #[arg(long, value_parser = parse_account)]
        nft_program: Option<AccountId>,
        /// Sign with this account instead of the settings' admin.
        #[arg(long, hide = true)]
        signer: Option<AccountId>,
        /// A snapshot of the earlier chain (`names snapshot`): holders may claim the
        /// names in it. Sets the claims root and program; see `claims-root`.
        #[arg(long, conflicts_with_all = ["claims_root", "claims_program"])]
        claims_snapshot: Option<PathBuf>,
        /// The claims list's root, 64 hex characters, instead of `--claims-snapshot`.
        #[arg(long, requires = "claims_program")]
        claims_root: Option<String>,
        /// The registry on the earlier chain the claims list was taken from.
        #[arg(long, requires = "claims_root")]
        claims_program: Option<AccountId>,
        /// Claims are accepted before this time, in milliseconds since the Unix epoch;
        /// until then a claim overrides a registration. Without any `--claims-*`
        /// option the current claim settings stay.
        #[arg(long)]
        claims_until: Option<u64>,
    },
    /// Admin: update one cell of the 3x4 registration/renewal price table.
    SetPrice {
        /// Length tier: `5` (0), `6-7` (1), or `8+` (2).
        #[arg(long, value_parser = v8::parse_price_tier)]
        tier: u8,
        /// Term: `30d`, `1y`, `5y`, or `permanent`.
        #[arg(long, value_parser = parse_term)]
        term: u8,
        /// Price in native token base units (0 is allowed).
        #[arg(value_parser = parse_shield, allow_hyphen_values = true)]
        price: u128,
        #[arg(long, hide = true)]
        signer: Option<AccountId>,
    },
    /// Admin: set the starting 21-day falling re-release premium for lapsed names (0 disables).
    SetPremium {
        /// Starting premium in native token base units.
        #[arg(value_parser = parse_shield, allow_hyphen_values = true)]
        amount: u128,
        #[arg(long, hide = true)]
        signer: Option<AccountId>,
    },
    /// Admin: change the registry's treasury account while keeping all other settings.
    SetTreasury {
        #[arg(value_parser = parse_account)]
        treasury: AccountId,
        #[arg(long, hide = true)]
        signer: Option<AccountId>,
    },
    /// Manage one-level subnames (`label.parent`): create, revoke, configure sales, or buy.
    #[command(subcommand)]
    Subname(v8::SubnameCommand),
    /// List a top-level name for sale (fixed price >= 40; 2.5% treasury fee, 97.5% to seller).
    List {
        #[arg(value_parser = parse_name)]
        name: String,
        /// Fixed sale price in base units (at least 40).
        #[arg(value_parser = tokens::parse_amount, allow_hyphen_values = true)]
        price: u128,
        /// Public account receiving 97.5% of the sale price (required if seller is private).
        #[arg(long, value_parser = parse_account)]
        pay_to: Option<AccountId>,
        /// Optional listing expiry (e.g. `7d`, `24h`, `30m`, or Unix ms timestamp).
        #[arg(long)]
        expires: Option<String>,
        /// Publish the name in plaintext in the public marketplace directory (`MarketBucket`).
        #[arg(long)]
        public_name: bool,
    },
    /// Cancel an active marketplace listing for a name you hold.
    Cancel {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Buy a listed top-level name (pays 97.5% to the seller and 2.5% to the registry treasury).
    Buy {
        #[arg(value_parser = parse_name)]
        name: String,
        /// Account that buys and owns the name; defaults to the setup's private account.
        #[arg(long, value_parser = parse_account)]
        buyer: Option<AccountId>,
    },
    /// Browse names listed publicly in the on-chain marketplace directory.
    Market {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Browse LNS sites listed in the on-chain sites directory (verified locally).
    Sites {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Shield a name's tied NFT deed into a private deed account.
    ShieldDeed {
        #[arg(value_parser = parse_name)]
        name: String,
        #[arg(long, value_parser = parse_account)]
        deed: AccountId,
    },
    /// Unshield a name's tied NFT deed back to the public NFT token record.
    UnshieldDeed {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Refresh a shielded NFT deed's expiry after renewing the name.
    RefreshDeed {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Print the root of the claims list a snapshot of the earlier chain makes, for
    /// `configure`, and how many names it holds.
    ClaimsRoot { snapshot: PathBuf },
    /// Take back, for free, a name this wallet held on the earlier chain, with its
    /// profile and page as they were. Until the claim period ends this overrides a
    /// registration of the name.
    Claim {
        #[arg(value_parser = parse_name)]
        name: String,
        /// The snapshot file the registry's claims list was made from.
        #[arg(long, env = "LOGOS_NAMES_SNAPSHOT")]
        snapshot: PathBuf,
    },
    /// Print the registry's admin, mode, deposits, treasury and prices, as JSON.
    Settings,
    /// Publish a public account on the name, so it can also be paid openly (a shop,
    /// donations). Anyone who resolves the name then sees that account, and so its
    /// balance and history. Private payments keep working.
    SetAccount {
        #[arg(value_parser = parse_name)]
        name: String,
        #[arg(value_parser = parse_account)]
        account: AccountId,
    },
    /// Remove another public account set on the name (`set-account`); a name held by a
    /// public account goes back to pointing at it.
    ClearAccount {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Give the name fresh private receiving keys, from a new private account in this
    /// wallet. Registering does this already, and so does any change to a privately held
    /// name that has none; use it to rotate, or to add them to a publicly held name.
    ReceivePrivately {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Make sure a name you hold points at you: its account when a public account holds it,
    /// its receiving keys when a private one does. Sends one change only when something is
    /// missing, as after a
    /// transfer to you. Names and every other change to the name do this by themselves.
    Repair {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Link the name to a Logos account (an AccountLog address: the account's Ed25519
    /// public key, 64 lowercase hex characters). Anyone who resolves the name sees it.
    /// The link is confirmed only when the account's log endorses the name too: see
    /// `account-log-entry` and `verify-account`. An empty address removes it.
    SetLogosAccount {
        #[arg(value_parser = parse_name)]
        name: String,
        address: String,
    },
    /// Print the AccountLog entry (hex) by which a Logos account endorses this name, for
    /// the account's owner to append to their log and sign.
    AccountLogEntry {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Check that the name and a Logos account point at each other: the name's
    /// `logos.account` is the address the signed log verifies under, and the log's live
    /// entries endorse the name. Prints the account's live keys and records as JSON.
    VerifyAccount {
        #[arg(value_parser = parse_name)]
        name: String,
        /// The account's signed log (signature, then payload), as raw bytes or hex.
        #[arg(long)]
        log: PathBuf,
    },
    /// Set the name's profile in one transaction: any of the card entries, plus
    /// other entries with `--set key=value`, and `--clear key` to remove one.
    /// Everything not mentioned stays as it is, unless `--replace` makes this push
    /// the whole profile.
    Profile {
        #[arg(value_parser = parse_name)]
        name: String,
        /// Display name.
        #[arg(long)]
        display: Option<String>,
        /// A short text about you.
        #[arg(long)]
        bio: Option<String>,
        /// An image file (PNG, JPEG, GIF or WebP), stored in the record itself:
        /// keep it small (the whole record is at most 12 KiB).
        #[arg(long)]
        avatar: Option<PathBuf>,
        /// A wide image file shown across the top of the profile, stored like the avatar
        /// (the Names app shrinks one to fit).
        #[arg(long)]
        banner: Option<PathBuf>,
        /// Card theme: light, dark or auto.
        #[arg(long, value_parser = ["light", "dark", "auto"])]
        theme: Option<String>,
        /// Card accent colour, #rrggbb.
        #[arg(long, value_parser = parse_color)]
        color: Option<String>,
        /// Card font: sans, serif, mono or rounded.
        #[arg(long, value_parser = ["sans", "serif", "mono", "rounded"])]
        font: Option<String>,
        /// A Logos Storage content ID.
        #[arg(long)]
        cid: Option<String>,
        /// Any other entry, as key=value. Repeatable.
        #[arg(long = "set", value_parser = parse_key_value)]
        set: Vec<(String, String)>,
        /// Remove an entry. Repeatable.
        #[arg(long)]
        clear: Vec<String>,
        /// Make this the whole profile: entries not given here are dropped. The
        /// name's payment keys and public account stay.
        #[arg(long)]
        replace: bool,
        /// Opt out of the public LNS sites directory (`discover=off`).
        #[arg(long, conflicts_with = "discover")]
        no_discover: bool,
        /// Opt back into the public LNS sites directory (clears `discover=off`).
        #[arg(long, conflicts_with = "no_discover")]
        discover: bool,
    },
    /// Point NAME to another name (SPEC.md §7, Forwarding): paying, messaging or viewing NAME
    /// then uses TO, one hop. `--clear` removes the forward.
    Forward {
        #[arg(value_parser = parse_name)]
        name: String,
        #[arg(value_parser = parse_name, required_unless_present = "clear")]
        to: Option<String>,
        #[arg(long, conflicts_with = "to")]
        clear: bool,
    },
    /// Set a text entry such as `chat`, `inbox` or `agent`; an empty value removes it.
    SetText {
        #[arg(value_parser = parse_name)]
        name: String,
        key: String,
        value: String,
    },
    /// Give a name up: its record and page are cleared and anyone may register it again.
    Release {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Hand the name to another account. Its receiving keys, text entries and page are cleared
    /// (the registry empties them); the new holder's first change to it, or `names repair`,
    /// writes its address back: its account, or receiving keys when it holds it privately.
    Transfer {
        #[arg(value_parser = parse_name)]
        name: String,
        /// The new holder, public or private. Only a tag of it reaches the chain.
        #[arg(value_parser = parse_new_owner)]
        new_owner: AccountId,
        /// Transfer via the linked NFT program instead of the registry directly.
        #[arg(long)]
        via_nft: bool,
    },
    /// Show a name in your browser: a profile card made from its entries, linking to
    /// its page (served at `/page`) when it has one. It is read from the chain
    /// on this machine and served only to this machine (127.0.0.1); no server sees
    /// which name you opened, and nothing shown can load anything from the internet.
    Open {
        #[arg(value_parser = parse_name)]
        name: String,
        /// Port on 127.0.0.1 to serve it from (0: any free port).
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Print the address instead of opening the browser.
        #[arg(long)]
        no_browser: bool,
        /// Your own Logos Storage node, which the card links a `cid` entry to.
        #[arg(long, env = "LOGOS_STORAGE_API", default_value = "http://127.0.0.1:8080")]
        storage: String,
    },
    /// Publish a file as the name's page.
    SetPage {
        #[arg(value_parser = parse_name)]
        name: String,
        file: PathBuf,
        #[arg(long, default_value = "text/html; charset=utf-8")]
        content_type: String,
        /// Do not list this site in the public LNS sites directory (`discover=off`).
        #[arg(long, conflicts_with = "discover")]
        no_discover: bool,
        /// List this site in the public LNS sites directory even if `discover=off` was set.
        #[arg(long, conflicts_with = "no_discover")]
        discover: bool,
        /// Optional short title shown in the LNS sites directory (up to 64 bytes).
        #[arg(long)]
        title: Option<String>,
    },
    /// Remove the name's page.
    ClearPage {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Pay a name. By default the payment goes to the name's private receiving keys:
    /// paid from a private account (the default), the chain shows neither payer, recipient
    /// nor amount; proving it takes a few minutes. Paid from a public account, it shows the
    /// payer, the amount and the account paid, which anyone who resolves the name can tie to it.
    /// The keys are fixed per name: anyone who resolves it can tell which names share
    /// them and compute the wallet account they come from. On LEZ 0.4 every payment to
    /// Pay an initial key (66 hex characters starting `00`), a `Public/<id>`, a legacy
    /// `lezpay:<id>+<key>` address, or an LNS name.
    /// For a name with private keys it pays privately; with `--public` (or when a name has
    /// only a public account) it pays publicly, using the name's `pay` text if unseen.
    Pay {
        #[arg(value_parser = pay_address::parse_recipient)]
        name: pay_address::Recipient,
        /// Amount in base units, above zero; `1,000` may group it.
        #[arg(value_parser = tokens::parse_amount, allow_hyphen_values = true)]
        amount: u128,
        /// Account to pay from; the wallet must hold its key. Defaults to the private
        /// account from `names setup`, which hides the payer, the recipient and the amount;
        /// from a public one the chain shows the payer, the amount and the account paid.
        #[arg(long, value_parser = parse_account)]
        from: Option<AccountId>,
        /// Pay the name's public account instead of its private keys.
        #[arg(long, conflicts_with = "private")]
        public: bool,
        /// Pay the name's private keys (the default when it has them).
        #[arg(long)]
        private: bool,
    },
    /// Print everything a name resolves to, as JSON.
    Resolve {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Sign a request for a free RLN messaging pass as the holder of NAME (auth type
    /// lez-lns-holder) and print {"payload_hex","account","slot_id","device"}. Nothing is sent: the
    /// Names module hands the payload to the RLN allocator. The name must be held by a public account.
    RlnAuth {
        #[arg(value_parser = parse_name)]
        name: String,
        /// The allocator's action digest (64 hex), from the request being signed.
        #[arg(long)]
        action: String,
        /// Device slot (one free pass per device slot per name per 90 days).
        #[arg(long, default_value_t = 0)]
        device: u8,
        /// The allocator instance the payload is for ("" unless the allocator sets one).
        #[arg(long, default_value = "")]
        audience: String,
        /// The service's auth domain.
        #[arg(long, default_value = "rln-membership")]
        domain: String,
    },
    /// Print a name's identifier and the accounts that hold its record and page.
    Address {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Whether a transaction you sent is in a block: applied, reverted (its fee was charged)
    /// or not seen yet. A change not seen yet may still land; don't send it again meanwhile.
    Receipt {
        /// The transaction's hash (64 hex characters), as `submitted <hash>` printed it.
        hash: String,
    },
    /// Move tokens from the Logos Blockchain into a LEZ public account, through your
    /// own Logos Blockchain node (Basecamp's, or a headless one). The node spends whole
    /// notes of `--from-key`, so slightly more than `amount` may move. LEZ credits it
    /// once the Logos Blockchain block is final. Without `--yes` it only shows the plan.
    Bridge {
        /// How much to move, in base units, above zero (`1,000` may group it); whole notes
        /// are used, so it may be a little more.
        #[arg(value_parser = tokens::parse_amount, allow_hyphen_values = true)]
        amount: u128,
        /// The LEZ public account to credit: `Public/<id>`, or its public key (66 hex
        /// characters). LEZ 0.4 credits a bridge only to an account named by its key, so for
        /// an account this wallet doesn't hold, give its key (its owner can tell it).
        #[arg(long)]
        to: String,
        /// The Logos Blockchain public key (64 hex characters) whose notes pay, as the
        /// node's wallet lists it.
        #[arg(long)]
        from_key: String,
        /// Your Logos Blockchain node's HTTP API (Basecamp: 127.0.0.1:8080).
        #[arg(long, default_value = "http://127.0.0.1:8080")]
        node: String,
        /// The most the Logos Blockchain transaction may cost in fees.
        #[arg(long, default_value_t = 100_000)]
        max_fee: u64,
        /// Send it. Deposits cannot be undone.
        #[arg(long)]
        yes: bool,
    },
    /// The Logos Blockchain, through your own node: status, balances, sending to a
    /// key or a name, stake and leader rewards. Run `names chain help`.
    #[command(subcommand)]
    Chain(chain::ChainCommand),
    /// LEZ zones: add the zone a sequencer serves, switch between zones, change a zone's
    /// sequencer. Each zone has its own wallet folder; LNS names are kept on home. Run
    /// `names zone help`.
    #[command(subcommand)]
    Zone(zone::ZoneCommand),
    /// Fungible tokens: list what this wallet holds, send to a name or an account,
    /// receive private credits, claim from the faucet. Defaults to the network profile's
    /// official token program (`--token-program` or NAMES_TOKEN_PROGRAM overrides).
    #[command(subcommand)]
    Token(tokens::TokenCommand),
    /// Swap fungible tokens on Logos's AMM (`names swap quote ...` or
    /// `names swap --from <def> --to <def> --amount <base units>`).
    Swap(swap::SwapArgs),
    /// Wrap native LEZ into wLEZ (1:1 in base units).
    Wrap(wrap::WrapArgs),
    /// Unwrap wLEZ back into native LEZ (1:1 in base units).
    Unwrap(wrap::UnwrapArgs),
    /// NFTs of the reference NFT program: list, make an account ready for a collection,
    /// send, burn, print, receive. Needs `--nft-program` (or NAMES_NFT_PROGRAM).
    #[command(subcommand)]
    Nft(nft::NftCommand),
    /// The LEZ wallet's own commands: make accounts, check balances, sync private
    /// accounts and more. Run `names wallet help` for the list.
    #[command(disable_help_flag = true)]
    Wallet {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Write the man pages (`names.1`, `names-register.1`, ...) into a directory.
    #[command(hide = true)]
    Man { dir: PathBuf },
    /// What this build can do here, as JSON: `run` (a public call is tried before it is sent),
    /// `prove` (private changes), `bare` (neither: public registry calls go unchecked, with
    /// their measured limits), `unchecked_gas_limit` (each call's unchecked gas limit), and
    /// `unchecked_max_fee` (the wallet's fee ceiling for each).
    #[command(hide = true)]
    ProverStatus,
    /// Post on the LNS board as one of your names, privately: the chain sees the
    /// name, never the account that holds it. Prints the post as `<name>/<n>`.
    Post {
        /// The name to post as; this wallet must hold it privately.
        #[arg(long = "as", value_parser = parse_name)]
        as_name: String,
        /// What to say (at most 1,024 bytes).
        text: String,
        /// A Logos Storage CID to attach, such as an image; up to four.
        #[arg(long = "cid")]
        cids: Vec<String>,
        /// Reply to this post: its ID, or `<name>/<n>`.
        #[arg(long, value_parser = board::parse_post)]
        reply: Option<board::PostRef>,
    },
    /// Like a post on the board, written `<name>/<n>`, as one of your names.
    Like {
        #[arg(long = "as", value_parser = parse_name)]
        as_name: String,
        #[arg(value_parser = board::parse_post)]
        post: board::PostRef,
        /// Take the like back.
        #[arg(long)]
        undo: bool,
    },
    /// How many names were registered, renewed or given up in recent blocks
    /// (a count only: which names stays hidden).
    Stats {
        /// How many recent blocks to read (a block is about 10 seconds).
        #[arg(long, default_value_t = 20000)]
        blocks: u64,
    },
    /// The board's recent posts, newest first.
    Feed {
        /// Only posts by these names (the Following feed).
        #[arg(long, value_delimiter = ',', value_parser = parse_name)]
        following: Vec<String>,
        /// How many recent blocks to read (a block is about 10 seconds).
        #[arg(long, default_value_t = 20000)]
        blocks: u64,
        /// Print JSON, for apps.
        #[arg(long)]
        json: bool,
    },
    /// A name's posts, newest first, read straight from the board (no block scan).
    PostsOf {
        #[arg(value_parser = parse_name)]
        name: String,
        /// Start below this post number (for the next page); the newest without it.
        #[arg(long)]
        before: Option<u64>,
        #[arg(long, default_value_t = 10)]
        count: u64,
        #[arg(long)]
        json: bool,
    },
    /// A post and its replies, written `<name>/<n>`, oldest first.
    Thread {
        #[arg(value_parser = board::parse_post)]
        post: board::PostRef,
        #[arg(long, default_value_t = 20000)]
        blocks: u64,
        #[arg(long)]
        json: bool,
    },
    /// Your anonymous name: made the first time, as `anon-<word>-<trait>`, and held
    /// by a new private account that a private transfer funds, so nothing on chain
    /// links it to your other names. Prints the name; registering it takes about 20
    /// minutes and runs in the background (`names mine` shows it).
    Anon {
        /// Make it a public anon: registered privately, then moved to a new public
        /// account funded privately, so it posts in one block and nothing links it to you.
        #[arg(long)]
        public: bool,
    },
    /// Move a name you hold privately to a new public account in this wallet, so
    /// its posts take one block (paying a little gas) instead of a 4-minute proof.
    /// Anyone who knows the name can then find that account; it is funded with
    /// 10,000,000 for gas and should hold nothing else. Payments to the name stay
    /// private. Takes about 9 minutes.
    MakePublic {
        #[arg(value_parser = parse_name)]
        name: String,
    },
    /// Take down one of your posts, written `<name>/<n>`. Its text stays in the
    /// chain's history; apps stop showing it.
    Hide {
        #[arg(value_parser = board::parse_post)]
        post: board::PostRef,
    },
    /// Store, retrieve, and verify files on LEZ (`lez-chunk`, `lezchunk:<hex>`).
    #[command(subcommand)]
    Chunk(chunk::ChunkCommand),
    /// What the Basecamp module asks of this wallet: it keeps no keys and has no prover.
    #[command(subcommand, hide = true)]
    Module(module::Request),
}

/// Renders a page for `names` and one for each command, leaving out this one.
fn write_man_pages(dir: &std::path::Path) -> Result<()> {
    let command = <Cli as clap::CommandFactory>::command();
    std::fs::create_dir_all(dir)?;
    clap_mangen::generate_to(command, dir)?;
    for skipped in ["names-man.1", "names-help.1"] {
        let _ = std::fs::remove_file(dir.join(skipped));
    }
    Ok(())
}

mod amounts;
mod board;
mod chunk;
mod claims;
mod chain;
mod chain_fee;
/// The deposit encoding, one file shared with the Basecamp module so both send the same bytes.
#[path = "../../basecamp-module/rust-lib/src/deposit.rs"]
#[allow(dead_code)] // the receipt and op id parts are the module's (the CLI's tests check them)
mod deposit;
/// Payment addresses (`lezpay:<id>+<key>`) and shared recipient parsing, one file shared
/// with the Basecamp module so CLI and module follow the same rules.
#[path = "../../basecamp-module/rust-lib/src/pay_address.rs"]
#[allow(dead_code)]
mod pay_address;
mod rln_auth;
mod fees;
mod plan;
mod module;
mod private_call;
mod network;
// What a run does when the Basecamp module that waits for it is gone.
mod parent;
mod prover;
mod public_call;
/// What a public call does to the network's token program's accounts (Names 0.21).
mod public_effects;
mod rpc;
/// App secrets' derivation, one file shared with the Basecamp module (which checks the asks).
#[path = "../../basecamp-module/rust-lib/src/app_secret.rs"]
mod app_secret;
/// The text checks and the zones' rules, two files shared with the Basecamp module so the
/// CLI's zones and the Names app's follow the same ones.
#[path = "../../basecamp-module/rust-lib/src/text.rs"]
#[allow(dead_code)] // the module's own parts
mod text;
mod swap;
mod wrap;
mod turn;
mod tokens;
mod nft;
/// The NFT program's wire format, one file shared with the Basecamp module (as `deposit.rs` is).
#[path = "../../basecamp-module/rust-lib/src/nft_wire.rs"]
#[allow(dead_code)]
mod nft_wire;
mod v8;
mod zone;
#[path = "../../basecamp-module/rust-lib/src/zones.rs"]
#[allow(dead_code)] // the module's own parts
mod zones;

/// The text entry that points a name to another (SPEC.md §7, Forwarding).
const FORWARD_KEY: &str = "forward";
/// The text entry that names a token definition (SPEC.md §7, Naming a token).
const TOKEN_KEY: &str = "token";

/// A validated `token` text entry (SPEC.md §7): `<definition>` on the network's token program,
/// or `<definition>@<token program>` when the token lives on another program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenEntry {
    pub(crate) definition: AccountId,
    pub(crate) program: Option<AccountId>,
}

fn parse_bare_token_account(part: &str) -> Option<AccountId> {
    if part.is_empty() || part != part.trim() || part.contains('/') || part.contains(char::is_whitespace) {
        return None;
    }
    let id: AccountId = part.parse().ok()?;
    if id == AccountId::new([0; 32]) {
        return None;
    }
    Some(id)
}

/// Parses a `token` text entry value: `<definition>` or `<definition>@<token program>`.
/// Returns `None` if it is not a valid base58 account ID (or pair of IDs).
pub(crate) fn parse_token_entry(value: &str) -> Option<TokenEntry> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.split_once('@') {
        None => Some(TokenEntry { definition: parse_bare_token_account(trimmed)?, program: None }),
        Some((def, prog)) => {
            if prog.contains('@') {
                return None;
            }
            Some(TokenEntry {
                definition: parse_bare_token_account(def)?,
                program: Some(parse_bare_token_account(prog)?),
            })
        }
    }
}

/// The `token` entry of `profile` (SPEC.md §7): validated as an account ID (or `<def>@<prog>`),
/// ignored otherwise. Refuses an ambiguous profile with more than one `token` entry.
pub(crate) fn token_of(name: &str, profile: &Profile) -> Result<Option<TokenEntry>> {
    let mut found = profile.texts.iter().filter(|text| text.key == TOKEN_KEY);
    let Some(first) = found.next() else {
        return Ok(None);
    };
    if found.next().is_some() {
        bail!("{name} has more than one token entry, so its profile is ambiguous");
    }
    Ok(parse_token_entry(&first.value))
}

pub(crate) fn token_entry_json(entry: Option<&TokenEntry>) -> serde_json::Value {
    match entry {
        Some(entry) => serde_json::json!({
            "definition": entry.definition.to_string(),
            "program": entry.program.map(|p| p.to_string()),
        }),
        None => serde_json::Value::Null,
    }
}

/// Where `name`'s profile forwards to: a valid name other than `name`, or `None`.
fn forward_of(name: &str, profile: &Profile) -> Option<String> {
    let value = profile.texts.iter().find(|text| text.key == FORWARD_KEY)?.value.as_str();
    parse_name(value).ok().filter(|target| target != name)
}

/// Accepts a name as people write it (`jef`, `@jef`, `lns:jef` or `jef.lez`, any case) and returns the bare name.
fn parse_name(input: &str) -> Result<String, String> {
    let name = normalize_name(input);
    validate_name(&name).map_err(str::to_owned)?;
    // A name that is also an account ID would be ambiguous in a "send to" field (SPEC 2).
    if name.parse::<AccountId>().is_ok() {
        return Err(format!("{name} is also an account ID, so it can't be a name"));
    }
    Ok(name)
}

/// Accepts an account as the wallet prints it (`Public/<id>`, `Private/<id>`) or bare.
fn parse_account(input: &str) -> Result<AccountId, String> {
    let bare = input
        .strip_prefix("Public/")
        .or_else(|| input.strip_prefix("Private/"))
        .unwrap_or(input);
    bare.parse()
        .map_err(|_| format!("not an account ID: {input}"))
}

/// `names setup --shield`: an amount as every other amount is written (`5,000,000`), or 0
/// (`00` too) to only make the accounts.
fn parse_shield(input: &str) -> Result<u128, String> {
    let typed = input.trim();
    if !typed.is_empty() && typed.bytes().all(|b| b == b'0') {
        return Ok(0);
    }
    tokens::parse_amount(input)
}

/// Resolves the public account (and optional initial key hex from `pay` text) for paying
/// an LNS name publicly. When `seen` is false, requires a valid `pay` text matching
/// `profile.account`; otherwise refuses with [`pay_address::UNSEEN_ACCOUNT_MSG`].
fn pay_name_public_target(name: &str, profile: &Profile, seen: bool) -> Result<(AccountId, Option<String>), String> {
    let account = profile.account.ok_or_else(|| format!("{name} has no public account set"))?;
    let to = AccountId::new(account);
    if seen {
        return Ok((to, None));
    }
    let pay = profile
        .texts
        .iter()
        .find(|t| t.key == pay_address::PAY_TEXT_KEY)
        .and_then(|t| pay_address::pay_address_for_account(&t.value, &account));
    match pay {
        Some(addr) => Ok((to, Some(addr.initial_key_hex()))),
        None => Err(pay_address::UNSEEN_ACCOUNT_MSG.to_owned()),
    }
}

/// Default public account from `names.json`, when `--from` is omitted on direct public sends.
fn default_public_account() -> Result<AccountId> {
    load_defaults()
        .public
        .as_deref()
        .ok_or_else(|| anyhow!("no default public account; pass --from or run `names setup`"))?
        .parse()
        .map_err(|_| anyhow!("saved public account in names.json is invalid"))
}

/// The LEZ account `names bridge` credits: a public one (`Public/<id>` or bare, or its
/// public key as 66 hex, which names the account and is what LEZ 0.4 needs for one this
/// wallet doesn't hold) that someone can use, never the empty account or a program's
/// (`programs`), as the Basecamp module refuses them
/// (cli-bridge-direct-amount-zero-and-private-prefix). With the key when one was given.
fn bridge_destination(to: &str, programs: &[AccountId]) -> Result<(AccountId, Option<[u8; 33]>), String> {
    let to = to.trim();
    if to.starts_with("Private/") {
        return Err("the bridge credits a public account: give --to as Public/<id>".to_owned());
    }
    let key = deposit::public_key_text(to);
    // Checked whatever LEZ the sequencer runs: on 0.3 the deposit names the account the key
    // derives, which nobody could spend from if the key isn't one (cli-bridge-03-skips-curve-check).
    if let Some(key) = key.filter(|key| !deposit::valid_public_key(key)) {
        return Err(deposit::Refusal::NotAKey { key }.words(&|account| AccountId::new(*account).to_string()));
    }
    let id = match key {
        Some(key) => AccountId::new(deposit::key_account(&key)),
        None => parse_account(to)?,
    };
    if id.value().iter().all(|byte| *byte == 0) {
        return Err("that is the empty account (all 1s), which no one holds".to_owned());
    }
    if programs.contains(&id) {
        return Err("that is a program's account, which can't take a bridge".to_owned());
    }
    Ok((id, key))
}

/// Which LEZ the sequencer at `rpc` runs (`deposit::lez_of`), so a deposit carries the
/// metadata it decodes; refused when it can't be told.
fn lez_version(rpc: &str) -> Result<deposit::Lez> {
    let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": deposit::PROBE_METHOD, "params": [deposit::PROBE_ACCOUNT] });
    let reply: serde_json::Value = serde_json::from_str(&rpc::post(rpc, &body)?).unwrap_or_default();
    deposit::lez_of(&reply).ok_or_else(|| anyhow!(deposit::UNKNOWN_LEZ))
}

/// The initial signing key of `account` (`SigningKeyState`, 33 bytes) when this wallet
/// holds it: what LEZ 0.4 needs to credit a bridge to it. Opening the wallet reads its
/// file and signs nothing.
async fn held_public_key(overrides: Option<WalletConfigOverrides>, account: AccountId) -> Option<[u8; 33]> {
    let wallet = open_wallet(overrides, false, false).await.ok()?;
    wallet
        .get_account_initial_key(account)
        .and_then(|key| borsh::to_vec(&key).ok()?.try_into().ok())
}

/// The metadata of a deposit crediting `to` (`deposit::metadata`), for the LEZ at `rpc`:
/// on 0.4 with `key` (given as `--to`) or the wallet's own key for `to`, and refused in
/// plain words, before anything is sent, when neither is there.
async fn bridge_metadata(rpc: &str, overrides: Option<WalletConfigOverrides>, to: AccountId, key: Option<[u8; 33]>) -> Result<Vec<u8>> {
    let lez = lez_version(rpc)?;
    let key = match (lez, key) {
        (deposit::Lez::V04, None) => held_public_key(overrides, to).await,
        (_, key) => key,
    };
    deposit::metadata(lez, to.value(), key.map(deposit::Evidence::Key).as_ref())
        .map_err(|refusal| anyhow!(refusal.words(&|account: &[u8; 32]| AccountId::new(*account).to_string())))
}

/// How `names balance` ends: an error when it could not catch up with the chain or read
/// a public account (`unread` of them), so a script never takes `unknown` (or a 0) for
/// what an account holds.
fn balance_read(synced: bool, unread: usize) -> Result<()> {
    if unread > 0 {
        bail!("the sequencer didn't answer, so {unread} public balance(s) are unknown; try again when it is reachable");
    }
    if !synced {
        bail!("could not catch up with the chain (the sequencer didn't answer); the balances above may be out of date");
    }
    Ok(())
}

/// How `names mine` ends: an error when the sequencer didn't give the record of `unread`
/// names, so a script never takes a name it couldn't read for one gone.
fn mine_read(unread: usize) -> Result<()> {
    if unread > 0 {
        bail!("the sequencer didn't answer, so {unread} name(s) are unknown; try again when it is reachable");
    }
    Ok(())
}

/// Whether `account` is the one a name's record (`owner`, its tag) is held by already.
fn holds_already(id: &NameId, owner: &[u8; 32], account: &AccountId) -> bool {
    owner_tag(id, account) == *owner
}

/// The new holder of a name: an account as `parse_account` reads it, written with its
/// prefix once, and not one that was most likely mangled on the way, since a hand-over
/// can't be undone: the all-zero account, or an ID whose letters are all one case
/// (base58 IDs mix both; a lower-cased one can still decode to 32 bytes).
fn parse_new_owner(input: &str) -> Result<AccountId, String> {
    let bare = input
        .strip_prefix("Public/")
        .or_else(|| input.strip_prefix("Private/"))
        .unwrap_or(input);
    if bare.contains('/') {
        return Err(format!("not an account ID: {input} (write Public/ or Private/ once, then the ID)"));
    }
    let account = parse_account(input)?;
    if account.value().iter().all(|byte| *byte == 0) {
        return Err("that is the empty account (all 1s), which no one holds".to_owned());
    }
    let letters: Vec<char> = bare.chars().filter(char::is_ascii_alphabetic).collect();
    if letters.len() >= 8 && (letters.iter().all(char::is_ascii_lowercase) || letters.iter().all(char::is_ascii_uppercase)) {
        return Err(format!(
            "{input} is all one case, so it was probably changed when it was copied (account IDs mix upper and lower case); paste it exactly as it was given"
        ));
    }
    Ok(account)
}

fn parse_color(input: &str) -> Result<String, String> {
    let ok = input.len() == 7 && input.starts_with('#') && input[1..].chars().all(|c| c.is_ascii_hexdigit());
    if ok { Ok(input.to_ascii_lowercase()) } else { Err("colour must be #rrggbb".to_owned()) }
}

fn parse_key_value(input: &str) -> Result<(String, String), String> {
    let (key, value) = input.split_once('=').ok_or("expected key=value")?;
    validate_text_key(key).map_err(str::to_owned)?;
    Ok((key.to_owned(), value.to_owned()))
}

/// An image file as a data: URL, recognised by its first bytes.
fn image_data_url(path: &std::path::Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let kind = if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        bail!("{} is not a PNG, JPEG, GIF or WebP image", path.display());
    };
    Ok(format!("data:image/{kind};base64,{}", base64_encode(&bytes)))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn parse_term(input: &str) -> Result<u8, String> {
    match input.trim().to_ascii_lowercase().as_str() {
        "30d" => Ok(0),
        "1y" => Ok(1),
        "5y" => Ok(2),
        "permanent" | "perm" => Ok(TERM_PERMANENT),
        _ => Err("term must be 30d, 1y, 5y or permanent".to_owned()),
    }
}

/// This machine's clock, in milliseconds since the Unix epoch.
fn local_now() -> u64 {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(since_epoch.as_millis()).unwrap_or(u64::MAX)
}

/// A time in milliseconds as a UTC date and time, such as `2027-10-06 09:30:00Z`.
/// How long until `time` (milliseconds), from this machine's clock, in words.
fn until(time: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
    match time.saturating_sub(now) / 60_000 {
        0 => "finishing now: the last step takes a few minutes".to_owned(),
        1 => "the last step starts in about a minute".to_owned(),
        minutes => format!("the last step starts in about {minutes} minutes"),
    }
}

fn readable(time: u64) -> String {
    let seconds = time / 1000;
    // Days to a civil date, counting from 0000-03-01 so leap days fall at a year's end.
    let days = seconds / 86_400 + 719_468;
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}Z")
}

struct Client {
    wallet: WalletCore<Rpc>,
    program: AccountId,
    /// How long the last private transaction took to prove and submit, in milliseconds.
    proved_ms: Option<u64>,
    /// `names module send` holds its signer until its change is submitted (`turn::submitting`).
    sending: Option<std::fs::File>,
    /// The wallet's lock, taken before it was opened (`catch_up_turn`), until it is caught up.
    catching_up: Option<std::fs::File>,
}

/// What registering a name costs. `amount` (`base + premium`) leaves the payer, to the
/// name's deposit account in deposit mode, and otherwise to `treasury`.
struct Cost {
    amount: u128,
    base: u128,
    premium: u128,
    deposit: bool,
    treasury: Option<AccountId>,
}

impl Client {
    /// The registry's bytecode, read from the chain itself. A client runs it to try a
    /// transaction before sending it, and a private holder's client inside its proof, so
    /// it needs the exact bytecode the chain has; the result is checked against the
    /// header's image ID, and cached next to the wallet. `LOGOS_NAMES_PROGRAM_ELF`
    /// overrides it with a local file.
    async fn program(&self) -> Result<Program> {
        self.program_at(self.program, "LOGOS_NAMES_PROGRAM_ELF", "logos-names", "the registry").await
    }

    /// The bytecode of the program deployed at `id`, as [`Self::program`] reads the
    /// registry's: `env` names a local file that overrides it, `cache` prefixes the
    /// cached copy next to the wallet, `what` names it in messages.
    async fn program_at(&self, id: AccountId, env: &str, cache: &str, what: &str) -> Result<Program> {
        if let Some(path) = std::env::var_os(env) {
            let bytes = std::fs::read(&path)
                .with_context(|| format!("cannot read {}", PathBuf::from(path).display()))?;
            return Program::new(bytes.into())
                .map_err(|error| anyhow!("{what}'s bytecode does not load: {error}"));
        }
        let header = ProgramHeader::from_loader_actor_state(&self.actor_state_of(id, PROGRAM_LOADER_ACCOUNT_ID).await?)
            .ok_or_else(|| anyhow!("{id} is not a deployed program"))?;
        let cache = fetch_persistent_storage_path()?.with_file_name(format!("{cache}-{id}.bin"));
        if let Ok(bytes) = std::fs::read(&cache) {
            if let Ok(program) = Program::new(bytes.into()) {
                if program.id() == header.image_id {
                    return Ok(program);
                }
            }
        }
        println!("reading {what}'s bytecode from the chain");
        let program = ProgramLoader(&self.wallet)
            .program(id)
            .await
            .context("failed to read the program from the sequencer")?
            .ok_or_else(|| anyhow!("{id} is not a deployed program"))?;
        std::fs::write(&cache, program.elf()).ok();
        Ok(program)
    }

    /// `program`'s state on `account`; empty if it has none. A dropped connection (reset,
    /// refused, timed out) is asked again a few times: one blip during the 5-minute wait
    /// ended a public registration whose commitment was already on chain (chunktest, 2026-12-05).
    async fn actor_state_of(&self, account: AccountId, program: AccountId) -> Result<Vec<u8>> {
        let mut attempt = 0u64;
        loop {
            attempt += 1;
            match self.actor_state_once(account, program).await {
                Err(error) if attempt < READ_TRIES && is_dropped_connection(&error) => {
                    eprintln!("  reading the chain failed ({error:#}); asking again");
                    tokio::time::sleep(std::time::Duration::from_secs(2 * attempt)).await;
                }
                other => return other,
            }
        }
    }

    async fn actor_state_once(&self, account: AccountId, program: AccountId) -> Result<Vec<u8>> {
        match self.wallet.get_account_view(Actor::new(account, program)).await {
            Ok(view) => Ok(view.map_or_else(Vec::new, |found| found.data.actor_state(program).to_vec())),
            // A LEZ 0.3 sequencer (the public testnet until it moves to 0.4) answers the same
            // call in a form the 0.4 wallet can't read: ask again and read that form.
            // A busy RPC is not a 0.3 one: asking again would only wait out the retries twice.
            Err(error) if rpc::is_busy(&error) => Err(error),
            Err(error) => {
                let rpc = self.wallet.config().sequencer.sequencer_addr.to_string();
                let params = serde_json::json!([{ "account_id": account.to_string(), "program_account_id": program.to_string() }]);
                match rpc_call(&rpc, "getAccountView", params).ok().as_ref().and_then(|reply| lez03_actor_state(reply, &program.to_string())) {
                    Some(state) => Ok(state),
                    None => Err(error).context("failed to read the account from the sequencer"),
                }
            }
        }
    }

    /// `names rln-auth`: the lez-lns-holder payload for an RLN membership request (`rln_auth.rs`),
    /// signed with the holder account's current key (LEZ v0.4.1 rotates it every nonce).
    async fn rln_auth(&self, name: &str, action: &str, device: u8, audience: &str, domain: &str) -> Result<()> {
        let action = rln_auth::hex32(action).map_err(|e| anyhow!("--action: {e}"))?;
        let (Derived { id: slot, .. }, record, _) = self.lookup(name).await?;
        if local_now() >= record.expires {
            bail!("{name} has expired, so it gets no free messaging pass; renew it first");
        }
        let holder = self.holder(name, &slot, &record)?;
        if self.is_private(holder) {
            bail!("{name} is held by a private account, which can't sign for a free messaging pass");
        }
        let secret = self
            .wallet
            .storage()
            .key_chain()
            .pub_account_secret(holder)
            .ok_or_else(|| anyhow!("this wallet has no key for Public/{holder}"))?
            .clone();
        let nonce = self.wallet.get_accounts_nonces(&[holder]).await?.first().copied().unwrap_or_default();
        let (sk, pk) = lee::signature::signing_key::<lee::signature::Schnorr>(&secret, nonce);
        let account = *holder.value();
        let digest = rln_auth::digest(domain, &action, audience, &account, &slot, device).map_err(|e| anyhow!(e))?;
        let sig = <lee::signature::Schnorr as lee::signature::SignatureScheme>::sign(&sk, &digest);
        let payload = rln_auth::payload(pk.value(), &sig.value, &account, &slot, device);
        println!(
            "{}",
            serde_json::json!({
                "payload_hex": hex::encode(payload),
                "account": holder.to_string(),
                "slot_id": hex::encode(slot),
                "device": device,
            })
        );
        Ok(())
    }

    /// The wallet's account that holds `record` as the name `id`, public or private.
    /// The chain stores only the holder's tag, so it is found by trying each one.
    fn holder(&self, name: &str, id: &NameId, record: &NameRecord) -> Result<AccountId> {
        let key_chain = self.wallet.storage().key_chain();
        key_chain
            .public_account_ids()
            .map(|(account, _)| account)
            .chain(key_chain.private_account_ids().map(|(account, _)| account))
            .find(|account| owner_tag(id, account) == record.owner)
            .ok_or_else(|| anyhow!("this wallet does not hold {name}{NAME_SUFFIX}"))
    }

    /// Catches the wallet up with the chain for a read. That saves the whole storage after every
    /// block: under the wallet's lock, with what other processes saved since this one loaded taken
    /// in first, so a read never writes back a copy older than an import (imported keys can't be
    /// made again). The lock is given back once the wallet is caught up.
    async fn catch_up(&mut self) -> Result<u64> {
        let _lock = match self.catching_up.take() {
            Some(lock) => lock,
            None => wallet_lock(self.wallet.storage_path())?,
        };
        take_in_saved_accounts(&mut self.wallet)?;
        let from = self.wallet.storage().last_synced_block();
        let to = wallet::WalletSequencerClient::get_last_block_id(self.wallet.client()).await?;
        if to.saturating_sub(from) > CATCH_UP_SHOWN {
            let shown = CatchUp { file: self.wallet.storage_path().with_file_name("names-catchup.json"), from, to };
            let piece = self.wallet.config().seq_block_poll_max_amount.clamp(1, CATCH_UP_PIECE);
            let mut at = from;
            while at < to {
                shown.say(at);
                let next = to.min(at.saturating_add(piece));
                // These blocks and the next three pieces, side by side.
                self.wallet.client().read_ahead(at + 1, to.min(next.saturating_add(3 * piece)), piece);
                self.wallet.sync_to_block(next).await?;
                at = next;
            }
        }
        self.wallet.sync_to_latest_block().await
    }

    /// What `account` can spend: a private account's balance as this wallet
    /// knows it after catching up with the chain, or a public one's on chain. A read that
    /// fails says so, never 0 (setup-unreachable-says-holds-0).
    async fn spendable(&mut self, account: AccountId) -> Result<u128> {
        if self.is_private(account) {
            self.wallet
                .sync_to_latest_block()
                .await
                .context("could not catch the wallet up with the chain to read its private accounts")?;
            Ok(self
                .wallet
                .get_account_private(account)
                .and_then(|found| found.data.native_balance().ok())
                .unwrap_or(0))
        } else {
            self.wallet.get_account_balance(account).await.with_context(|| format!("could not read what Public/{account} holds"))
        }
    }

    fn is_private(&self, account: AccountId) -> bool {
        self.wallet.resolve_private_account(account).is_some()
    }

    /// The wallet's regular private accounts as a job starts, in the order the wallet picks a
    /// fee payer from them: each one's note and the credits waiting for it (`plan`).
    async fn private_holdings(&mut self) -> Result<Vec<plan::Holding<AccountId>>> {
        // Read, or the plan says why it couldn't: never a plan made from no credits.
        self.wallet
            .sync_to_latest_block()
            .await
            .context("could not catch the wallet up with the chain to read its private accounts")?;
        let pending = self.wallet.owned_pending_messages().await.context("could not read the payments waiting for this wallet")?;
        Ok(self
            .wallet
            .storage()
            .key_chain()
            .private_accounts()
            .filter(|found| *found.kind == PrivateAccountKind::Regular)
            .map(|found| {
                let id = AccountId::from((&found.key_chain.nullifier_public_key, &found.key_chain.viewing_public_key));
                plan::Holding {
                    id,
                    note: found.account.data.native_balance().unwrap_or(0),
                    credits: credits_to(&pending, id).into_iter().map(|(_, value)| value).collect(),
                }
            })
            .collect())
    }

    /// What one private change whose public part runs `cycles` cycles costs at the chain's fees
    /// now (0 for a native transfer).
    async fn private_fee(&self, cycles: u64) -> Result<fees::Estimate> {
        let quote = self.wallet.client().get_fee_state().await?;
        Ok(fees::private_running(&quote, self.wallet.config().fee_headroom_blocks, cycles))
    }

    /// Checks that the private changes of `job` can all be paid for, as the wallet will pay
    /// them, before the first is proven (`plan`); refuses in words when they can't. A job of
    /// several steps says what it takes in all.
    async fn plan_private(&mut self, job: &str, steps: &[plan::Step<AccountId>]) -> Result<plan::Costed<AccountId>> {
        prover::to_prove()?;
        let holdings = self.private_holdings().await?;
        let costed = match plan::check(&holdings, steps) {
            Ok(costed) => costed,
            Err(short) => bail!(plan::refusal(job, &holdings, steps, &short, |id| format!("Private/{id}"))),
        };
        if steps.len() > 1 {
            // Not a `fee:` line: each step prints its own, and the module adds those up.
            println!(
                "plan: {job} takes {} private steps, paid inside their proofs from {}: fees about {}, at most {} in all{}",
                steps.len(),
                costed.payers.iter().map(|id| format!("Private/{id}")).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(" and "),
                costed.about,
                costed.at_most,
                if costed.moved > 0 { format!(", besides the {} they move", costed.moved) } else { String::new() }
            );
        }
        Ok(costed)
    }

    /// What this wallet's private accounts hold together, the credits waiting for them included.
    /// Measured before and after a private change, the difference is its fee, whichever account
    /// the wallet had pay it and whatever refund it sent back (`private_fee_paid`).
    async fn private_wealth(&mut self) -> Option<Wealth> {
        self.wallet.sync_to_latest_block().await.ok()?;
        let pending = self.wallet.owned_pending_messages().await.ok()?;
        let key_chain = self.wallet.storage().key_chain();
        let notes: u128 = key_chain
            .private_account_ids()
            .map(|(id, _)| self.wallet.get_account_private(id).and_then(|account| account.data.native_balance().ok()).unwrap_or(0))
            .sum();
        Some(Wealth {
            total: notes.saturating_add(pending.iter().filter_map(wallet::PendingMessage::native_credit).sum()),
            others: pending.iter().filter(|message| !is_fee_refund(message)).map(|message| u64::from(message.position)).collect(),
        })
    }

    /// The registry's state on `account`.
    async fn actor_state(&self, account: AccountId) -> Result<Vec<u8>> {
        self.actor_state_of(account, self.program).await
    }

    /// How `account` takes part in a transaction: as a private account of this
    /// wallet, or as a public one that signs.
    fn signer(&self, account: AccountId) -> AccountIdentity {
        self.wallet.resolve_private_account(account).unwrap_or(AccountIdentity::Public(account))
    }

    /// `account`'s own actor of the registry, which a transaction sends to.
    fn own_actor(&self, account: AccountId) -> AccountMention {
        self.signer(account).select_program_actor_state(self.program)
    }

    /// The registry account behind `seed`, as the actor of the registry on it. The
    /// seed is what lets a transaction create it.
    fn registry_actor(&self, seed: PdaSeed) -> AccountMention {
        AccountIdentity::PublicPda { program: self.program, seed }.select_program_actor_state(self.program)
    }

    /// The native balance of the registry account behind `seed`.
    fn registry_balance(&self, seed: PdaSeed) -> AccountMention {
        AccountIdentity::PublicPda { program: self.program, seed }.balance()
    }

    /// The signer's actor, then the name's record and page.
    fn on_record_and_page(&self, id: &NameId, signer: AccountId) -> Vec<AccountMention> {
        let [record, page, _] = name_seeds(id);
        vec![self.own_actor(signer), self.registry_actor(record), self.registry_actor(page)]
    }

    async fn record(&self, id: &NameId) -> Result<Option<NameRecord>> {
        let bytes = self.actor_state(record_address(&self.program, id)).await?;
        if bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            borsh::from_slice(&lez03_record(bytes)).context("the record does not hold a name record")?,
        ))
    }

    async fn settings(&self) -> Result<Option<Settings>> {
        let bytes = self.actor_state(settings_address(&self.program)).await?;
        if bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            borsh::from_slice(&lez03_settings(bytes)).context("the settings account does not hold settings")?,
        ))
    }
    /// The chain's time in milliseconds, from the clock program's account; fails closed
    /// when the clock cannot be read or decoded, so public `CommitPublic`/`Register` calls
    /// never fall back to a local-clock guess inside their 1-minute validity window.
    async fn chain_now(&self) -> Result<u64> {
        let state = self
            .actor_state_of(CLOCK_PROGRAM_ACCOUNT_ID, clock_account_id())
            .await
            .context("could not read the chain's clock")?;
        if state.is_empty() {
            bail!("the chain's clock account is empty");
        }
        let data = borsh::from_slice::<ClockAccountData>(&state)
            .context("the chain's clock account did not decode")?;
        Ok(data.timestamp)
    }

    /// The chain's time in milliseconds, from the clock program's account. If that
    /// cannot be read, this machine's clock set back a minute, so that it is not ahead
    /// of the next block.
    async fn now(&self) -> u64 {
        self.chain_now()
            .await
            .unwrap_or_else(|_| local_now().saturating_sub(60_000))
    }

    /// What `payer` owes for `price_tier` and `term`, and the treasury it goes to when there
    /// is a fee. The treasury itself pays nothing.
    async fn price(&self, price_tier: u8, payer: AccountId, term: u8) -> Result<(u128, Option<AccountId>)> {
        Ok(match self.settings().await? {
            Some(settings) if settings.mode == MODE_FEE && settings.treasury != payer => {
                let fee = settings.prices[usize::from(price_tier)][usize::from(term)];
                (fee, (fee != 0).then_some(settings.treasury))
            }
            _ => (0, None),
        })
    }

    /// What registering a name of shortlist `tier` and length `price_tier` costs `payer`,
    /// including any 21-day falling re-release premium when overwriting a lapsed `existing` record.
    async fn registration_cost(
        &self,
        tier: u8,
        price_tier: u8,
        payer: AccountId,
        term: u8,
        existing: Option<&NameRecord>,
        now: u64,
    ) -> Result<Cost> {
        match self.settings().await? {
            Some(settings) if settings.mode == MODE_DEPOSIT => {
                // The admin places names without a deposit.
                let amount = if payer == settings.admin { 0 } else { settings.deposits[usize::from(tier == TIER_THREE)] };
                Ok(Cost { amount, base: amount, premium: 0, deposit: true, treasury: None })
            }
            settings => {
                let (base, mut treasury) = self.price(price_tier, payer, term).await?;
                let (premium, _) = if settings.as_ref().is_some_and(|s| s.treasury == payer) {
                    (0, None)
                } else {
                    v8::lapsed_premium(settings.as_ref(), existing, now)
                };
                let amount = base.saturating_add(premium);
                if amount > 0 && treasury.is_none() {
                    treasury = settings.as_ref().map(|s| s.treasury);
                }
                Ok(Cost { amount, base, premium, deposit: false, treasury })
            }
        }
    }

    /// The balance actors a registration of `id` or a renewal touches: the payer's,
    /// and that of the account paid, which must be declared for it to be credited in
    /// the same transaction.
    fn paying(&self, id: &NameId, payer: AccountId, cost: &Cost) -> Vec<AccountMention> {
        if cost.amount == 0 {
            return Vec::new();
        }
        let paid = match cost.treasury {
            Some(treasury) => AccountIdentity::PublicNoSign(treasury).balance(),
            None => self.registry_balance(name_seeds(id)[2]),
        };
        vec![self.signer(payer).balance(), paid]
    }

    /// The name to use for `name` (SPEC.md §7, Forwarding): the name its `forward` entry
    /// names, one hop, or `name` itself. Says so on standard error when it forwards, since
    /// a payer must see where a payment goes.
    async fn following(&self, name: &str) -> Result<String> {
        let (_, _, profile) = self.lookup(name).await?;
        let Some(target) = forward_of(name, &profile) else {
            return Ok(name.to_owned());
        };
        self.lookup(&target)
            .await
            .map_err(|_| anyhow!("{name} points to {target}, which isn't registered"))?;
        eprintln!("{name} → {target} (it forwards there)");
        Ok(target)
    }

    /// The record of `name` and its opened profile, for reading: a name past its
    /// grace period is not registered.
    async fn lookup(&self, name: &str) -> Result<(Derived, NameRecord, Profile)> {
        let found = self.lookup_held(name).await?;
        if local_now() >= found.1.expires.saturating_add(GRACE_MS) {
            bail!("{name} is not registered");
        }
        Ok(found)
    }
    /// The record of `name` and its opened profile, whether or not the name has
    /// lapsed: its holder may still change it. A record whose sealed bytes are empty
    /// or do not open as this name's has nothing set: a blank profile.
    ///
    /// Note: in v8, `Derived.id` returned here is the top-level name's `slot_id`
    /// (`tiered_id(base_id, price_tier_for_len(name.len()))`).
    async fn lookup_held(&self, name: &str) -> Result<(Derived, NameRecord, Profile)> {
        let derived = derive(name);
        let slot = v8::slot_id(name, &derived.id);
        let record = self
            .record(&slot)
            .await?
            .ok_or_else(|| anyhow!("{name} is not registered"))?;
        let profile = open_profile(&derived.key, &record.sealed, name).unwrap_or_else(|| Profile {
            name: name.to_owned(),
            ..Profile::default()
        });
        Ok((Derived { id: slot, key: derived.key }, record, profile))
    }

    /// A new private account in the wallet, and the keys a payer needs to pay it
    /// privately: its nullifier and viewing public keys.
    fn new_receiving_keys(&mut self) -> Result<(AccountId, [u8; 32], Vec<u8>)> {
        if !fetch_persistent_storage_path()?.exists() {
            bail!("there is no wallet yet; make one with `names wallet account new public`");
        }
        let account = new_account_saved(&mut self.wallet, true)?;
        let keys = &self
            .wallet
            .storage()
            .key_chain()
            .private_account(account)
            .context("the new private account is missing from the wallet")?
            .key_chain;
        let (npk, vpk) = (keys.nullifier_public_key.0, keys.viewing_public_key.to_bytes().to_vec());
        Ok((account, npk, vpk))
    }

    /// Registers `name` with a first profile that holds the name and its receiving keys.
    /// Registers `name`: commit, wait, reveal. Without `wait` it returns `false` once
    /// the commitment is made, leaving the rest to a background `names register`.
    /// `public` asks for the name to be made public once registered: it belongs to this
    /// registration only, never queued for a later one (then-public-survives-refused-register).
    /// It is queued (`then_public`) with the commitment, never before it, and a resumed
    /// commitment keeps what it asked (`queue_public`); the caller reads the queue once this
    /// returns `true` to know whether the name is to be made public.
    #[allow(clippy::too_many_arguments)]
    async fn register(
        &mut self,
        name: &str,
        owner: AccountId,
        term: u8,
        now: Option<u64>,
        finish: Finish,
        public: bool,
        rpc: Option<&str>,
    ) -> Result<bool> {
        let wait = finish == Finish::Wait;
        if split_subname(name).is_some() {
            bail!("{name} is a subname; use `names subname create {name}` or `names subname buy {name}`");
        }
        let Derived { id: base_id, key } = derive(name);
        let price_tier = price_tier_for_len(name.len());
        let slot = tiered_id(&base_id, price_tier);
        // Check first, so a taken name isn't given a receiving account it won't use.
        // The program refuses it anyway; this only makes the refusal come sooner.
        let existing = self.record(&slot).await?;
        if let Some(held) = &existing {
            if held.owner == owner_tag(&slot, &owner) && load_defaults().pending.contains_key(name) {
                // An earlier reveal landed after `register` stopped waiting for it.
                let mut defaults = load_defaults();
                defaults.pending.remove(name);
                save_defaults(&defaults)?;
                println!("{name}{NAME_SUFFIX} is registered");
                return Ok(true);
            }
            if local_now() < held.expires.saturating_add(GRACE_MS) {
                bail!("{name}{NAME_SUFFIX} is already registered");
            }
        }
        let (length, tier) = length_proof(&base_id)?;
        if tier == TIER_LOCKED {
            let admin = self.settings().await?.map(|settings| settings.admin);
            if admin != Some(owner) {
                bail!(
                    "{name}{NAME_SUFFIX} is locked (one to four characters, or on the reserved list): only the registry's admin registers it, then transfers it to whoever it is for"
                );
            }
        }
        let settings = self.settings().await?;
        let quote_now = now.unwrap_or(self.now().await);
        let cost = self
            .registration_cost(tier, price_tier, owner, term, existing.as_ref(), quote_now)
            .await?;
        let (fee, deposit) = (cost.amount, cost.deposit);
        if let Some(settings) = &settings {
            if settings.claims_root != [0; 32] && quote_now < settings.claims_until {
                println!(
                    "warning: names from the earlier chain can still be claimed, until {}. If {name}{NAME_SUFFIX} was held there, its holder's claim replaces this registration, and the deposit stays in the name's account for them",
                    readable(settings.claims_until)
                );
            }
        }
        if deposit && fee > 0 {
            println!(
                "{name}{NAME_SUFFIX} takes a deposit of {fee}, held for as long as you keep the name and refunded when you release it"
            );
            println!("(the deposit stops name squatting: holding many names ties up many deposits; nobody keeps it)");
        } else if !deposit {
            println!(
                "{name}{NAME_SUFFIX} ({}, {}): price {} (base {}{})",
                v8::tier_label(price_tier),
                v8::term_label(term),
                fee,
                cost.base,
                if cost.premium > 0 {
                    format!(" + re-release premium {}", cost.premium)
                } else {
                    String::new()
                }
            );
        }
        let holder = owner_tag(&slot, &owner);

        // Step 1: commit. The commitment hides the identifier, so watching
        // pending transactions doesn't let anyone claim the name first.
        let is_public_owner = !self.is_private(owner);
        let mut defaults = load_defaults();
        let resumed = defaults
            .pending
            .get(name)
            .filter(|p| p.owner == owner.to_string() && local_now() < p.made.saturating_add(MAX_COMMIT_AGE_MS))
            .and_then(|p| Some((parse_hex32(&p.secret)?, p.made, p.public)));
        if resumed.is_none() {
            if self.is_private(owner) {
                let steps = self.registration_steps(name, owner, fee, deposit, public).await?;
                let job = if public { format!("registering {name}{NAME_SUFFIX} and making it public") } else { format!("registering {name}{NAME_SUFFIX}") };
                self.plan_private(&job, &steps).await?;
            } else {
                // A public registration pays two fees besides the deposit: the commit's now and
                // the reveal's 15 minutes on, whose reserve the sequencer holds while it runs. All
                // are checked before the commit, so a short account sends nothing and waits for
                // nothing (register-commits-without-enough-to-finish, 24 Nov: a commit went out,
                // and after the wait its reveal was refused for 1,232,322 more).
                let have = self.spendable(owner).await?;
                let need = registration_need(&self.wallet.client().get_fee_state().await?, fee, prover::can_run());
                if have < need {
                    let more = need - have;
                    bail!(
                        "Not enough to register {name}{NAME_SUFFIX}: it needs about {need} ({fee} deposit or fee, plus the two steps' network fees) and {owner} holds {have}. Add about {more} first; nothing was sent"
                    );
                }
            }
        }
        let (secret, made, commit_public) = match resumed {
            Some(found) => {
                println!("resuming the commitment to {name}{NAME_SUFFIX} made earlier");
                if let Some(pending) = defaults.pending.get_mut(name) {
                    pending.failed = None;
                }
                queue_public(&mut defaults.then_public, name, public, false);
                save_defaults(&defaults)?;
                found
            }
            None => {
                let mut secret = [0u8; 32];
                getrandom::fill(&mut secret).map_err(|e| anyhow!("no randomness: {e}"))?;
                let promised = commitment(&slot, &holder, &secret);
                println!("step 1 of 2: committing to {name}{NAME_SUFFIX}");
                if is_public_owner {
                    // Warm the cached registry bytecode before reading the chain clock so
                    // fetching it never consumes the 1-minute CommitPublic validity window.
                    let _ = self.program().await?;
                }
                // The account's turn (0.21.16) before the time is claimed: waiting for it after
                // would eat the commit's one-minute window. Let go once the commit has landed.
                let turn = if is_public_owner { Some(turn::take_now(&owner.to_string())?) } else { None };
                let mut attempt = 0;
                let made = loop {
                    attempt += 1;
                    let made = self.claim_time(owner).await?;
                    let instruction = if is_public_owner {
                        Instruction::CommitPublic { commitment: promised, now: made }
                    } else {
                        Instruction::Commit { commitment: promised, now: made }
                    };
                    let sent = self
                        .send(
                            vec![self.own_actor(owner), self.registry_actor(commitment_seed(&promised))],
                            &instruction,
                            0,
                        )
                        .await;
                    let Err(error) = sent else {
                        self.note_proof();
                        break made;
                    };
                    if is_public_owner {
                        // Reverted on chain (it raced another change in that block) or lost on
                        // the way: one more commitment with a fresh time. Its fee is small.
                        let text = format!("{error:#}");
                        if attempt < COMMIT_ATTEMPTS && (text.contains("reverted") || is_dropped_connection(&error)) {
                            println!("the commitment did not land ({error:#}); trying again (attempt {} of {COMMIT_ATTEMPTS})", attempt + 1);
                            continue;
                        }
                        return Err(error);
                    }
                    let (error, missed) = self.past_window(error, made).await;
                    if !missed {
                        return Err(error);
                    }
                    self.note_proof();
                    if attempt >= COMMIT_ATTEMPTS {
                        return Err(error);
                    }
                    println!("the commitment did not land ({error:#}); trying again (attempt {} of {COMMIT_ATTEMPTS})", attempt + 1);
                };
                drop(turn);
                // Read again now: `defaults` was read before the commit, which can take minutes
                // (a fresh block, then its landing), and saving that copy would undo what another
                // names run saved meanwhile (a Make main, another registration's commitment).
                // Under the wallet's lock, as every other read-modify-write of names.json here.
                let _lock = defaults_lock()?;
                defaults = load_defaults();
                defaults.pending.insert(
                    name.to_owned(),
                    Pending { owner: owner.to_string(), secret: hex::encode(secret), made, public: is_public_owner, failed: None },
                );
                queue_public(&mut defaults.then_public, name, public, true);
                save_defaults(&defaults)?;
                (secret, made, is_public_owner)
            }
        };
        let public = defaults.then_public.iter().any(|queued| queued == name);

        // Step 2: reveal, once the commitment is old enough.
        let wait_ms = commit_wait_ms(commit_public);
        let ready = made.saturating_add(wait_ms);
        if finish == Finish::CommitOnly {
            println!("{name}{NAME_SUFFIX} is committed; register it again with --wait from {} to reveal it", readable(ready));
            println!("reveal-ready-at {ready}");
            return Ok(false);
        }
        if !wait {
            let log = self.finish_in_background(name, owner, term, public, rpc)?;
            if commit_public {
                println!(
                    "{name}{NAME_SUFFIX} is committed; it finishes by itself in about {} minutes, from {}",
                    wait_ms / 60_000,
                    readable(ready)
                );
                println!(
                    "  it waits until the commitment is {} minutes old, so nobody who saw it can take the name first;",
                    wait_ms / 60_000
                );
                println!("  keep this computer on and awake until then");
            } else {
                println!(
                    "{name}{NAME_SUFFIX} is committed; it finishes by itself in about {} minutes, from {}",
                    wait_ms / 60_000 + 5,
                    readable(ready)
                );
                println!(
                    "  it waits until the commitment is {} minutes old, so nobody who saw it can take the name first,",
                    wait_ms / 60_000
                );
                println!("  then proves the last step on this computer ({}); keep this computer on and awake", proving_words());
            }
            println!("check with `names mine`; the log is {}", log.display());
            return Ok(false);
        }
        loop {
            let chain_now = if commit_public { self.chain_now().await? } else { self.now().await };
            if chain_now >= ready {
                break;
            }
            let wait = (ready - chain_now).div_ceil(1000);
            println!("waiting {wait}s before revealing (the commitment must be {} minutes old)", wait_ms / 60_000);
            tokio::time::sleep(std::time::Duration::from_secs(wait.clamp(5, 30))).await;
        }
        let (receiving, npk, vpk) = self.new_receiving_keys()?;
        let mut profile = Profile {
            name: name.to_owned(),
            npk: Some(npk),
            vpk,
            ..Profile::default()
        };
        // A name is an address from its first block (SPEC.md §5): a public holder's account is
        // in it too, so wallets that pay accounts can pay it. A private holder's never is.
        complete_account(&mut profile, owner, self.is_private(owner));
        let sealed = seal_profile(&key, &profile);
        println!("payments to {name}{NAME_SUFFIX} will arrive privately at Private/{receiving}");
        let promised = commitment(&slot, &holder, &secret);
        if is_public_owner {
            let _ = self.program().await?;
        }
        let window_ms = commit_window_ms(commit_public);
        let expires_at = made.saturating_add(MAX_COMMIT_AGE_MS);
        // The account's turn for the reveal, taken before its time is claimed (0.21.16).
        let turn = if is_public_owner { Some(turn::take_now(&owner.to_string())?) } else { None };
        let mut attempt = 0;
        loop {
            attempt += 1;
            let claimed = match now {
                Some(now) => now,
                None => self.claim_time(owner).await?,
            };
            // Re-read existing record and recompute cost at `claimed` (falling premium decays over time).
            let live_existing = self.record(&slot).await?;
            let reveal_cost = self
                .registration_cost(tier, price_tier, owner, term, live_existing.as_ref(), claimed)
                .await?;
            let reveal_fee = reveal_cost.amount;
            let kind = if reveal_cost.deposit { "a deposit" } else { "a fee" };
            println!(
                "step 2 of 2: registering {name}{NAME_SUFFIX} ({}) at {claimed} for {kind} of {reveal_fee}{}",
                v8::term_label(term),
                if reveal_cost.premium > 0 {
                    format!(" (base {} + premium {})", reveal_cost.base, reveal_cost.premium)
                } else {
                    String::new()
                }
            );
            let mut mentions = self.on_record_and_page(&slot, owner);
            mentions.push(self.registry_actor(settings_seed()));
            mentions.push(self.registry_actor(commitment_seed(&promised)));
            // Declare the new tied NFT token PDA (and old token/market/site cleanup if overwriting a lapsed name).
            let r#gen = v8::register_generation(&slot, &holder, claimed, &secret);
            let new_token = nft_token_id(&slot, &r#gen);
            self.push_nft_mention(&mut mentions, settings.as_ref(), &new_token);
            self.push_nft_config_mention(&mut mentions, settings.as_ref());
            if let Some(prev) = &live_existing {
                if prev.nft_token_id != new_token {
                    self.push_nft_mention(&mut mentions, settings.as_ref(), &prev.nft_token_id);
                }
                self.push_cleanup_mentions(&mut mentions, &slot, prev);
            }
            mentions.extend(self.paying(&slot, owner, &reveal_cost));
            let sent = self
                .send(
                    mentions,
                    &Instruction::Register {
                        id: base_id,
                        sealed: sealed.clone(),
                        term,
                        fee: reveal_fee,
                        treasury: reveal_cost.treasury,
                        now: claimed,
                        secret,
                        deposit: reveal_cost.deposit,
                        length: length.clone(),
                        price_tier,
                    },
                    reveal_fee,
                )
                .await;
            let Err(error) = sent else {
                self.note_proof();
                break;
            };
            match self.record(&slot).await {
                Ok(Some(held)) if held.owner == holder => break,
                Ok(Some(_)) => return Err(self.give_up(name, error.context("someone else holds the name"))),
                _ => {}
            }
            if is_public_owner {
                return Err(self.give_up(name, error));
            }
            let (error, missed) = self.past_window(error, claimed).await;
            if missed {
                self.note_proof();
            }
            if attempt >= REVEAL_ATTEMPTS || self.now().await.saturating_add(window_ms) >= expires_at {
                return Err(self.give_up(name, error));
            }
            println!("the reveal did not land ({error:#}); trying again (attempt {} of {REVEAL_ATTEMPTS})", attempt + 1);
        }
        drop(turn);
        let lock = defaults_lock()?;
        let mut defaults = load_defaults();
        defaults.pending.remove(name);
        save_defaults(&defaults)?;
        drop(lock);
        println!("{name}{NAME_SUFFIX} is registered");
        Ok(true)
    }

    /// The time a commit or registration signed by `owner` claims: the chain's (failing closed
    /// for public owners so a 1-minute window is never built from a local clock guess), and for
    /// a private owner, whose proof is made after the time is claimed, later by `proving_lead`.
    async fn claim_time(&self, owner: AccountId) -> Result<u64> {
        if !self.is_private(owner) {
            // The clock account holds the LAST block's time. The program takes a public call
            // only in a block dated in [claimed, claimed + 1 minute), and the official testnet
            // makes a block every 60 s, so claiming the last block's time puts the next block
            // exactly on the window's open end and every public call reverts. Claim half a
            // window later: the next block (about 60 s after the last) falls inside.
            // A call sent late in the block cycle misses the next block and lands a minute
            // later, outside the window too, so when the last block is already 40 s old wait for
            // the next one (at most 3 minutes) and claim from that (lns-041-v041 793518c).
            let mut last = self.chain_now().await?;
            // A block seen to arrive here is the freshest the chain has: claiming half a window after
            // it is right even if it reached this computer late (testnet blocks often do, by more
            // than LATE_BLOCK_MS, and this computer's clock may differ). Only a chain that makes no
            // new block at all for 15 minutes stops the call (0.19.12: the 3-minute limit and the
            // block-age re-check failed name registrations while the chain was making blocks).
            let mut fresh = local_now().saturating_sub(last) < LATE_BLOCK_MS;
            for _ in 0..180 {
                if fresh {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                let next = self.chain_now().await?;
                if next != last {
                    last = next;
                    fresh = true;
                }
            }
            // No new block for 15 minutes: a call claiming that old time would revert and be charged
            // (0.19.5, money-path review #5).
            if !fresh {
                bail!("the chain made no new block for 15 minutes, so nothing was sent; try again once it is making blocks");
            }
            return Ok(last + PUBLIC_TIME_WINDOW_MS / 2);
        }
        let now = self.now().await;
        let lead = proving_lead(load_defaults().proof_ms);
        if lead > 0 {
            println!(
                "claiming the chain's time plus {} minutes, as proving took about {} minutes here last time",
                lead.div_ceil(60_000),
                (lead + TIME_WINDOW_MS / 2).div_ceil(60_000)
            );
        }
        Ok(now.saturating_add(lead))
    }

    /// Saves how long the last private transaction took to prove, for `claim_time`.
    fn note_proof(&mut self) {
        if let Some(ms) = self.proved_ms.take() {
            let mut defaults = load_defaults();
            defaults.proof_ms = Some(ms);
            let _ = save_defaults(&defaults);
        }
    }

    /// A commit or reveal is taken only in a block dated in `[claimed, claimed +
    /// TIME_WINDOW_MS)`. One that arrived outside it is dropped by the chain ("outside the
    /// validity window"), charged nothing: say that, not that another change took its place,
    /// and whether it missed (true), so the caller saves the proof's time and tries again.
    async fn past_window(&self, error: anyhow::Error, claimed: u64) -> (anyhow::Error, bool) {
        // Only a proof that was made and sent can miss; a call the wallet, the sequencer or the
        // program refused says why, and that is passed on as it is.
        let text = format!("{error:#}");
        let refused = ["refused", "Failed to execute program", "Guest panicked"].iter().any(|said| text.contains(said));
        if self.proved_ms.is_none() || (refused && !text.contains("validity window")) {
            return (error, false);
        }
        let now = self.now().await;
        if now < claimed {
            return (
                anyhow!("the chain dropped it and charged nothing: it arrived before the time it claimed, as its proof was faster than last time"),
                true,
            );
        }
        if now < claimed.saturating_add(TIME_WINDOW_MS) {
            return (error, false);
        }
        (
            anyhow!(
                "the chain dropped it and charged nothing: it arrived more than {} minutes after the time it claimed, as its proof took longer than that",
                TIME_WINDOW_MS / 60_000
            ),
            true,
        )
    }

    /// Records why registering `name` stopped, for `names mine`, and returns the error.
    fn give_up(&self, name: &str, error: anyhow::Error) -> anyhow::Error {
        let mut defaults = load_defaults();
        if let Some(pending) = defaults.pending.get_mut(name) {
            pending.failed = Some(format!("{error:#}"));
            let _ = save_defaults(&defaults);
        }
        let public = if defaults.then_public.iter().any(|queued| queued == name) { " --public" } else { "" };
        error.context(format!("{name}{NAME_SUFFIX} was not registered; `names register {name}{public}` tries again"))
    }

    /// Starts `names register <name> --wait` detached from this terminal, logging to
    /// a file next to the wallet. It resumes the saved commitment, and makes the name public
    /// once registered when this registration asked for it (`public`).
    fn finish_in_background(&self, name: &str, owner: AccountId, term: u8, public: bool, rpc: Option<&str>) -> Result<PathBuf> {
        let log = register_log(name)?;
        let file = std::fs::File::create(&log).with_context(|| format!("cannot write {}", log.display()))?;
        let pass_via_stdin = fetch_persistent_storage_path()
            .ok()
            .is_some_and(|p| wallet::storage::Storage::is_encrypted(&p).unwrap_or(false))
            && std::env::var(PASSWORD_ENV_VAR).map_or(true, |value| value.is_empty())
            && WALLET_PASSWORD.get().is_some_and(|p| !p.is_empty());
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command
            .args(finisher_args(name, owner, term, public))
            .env("LOGOS_NAMES_PROGRAM", self.program.to_string())
            .stdout(file.try_clone()?)
            .stderr(file);
        if pass_via_stdin {
            // Pass the interactive unlock over a pipe on stdin (same channel as other secret inputs),
            // never on the command line or in an environment variable.
            command
                .env(PASSWORD_STDIN_ENV, "1")
                .stdin(std::process::Stdio::piped());
        } else {
            command
                .env_remove(PASSWORD_STDIN_ENV)
                .stdin(std::process::Stdio::null());
        }
        if let Some(rpc) = rpc {
            command.env("LOGOS_NAMES_RPC", rpc);
        }
        #[cfg(unix)]
        {
            // Its own process group, so closing the terminal doesn't stop it.
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        let mut child = command
            .spawn()
            .context("cannot start the background registration")?;
        if pass_via_stdin {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write as _;
                if let Some(password) = WALLET_PASSWORD.get() {
                    stdin
                        .write_all(password.as_bytes())
                        .and_then(|()| stdin.write_all(b"\n"))
                        .context("passing wallet unlock to background registration")?;
                }
            }
        }
        // Kept until it ends (`Command::Register` clears it), so the Basecamp module knows the
        // wallet is busy while it proves; a process that is gone no longer counts.
        let mut defaults = load_defaults();
        defaults.background.insert(name.to_owned(), child.id());
        save_defaults(&defaults)?;
        Ok(log)
    }
    /// Adds `term` (including `permanent`) to the time `name` is held for, paid by `payer` or else its owner.
    async fn renew(&mut self, name: &str, term: u8, payer: Option<AccountId>) -> Result<()> {
        if split_subname(name).is_some() {
            bail!("subnames do not renew independently; renew the parent name instead");
        }
        let (Derived { id: slot, .. }, record, _) = self.lookup(name).await?;
        if record.expires == u64::MAX {
            bail!("{name}{NAME_SUFFIX} is permanent (no expiry), so there is nothing to renew");
        }
        let payer = match payer {
            Some(payer) => payer,
            None => self.holder(name, &slot, &record).or_else(|_| default_private())?,
        };
        let settings = self.settings().await?;
        let (fee, treasury) = self.price(record.price_tier, payer, term).await?;
        let now = self.claim_time(payer).await?;
        println!(
            "renewing {name}{NAME_SUFFIX} ({}, {}) at {now} for a fee of {fee}",
            v8::tier_label(record.price_tier),
            v8::term_label(term)
        );
        let [rec_seed, ..] = name_seeds(&slot);
        let mut mentions = vec![
            self.own_actor(payer),
            self.registry_actor(rec_seed),
            self.registry_actor(settings_seed()),
        ];
        self.push_nft_mention(&mut mentions, settings.as_ref(), &record.nft_token_id);
        if record.listing.as_ref().is_some_and(|l| l.in_market) {
            mentions.push(self.market_bucket_actor(&slot));
        }
        if let Some(page) = record.site_listed {
            mentions.push(self.registry_actor(names_core::site_bucket_seed(names_core::bucket_of(&slot), page)));
        }
        mentions.extend(self.paying(&slot, payer, &Cost { amount: fee, base: fee, premium: 0, deposit: false, treasury }));
        self.send(mentions, &Instruction::Renew { id: slot, term, fee, treasury, now }, fee).await
    }

    /// Sets the registry's settings, signed by their admin or, while there are none,
    /// by the program's own account, whose key its deployer holds.
    #[allow(clippy::too_many_arguments)]
    async fn configure(
        &mut self,
        admin: AccountId,
        treasury: AccountId,
        prices: [[u128; 4]; 3],
        mode: u8,
        deposits: [u128; 2],
        premium_start: u128,
        nft_program: Option<AccountId>,
        signer: Option<AccountId>,
        claims: claims::ClaimSettings,
    ) -> Result<()> {
        let settings = self.settings().await?;
        let signer = match (signer, &settings) {
            (Some(signer), _) => signer,
            (None, Some(settings)) => settings.admin,
            (None, None) => self.program,
        };
        let nft_program = nft_program
            .or_else(|| settings.as_ref().map(|s| s.nft_program))
            .unwrap_or_else(|| AccountId::new([0; 32]));
        // A change of prices must not end a claim period.
        let claims = claims.over(settings.as_ref());
        self.send(
            vec![self.own_actor(signer), self.registry_actor(settings_seed())],
            &Instruction::Configure {
                admin,
                treasury,
                prices,
                mode,
                deposits,
                claims_root: claims.root,
                claims_until: claims.until,
                claims_program: claims.program,
                premium_start,
                nft_program,
            },
            0,
        )
        .await
    }

    /// Takes back `name` from the earlier chain's snapshot, for free, with its sealed
    /// profile and page exactly as they were: they are sealed under the name's key,
    /// which has not changed.
    async fn claim(&mut self, name: &str, snapshot: &std::path::Path) -> Result<()> {
        let settings = self.settings().await?.ok_or_else(|| anyhow!("this registry has no settings"))?;
        if settings.claims_root == [0; 32] {
            bail!("this registry takes no claims");
        }
        let now = self.now().await;
        if now >= settings.claims_until {
            bail!("the claim period ended at {}", readable(settings.claims_until));
        }
        let snapshot = claims::Snapshot::load(snapshot)?;
        if snapshot.program != settings.claims_program || snapshot.root() != settings.claims_root {
            bail!("that snapshot is not the one this registry's claims list was made from");
        }
        let Derived { id: base_id, key } = derive(name);
        let price_tier = price_tier_for_len(name.len());
        let slot = tiered_id(&base_id, price_tier);
        let (proof, record) = snapshot
            .claim(&base_id)
            .ok_or_else(|| anyhow!("{name}{NAME_SUFFIX} is not in the snapshot"))?;
        let key_chain = self.wallet.storage().key_chain();
        let holder = key_chain
            .public_account_ids()
            .map(|(account, _)| account)
            .chain(key_chain.private_account_ids().map(|(account, _)| account))
            .find(|account| owner_tag(&base_id, account) == record.owner)
            .ok_or_else(|| {
                anyhow!(
                    "no account in this wallet held {name}{NAME_SUFFIX} on the earlier chain. A public account comes back \
                     from the old wallet's recovery phrase (`names wallet restore-keys`, then `names wallet account new \
                     public` until its ID appears); a private one does not, because LEZ 0.4 derives other private account IDs"
                )
            })?;
        let existing = self.record(&slot).await?;
        if let Some(held) = &existing {
            if held.claimed {
                bail!("{name}{NAME_SUFFIX} was already claimed");
            }
            println!("{name}{NAME_SUFFIX} was registered here since; this claim replaces that registration");
        }
        println!("claiming {name}{NAME_SUFFIX}, held by {holder} on the earlier chain");
        let mut mentions = self.on_record_and_page(&slot, holder);
        mentions.push(self.registry_actor(settings_seed()));
        // The profile comes back as it was, made an address for this chain: the holder's account
        // when it is public, and receiving keys when it had none (SPEC.md §5).
        let mut profile = open_profile(&key, &record.sealed, name).unwrap_or_else(|| Profile { name: name.to_owned(), ..Profile::default() });
        let sealed = if self.complete_profile(name, &mut profile, holder)? {
            validate_profile(&profile).map_err(|reason| anyhow!(reason))?;
            seal_profile(&key, &profile)
        } else {
            record.sealed.clone()
        };
        let new_owner = owner_tag(&slot, &holder);
        let r#gen = v8::claim_generation(&slot, &new_owner, now);
        let new_token = nft_token_id(&slot, &r#gen);
        self.push_nft_mention(&mut mentions, Some(&settings), &new_token);
        self.push_nft_config_mention(&mut mentions, Some(&settings));
        if let Some(prev) = &existing {
            if prev.nft_token_id != new_token {
                self.push_nft_mention(&mut mentions, Some(&settings), &prev.nft_token_id);
            }
            self.push_cleanup_mentions(&mut mentions, &slot, prev);
        }
        self.send(
            mentions,
            &Instruction::Claim {
                id: base_id,
                sealed,
                now,
                proof,
                price_tier,
            },
            0,
        )
        .await?;
        let mut defaults = load_defaults();
        if !defaults.names.contains(&name.to_owned()) {
            defaults.names.push(name.to_owned());
            save_defaults(&defaults)?;
        }
        println!("{name}{NAME_SUFFIX} is yours again");
        if let Some(page) = snapshot.page(&base_id) {
            println!("restoring its page");
            self.send(
                self.on_record_and_page(&slot, holder),
                &Instruction::SetPage {
                    id: slot,
                    sealed: page,
                    site_dir: SiteDirOp::Keep,
                },
                0,
            )
            .await?;
        }
        Ok(())
    }

    /// Fills in what `name`'s profile must always carry for `holder` (SPEC.md §6, A name is an
    /// address): a public holder's account; for a private holder, whose account is never
    /// written, receiving keys from a new private account of this wallet when it has none.
    /// A public holder's keys are kept when there, never made here: the Names app can't claim
    /// private payments on LEZ 0.4, and a new account per edit would be left behind by a
    /// change that fails. Returns whether anything was added.
    fn complete_profile(&mut self, name: &str, profile: &mut Profile, holder: AccountId) -> Result<bool> {
        let private = self.is_private(holder);
        let mut added = complete_account(profile, holder, private);
        if private && profile.npk.is_none() {
            let (receiving, npk, vpk) = self.new_receiving_keys()?;
            println!("payments to {name}{NAME_SUFFIX} will arrive privately at Private/{receiving}");
            profile.npk = Some(npk);
            profile.vpk = vpk;
            added = true;
        }
        Ok(added)
    }

    /// Makes `name`, which this wallet holds, an address again when it isn't one: one profile
    /// change adding what [`Self::complete_profile`] adds, and nothing sent when nothing is
    /// missing. A profile that doesn't open with the name's key is left as it is.
    async fn repair(&mut self, name: &str) -> Result<()> {
        let (Derived { id, .. }, record, profile) = self.lookup_held(name).await?;
        let holder = self.holder(name, &id, &record)?;
        if !record.sealed.is_empty() && open_profile(&derive(name).key, &record.sealed, name).is_none() {
            bail!("{name}{NAME_SUFFIX}'s profile doesn't open with its name's key, so it is left as it is; nothing was sent");
        }
        let private = self.is_private(holder);
        let missing = if private { profile.npk.is_none() } else { profile.account.is_none() };
        if !missing {
            println!("{name}{NAME_SUFFIX} already points at you; nothing was sent");
            return Ok(());
        }
        self.edit(name, |_| Ok(())).await?;
        println!("{name}{NAME_SUFFIX} now points at you");
        Ok(())
    }

    /// Changes the profile of `name`: reads and opens it, applies `change`, then
    /// seals the whole of it again and replaces the record's sealed bytes.
    async fn edit(&mut self, name: &str, change: impl FnOnce(&mut Profile) -> Result<()>) -> Result<()> {
        if split_subname(name).is_some() {
            return self.edit_subname(name, change).await;
        }
        let (Derived { id: slot, key }, record, mut profile) = self.lookup_held(name).await?;
        let holder = self.holder(name, &slot, &record)?;
        change(&mut profile)?;
        // Whatever the change, the profile sealed is an address (SPEC.md §5): a name left
        // without its account or receiving keys (a transfer empties a profile) is mended by
        // its holder's next change, with no step of its own.
        self.complete_profile(name, &mut profile, holder)?;
        validate_profile(&profile).map_err(|reason| anyhow!(reason))?;
        let sealed = seal_profile(&key, &profile);
        let has_page = !self.actor_state(page_address(&self.program, &slot)).await?.is_empty();
        let has_site = has_page || v8::has_cid_site(&profile);
        let active_page = if has_site && record.site_listed.is_none() && !v8::discover_is_off(&profile) {
            self.site_dir_header().await?.active_page[usize::from(names_core::bucket_of(&slot))]
        } else {
            0
        };
        let now = self.now().await;
        let site_dir = v8::site_dir_op_for_edit(name, &record, &profile, has_page, now, active_page);
        let [rec_seed, ..] = name_seeds(&slot);
        let mut mentions = vec![self.own_actor(holder), self.registry_actor(rec_seed)];
        match &site_dir {
            SiteDirOp::Keep => {}
            SiteDirOp::Upsert { page, .. } => mentions.extend(self.site_actors(&slot, *page)),
            SiteDirOp::Remove => {
                if let Some(page) = record.site_listed {
                    mentions.extend(self.site_actors(&slot, page));
                }
            }
        }
        self.send(
            mentions,
            &Instruction::SetRecord {
                id: slot,
                sealed,
                site_dir,
            },
            0,
        )
        .await
    }

    /// Seals `page` as the page of `name`; `None` removes the page.
    async fn set_page(&mut self, name: &str, page: Option<PageContent>) -> Result<()> {
        self.set_page_with_opts(name, page, false, false, None).await
    }

    /// Seals `page` as the page of `name`, with explicit sites-directory opt-out/title options.
    async fn set_page_with_opts(
        &mut self,
        name: &str,
        page: Option<PageContent>,
        no_discover: bool,
        force_discover: bool,
        title: Option<&str>,
    ) -> Result<()> {
        if split_subname(name).is_some() {
            return self.set_page_subname(name, page).await;
        }
        let (Derived { id: slot, key }, record, profile) = self.lookup_held(name).await?;
        let holder = self.holder(name, &slot, &record)?;
        let publishing = page.is_some();
        let sealed = match page {
            Some(page) => {
                validate_page(&page).map_err(|reason| anyhow!(reason))?;
                seal_page(&key, &page)
            }
            None => Vec::new(),
        };
        let active_page = if publishing && !no_discover {
            self.site_dir_header().await?.active_page[usize::from(names_core::bucket_of(&slot))]
        } else {
            0
        };
        let now = self.now().await;
        let site_dir = v8::site_dir_op_for_page(
            name,
            &record,
            &profile,
            publishing,
            no_discover,
            force_discover,
            title,
            now,
            active_page,
        );
        let mut mentions = self.on_record_and_page(&slot, holder);
        match &site_dir {
            SiteDirOp::Keep => {}
            SiteDirOp::Upsert { page, .. } => mentions.extend(self.site_actors(&slot, *page)),
            SiteDirOp::Remove => {
                if let Some(page) = record.site_listed {
                    mentions.extend(self.site_actors(&slot, page));
                }
            }
        }
        self.send(
            mentions,
            &Instruction::SetPage {
                id: slot,
                sealed,
                site_dir,
            },
            0,
        )
        .await
    }

    /// Hands `name` to `new_owner`, clearing what the current owner set on it.
    async fn transfer(&mut self, name: &str, new_owner: AccountId) -> Result<()> {
        if split_subname(name).is_some() {
            return self.transfer_subname(name, new_owner).await;
        }
        if new_owner == self.program {
            bail!("that is the registry program's account, which can't hold a name");
        }
        let (Derived { id: slot, .. }, record, _) = self.lookup_held(name).await?;
        if holds_already(&slot, &record.owner, &new_owner) {
            bail!("{new_owner} already holds {name}{NAME_SUFFIX}, so nothing was sent");
        }
        let holder = self.holder(name, &slot, &record)?;
        let settings = self.settings().await?;
        let now = self.now().await;
        let mut mentions = self.on_record_and_page(&slot, holder);
        mentions.push(self.registry_actor(settings_seed()));
        self.push_nft_mention(&mut mentions, settings.as_ref(), &record.nft_token_id);
        self.push_cleanup_mentions(&mut mentions, &slot, &record);
        self.send(
            mentions,
            &Instruction::Transfer {
                id: slot,
                new_owner: owner_tag(&slot, &new_owner),
                now,
            },
            0,
        )
        .await
    }

    /// Releases `name`, emptying its record and page.
    async fn release(&mut self, name: &str) -> Result<()> {
        if split_subname(name).is_some() {
            return self.release_subname(name).await;
        }
        let (Derived { id: slot, .. }, record, _) = self.lookup_held(name).await?;
        let holder = self.holder(name, &slot, &record)?;
        let settings = self.settings().await?;
        // The deposit account's whole balance comes back to whoever releases.
        let held = deposit_address(&self.program, &slot);
        let refund = self
            .wallet
            .get_account_balance(held)
            .await
            .with_context(|| format!("could not read {name}{NAME_SUFFIX}'s deposit, so nothing was released"))?;
        let mut mentions = self.on_record_and_page(&slot, holder);
        mentions.push(self.registry_actor(settings_seed()));
        self.push_nft_mention(&mut mentions, settings.as_ref(), &record.nft_token_id);
        self.push_cleanup_mentions(&mut mentions, &slot, &record);
        if refund > 0 {
            println!("releasing {name}{NAME_SUFFIX}; its deposit of {refund} comes back to you");
            mentions.push(self.registry_balance(name_seeds(&slot)[2]));
            mentions.push(self.signer(holder).balance());
        }
        self.send(mentions, &Instruction::Release { id: slot, refund }, 0).await
    }

    /// Sends `instruction` from the signer whose actor is `mentions[0]`; `spent` is
    /// what it moves out of the signer's balance besides the fee.
    async fn send(&mut self, mentions: Vec<AccountMention>, instruction: &Instruction, spent: u128) -> Result<()> {
        let programs = self.programs_for(&mentions).await?;
        let message = borsh::to_vec(&RegistryMessage::Instruction(instruction.clone()))?;
        // A change that runs the name's tied NFT too (v8) is priced for it when sent unchecked.
        let cycles = call_cycles(instruction) + if programs.len() > 1 { NFT_CYCLES } else { 0 };
        self.transact(mentions, message, programs, spent, cycles).await
    }

    /// Sends `message` to the actor `mentions[0]` and confirms it applied. `mentions`
    /// must declare every actor the call reaches, and `programs` every program it runs.
    /// A private signer makes the whole transaction privacy-preserving: the programs run
    /// inside a proof made here, and the chain sees only their effects on public
    /// accounts, never the signer.
    async fn transact(
        &mut self,
        mentions: Vec<AccountMention>,
        message: Vec<u8>,
        programs: Vec<(AccountId, Program)>,
        spent: u128,
        cycles: u64,
    ) -> Result<()> {
        let dry_run = std::env::var_os("LOGOS_NAMES_DRY_RUN").is_some();
        let private = mentions.iter().any(|mention| mention.identity.is_private());
        if private {
            prover::to_prove()?;
        }
        let paying = mentions.clone();
        let before = if private { None } else { Some(self.held_by(&paying).await) };
        let wealth = if private { self.private_wealth().await } else { None };
        let hash = if private {
            // Checked as the wallet will pay it, before proving: by the account it acts for when
            // that holds the reserve, else by another private account that does.
            let acts_for = mentions
                .iter()
                .find(|mention| mention.authorizes && mention.identity.is_private())
                .map(|mention| mention.identity.account_id())
                .filter(|account| self.is_private(*account));
            let estimate = self.private_fee(cycles).await?;
            let mut from = "a private account".to_owned();
            if let Some(acts_for) = acts_for {
                let step = plan::Step { what: "this change".to_owned(), acts_for, moves_out: spent, credits: 0, payer: None, fee: estimate };
                let costed = self.plan_private("this change", &[step]).await?;
                if let Some(payer) = costed.payers.first() {
                    from = format!("Private/{payer}");
                }
            }
            println!("{}", fees::estimate_line(&estimate, &format!("paid inside the proof, from {from}")));
            if dry_run {
                bail!("LOGOS_NAMES_DRY_RUN is set, so nothing was sent (a private change is not tried first)");
            }
            println!("acting privately; proving it on this computer ({}), so the chain never learns your account", proving_words());
            let catalog: ProgramCatalog = programs.into_iter().collect();
            let started = std::time::Instant::now();
            let sent = self.wallet.send_privacy_preserving_tx(mentions, 0, message, &catalog).await;
            self.proved_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
            sent.map_err(|error| refused_or(error, "the sequencer did not accept the transaction"))?.0
        } else {
            // A call that fails is billed what it ran and keeps nothing, so try it here
            // first: the same run tells what a refused call would be refused for, and
            // sizes the gas limit, whose whole reserve is held from the payer meanwhile.
            // A build that can't run programs here (the bundled LEZ 0.4 tool with no r0vm)
            // sends it unchecked, with the cap measured for this call (`unchecked_limit`).
            let (cycles, limit) = if prover::can_run() {
                let cycles = self.simulate(&mentions, &message, programs).await?;
                (cycles, gas_limit_for(cycles))
            } else {
                if cycles == 0 {
                    bail!("names can't check this call on this computer, and it has no measured cost to send it with. Nothing was sent.");
                }
                let limit = unchecked_limit(cycles);
                // A refused call is charged its whole gas limit: at today's base fees, about this.
                let quote = self.wallet.client().get_fee_state().await?;
                let refused = fees::public(&quote, limit, limit, message.len()).about;
                println!("This computer can't check the call first. If the network refuses it, the fee (about {}) is still paid.", short_amount(refused));
                println!("  details: at most {} (the cap this call declares; gas limit {limit})", short_amount(max_fee_for(limit)));
                (cycles, limit)
            };
            let max_fee = self.check_payer(&mentions, message.len(), spent, limit, cycles).await?;
            if dry_run {
                bail!("LOGOS_NAMES_DRY_RUN is set, so nothing was sent");
            }
            // Pin both gas_limit and max_fee so WalletCore::send_public skips its own
            // measure_public (program fetch + 2 redundant simulations) and bounds revert burn;
            // unchecked (the bundled tool, no r0vm), the wallet's own run is skipped this way too.
            self.wallet.set_fee_params(FeeParams {
                gas_limit: Some(limit),
                max_fee: Some(max_fee),
                ..Default::default()
            });
            let sent = self.wallet.send_pub_tx(mentions, 0, message).await;
            self.wallet.set_fee_params(FeeParams::default());
            self.sending = None;
            sent.context("the sequencer did not accept the transaction")?
        };
        module::note_sent(&hash.to_string());
        println!("submitted {hash}");
        let (block, block_fee) = self.finish_landed(hash).await.unapplied("the transaction")?;
        println!("applied in block {block}");
        match before {
            Some(before) => {
                let line = match block_fee {
                    Some(paid) => Some(format!("fee paid: {paid}")),
                    None => fees::paid_line_of(before, self.held_by(&paying).await, spent),
                };
                if let Some(line) = line {
                    println!("{line}");
                }
            }
            None => {
                let after = self.private_wealth().await;
                println!("{}", private_fee_line(block_fee, private_fee_paid(wealth.as_ref(), after.as_ref(), 0, spent)));
            }
        }
        Ok(())
    }

    /// Dry-runs a public change with the same `simulate` and `fees::public` calculation that
    /// `transact` + `check_payer` use, without signing or sending anything. Returns JSON:
    /// `{about, at_most, cycles, limit, spent, simulated, payer?, balance?, covered?, revert?}`.
    #[allow(dead_code)]
    pub(crate) async fn estimate_public(
        &self,
        mentions: Vec<AccountMention>,
        message: Vec<u8>,
        programs: Vec<(AccountId, Program)>,
        spent: u128,
        fallback_cycles: u64,
    ) -> Result<serde_json::Value> {
        self.estimate_public_with_payer(mentions, message, programs, spent, fallback_cycles, None)
            .await
    }

    pub(crate) async fn estimate_public_with_payer(
        &self,
        mentions: Vec<AccountMention>,
        message: Vec<u8>,
        programs: Vec<(AccountId, Program)>,
        spent: u128,
        fallback_cycles: u64,
        explicit_payer: Option<AccountId>,
    ) -> Result<serde_json::Value> {
        let (cycles, limit, simulated) = if prover::can_run() {
            match self.simulate(&mentions, &message, programs).await {
                Ok(cycles) => (cycles, gas_limit_for(cycles), true),
                Err(err) => {
                    return Ok(serde_json::json!({
                        "simulated": true,
                        "revert": err.to_string(),
                        "spent": spent.to_string(),
                    }));
                }
            }
        } else {
            let c = if fallback_cycles > 0 { fallback_cycles } else { 65_590 };
            (c, unchecked_limit(c), false)
        };
        let quote = self.wallet.client().get_fee_state().await?;
        let estimate = fees::public(&quote, cycles, limit, message.len());
        let payer = explicit_payer.or_else(|| {
            mentions
                .iter()
                .find(|mention| mention.authorizes)
                .and_then(|mention| mention.identity.public_account_id())
        });
        let balance = match payer {
            Some(id) => self.wallet.get_account_balance(id).await.ok(),
            None => None,
        };
        let needed = spent.saturating_add(estimate.at_most);
        let covered = balance.map(|bal| bal >= needed);
        let mut out = serde_json::json!({
            "about": estimate.about.to_string(),
            "at_most": estimate.at_most.to_string(),
            "cycles": cycles,
            "limit": limit,
            "spent": spent.to_string(),
            "simulated": simulated,
        });
        if let Some(id) = payer {
            out["payer"] = serde_json::json!(format!("Public/{id}"));
        }
        if let Some(bal) = balance {
            out["balance"] = serde_json::json!(bal.to_string());
        }
        if let Some(ok) = covered {
            out["covered"] = serde_json::json!(ok);
        }
        Ok(out)
    }

    /// What the accounts that can pay for a change over `mentions` hold together: its
    /// signing public accounts this wallet holds keys for, read from the chain, and every private account of this
    /// wallet, as the wallet last saw them. Measured before and after a change, the
    /// difference less what it moved is its fee (LEZ 0.4 keeps no receipt of fees).
    /// `None` when a public balance couldn't be read: the fee is unknown then.
    async fn held_by(&self, mentions: &[AccountMention]) -> Option<u128> {
        let mut held = 0_u128;
        let key_chain = self.wallet.storage().key_chain();
        for (id, _) in key_chain.private_account_ids() {
            let balance = self.wallet.get_account_private(id).and_then(|account| account.data.native_balance().ok());
            held = held.saturating_add(balance.unwrap_or(0));
        }
        // Only this wallet's own public accounts: a change also has program-owned accounts
        // sign (a registry's deposit account, say), and what moves into those is not a fee.
        let signers: std::collections::BTreeSet<AccountId> = mentions
            .iter()
            .filter(|mention| mention.authorizes)
            .filter_map(|mention| mention.identity.public_account_id())
            .filter(|account| self.wallet.get_account_initial_key(*account).is_some())
            .collect();
        for id in signers {
            held = held.saturating_add(self.wallet.get_account_balance(id).await.ok()?);
        }
        Some(held)
    }

    /// Waits for `hash` to be included and returns its block. A block includes reverted
    /// transactions too, so inclusion alone proves nothing. A private account's note was
    /// spent and a new one made: it is recorded here, or the next private change would
    /// spend the old note and be refused.
    async fn finish(&mut self, hash: HashType) -> Result<u64> {
        self.finish_landed(hash).await.map(|(block_id, _)| block_id)
    }

    /// `finish`, and the fee the transaction paid when its block tells it (it is the
    /// block's only charged transaction).
    async fn finish_landed(&mut self, hash: HashType) -> Result<(u64, Option<u128>)> {
        // Bounded here: the wallet's own poll waited 11m48s for a change the sequencer had
        // dropped (another from the same account took its nonce) and then said only "not
        // found in preconfigured amount of blocks" (second-concurrent-transfer-hangs).
        // 0.19.13: counted in blocks, not only seconds (`inclusion_given_up`).
        // 0.21.20: giving up is never "not applied". The sequencer keeps a change it hasn't
        // taken (its queue has no expiry) and on the v0.4.1 testnet sequencers take turns, so a
        // private call landed 3 minutes after this wait had said "not applied" (deal-room
        // spike S6). It ends `NotSeenYet` ("not seen yet, still checking") instead.
        let (tx, block_id) = watch_inclusion(&self.wallet, hash).await?;
        let outcome = outcome_in(&self.wallet, hash, block_id).await?;
        if let LeeTransaction::PrivacyPreserving(tx) = &tx {
            let key_chain = self.wallet.storage_mut().key_chain_mut();
            let mut index = key_chain.build_latest_nullifier_index();
            key_chain.follow_transaction(&tx.message, outcome.reverted, false, &mut index);
            save_wallet(&mut self.wallet)?;
        }
        outcome.applied(hash, block_id)
    }

    /// Runs the call against current chain state with the deployed bytecode, without
    /// sending it, and returns the cycles it takes. A call the program would refuse
    /// fails here, before any fee is paid. No proving, so it takes about a second.
    async fn simulate(
        &self,
        mentions: &[AccountMention],
        message: &[u8],
        programs: Vec<(AccountId, Program)>,
    ) -> Result<u64> {
        prover::to_run()?;
        let actors: Vec<Actor> = mentions.iter().map(AccountMention::actor).collect();
        let mut states = std::collections::HashMap::new();
        for actor in &actors {
            let state = self.actor_state_of(actor.account_id, actor.program_account_id).await?;
            states.insert(*actor, state.into());
        }
        let signers_set: std::collections::BTreeSet<AccountId> = mentions
            .iter()
            .filter(|mention| mention.authorizes && mention.identity.public_account_id().is_some())
            .map(|mention| mention.identity.account_id())
            .filter(|account| self.wallet.get_account_initial_key(*account).is_some())
            .collect();
        let signers: Vec<AccountId> = signers_set.iter().copied().collect();
        let nonces = self.wallet.get_accounts_nonces(&signers).await?;
        let public_actors = mentions.iter().map(|mention| {
            let authority = if mention.authorizes && signers_set.contains(&mention.identity.account_id()) {
                Authority::Signer
            } else {
                Authority::None
            };
            (mention.actor(), authority)
        });
        let root = actors.first().copied().ok_or_else(|| anyhow!("a call needs a root actor"))?;
        let tx = TxMessage::new(
            root,
            message.to_vec(),
            public_actors,
            signers.into_iter().zip(nonces).collect(),
            None,
            Vec::new(),
        );
        let witness = WitnessSet::from_raw_parts(Vec::new());
        let tx = PublicTransaction::new(tx, witness);
        let simulation = Simulation { public_actor_states: states, admitted_accounts: None };
        let catalog: ProgramCatalog = programs.into_iter().collect();
        // No transaction may declare more gas than a block holds.
        let budget = self.wallet.client().get_fee_state().await?.max_gas_exec;
        let (cycles, result) = tokio::task::spawn_blocking(move || {
            quietly(|| simulate_public_transaction(&tx, &simulation, &catalog, budget))
        })
        .await?;
        result.map_err(|error| {
            // The rule broken, not only "violated execution rules" (Names 0.23.3).
            let mut text = format!("refused: {error}");
            let mut cause = std::error::Error::source(&error);
            while let Some(inner) = cause {
                text.push_str(&format!(": {inner}"));
                cause = inner.source();
            }
            if std::env::var_os("LOGOS_NAMES_DEBUG").is_some() {
                text.push_str(&format!(" [{error:?}]"));
            }
            anyhow!(text)
        })?;
        Ok(cycles)
    }

    /// Checks that the account paying a public call's fee holds what the call takes from
    /// it (a fee or deposit) plus the fee reserve at `limit`, so a short account is told
    /// so here instead of refused by the sequencer. The reserve is priced at the highest
    /// base fees the next block can have. Returns the `max_fee` cap for `limit`.
    async fn check_payer(&self, mentions: &[AccountMention], bytes: usize, spent: u128, limit: u64, cycles: u64) -> Result<u128> {
        let cap = max_fee_for(limit);
        // The wallet has the first funded signing account pay the fee: a public account it holds the
        // key for, as `simulate` picks signers. A program's own account (a PDA, such as wLEZ's
        // settings) can be marked as authorizing but is never signed for and never pays (0.23.1:
        // a wrap was refused as "DCwG… holds 0" while the main account held plenty).
        let Some(payer) = mentions
            .iter()
            .filter(|mention| mention.authorizes && mention.identity.public_account_id().is_some())
            .map(|mention| mention.identity.account_id())
            .find(|account| self.wallet.get_account_initial_key(*account).is_some())
        else {
            return Ok(cap);
        };
        let quote = self.wallet.client().get_fee_state().await?;
        // The transaction's bytes are billed too: signatures, nonces and actors besides the message.
        let estimate = fees::public(&quote, cycles, limit, bytes);
        let reserve = estimate.at_most;
        println!("{}", fees::estimate_line(&estimate, &format!("gas: {cycles} cycles, limit {limit}")));
        if std::env::var_os("LOGOS_NAMES_DRY_RUN").is_some() {
            println!("fee reserve: {reserve} from Public/{payer}, plus {spent} the call moves");
        }
        if reserve > cap {
            bail!("the chain's fees are too high right now: this call's fee reserve of {reserve} is above the wallet's cap of {cap}");
        }
        let balance = self.wallet.get_account_balance(payer).await?;
        if balance < spent.saturating_add(reserve) {
            if spent > 0 {
                bail!(
                    "Public/{payer} holds {balance}; this takes {spent}, and about {reserve} more is held for the fee while it runs"
                );
            }
            bail!("Public/{payer} holds {balance}; about {reserve} is held for the fee while this runs");
        }
        Ok(cap)
    }

    /// Pays `amount` to the public account `name` points at.
    async fn pay(&mut self, name: &str, amount: u128, from: AccountId) -> Result<()> {
        let (_, _, profile) = self.lookup(name).await?;
        let to = profile
            .account
            .map(AccountId::new)
            .ok_or_else(|| anyhow!("{name} has no public account set"))?;
        let before = self.wallet.get_account_balance(to).await?;
        // LEZ 0.4 credits a public account the chain doesn't know yet only when the sender
        // supplies its public key (`wallet auth-transfer send --to-pk`), and a name publishes
        // the account id, not the key. Such a transfer reverts, and the payer still pays its
        // fee, so refuse before sending. Paying the name privately works whatever the account.
        let unused = before == 0
            && self.wallet.get_accounts_nonces(&[to]).await?.first().copied().unwrap_or_default()
                == lee_core::account::Nonce::default();
        if unused {
            bail!("{}", pay_address::UNSEEN_ACCOUNT_MSG);
        }

        if self.is_private(from) {
            prover::to_prove()?;
        }
        println!("paying {amount} to {name}{NAME_SUFFIX} ({to})");
        let paying = vec![self.signer(from).balance()];
        let held = self.held_by(&paying).await;
        self.print_transfer_fee(from).await?;
        // From a private account this is a deshielded transfer: the chain sees the
        // public account credited, but not who paid.
        let (hash, _) = if self.is_private(from) {
            println!("from a private account; proving it on this computer ({}), so the chain never learns your account", proving_words());
            NativeTokenTransfer(&self.wallet)
                .transfer(self.signer(from), AccountIdentity::PublicNoSign(to), amount, CreditDelivery::Automatic)
                .await
        } else {
            // The fee reserve leaves the account before the transfer runs, and a
            // transfer that then fails still pays for what it ran; 64 is the
            // wallet's assumed worst base fee.
            let balance = self.wallet.get_account_balance(from).await?;
            let reserve = u128::from(NATIVE_TRANSFER_GAS_LIMIT + 1_000) * 64;
            if balance < amount.saturating_add(reserve) {
                bail!("Public/{from} holds {balance}; sending {amount} needs about {reserve} more for the fee");
            }
            let saved = self.wallet.config().clone();
            let mut config = saved.clone();
            config.gas_limit = NATIVE_TRANSFER_GAS_LIMIT;
            self.wallet.set_config(config);
            let sent = NativeTokenTransfer(&self.wallet)
                .transfer(
                    AccountIdentity::Public(from),
                    AccountIdentity::PublicNoSign(to),
                    amount,
                    CreditDelivery::Automatic,
                )
                .await;
            self.wallet.set_config(saved);
            sent
        }
        .context("the sequencer did not accept the transfer")?;
        println!("submitted {hash}");
        let block = self.finish(hash).await.unapplied("the transfer")?;

        // A block includes failed transactions too, so confirm the money arrived.
        let after = self.wallet.get_account_balance(to).await?;
        if from != to && after < before.saturating_add(amount) {
            bail!("transfer {hash} was included in block {block} but {name} was not credited");
        }
        println!("paid in block {block}");
        if let Some(line) = fees::paid_line_of(held, self.held_by(&paying).await, amount) {
            println!("{line}");
        }
        Ok(())
    }

    /// Prints what a native transfer from `from` costs in fees.
    async fn print_transfer_fee(&self, from: AccountId) -> Result<()> {
        let quote = self.wallet.client().get_fee_state().await?;
        let (estimate, how) = if self.is_private(from) {
            (fees::private(&quote, self.wallet.config().fee_headroom_blocks), "a private transfer, paid inside the proof")
        } else {
            (fees::native_public(&quote, NATIVE_TRANSFER_GAS_LIMIT), "a public transfer")
        };
        println!("{}", fees::estimate_line(&estimate, how));
        Ok(())
    }

    /// Pays `amount` to the private receiving keys `name` publishes.
    async fn pay_private(&mut self, name: &str, amount: u128, from: AccountId) -> Result<()> {
        prover::to_prove()?;
        let (_, _, profile) = self.lookup(name).await?;
        let recipient = private_keys_of(name, &profile)?;
        let paying = vec![self.signer(from).balance()];
        let held = self.held_by(&paying).await;
        self.print_transfer_fee(from).await?;
        // A payment to someone's private keys arrives as a pending credit, and claiming it
        // is a private transaction of its own (SC-1): below its fee it is worth nothing.
        let quote = self.wallet.client().get_fee_state().await?;
        let claim = fees::private(&quote, self.wallet.config().fee_headroom_blocks);
        if amount <= claim.about {
            println!(
                "note: claiming this costs the holder a private transaction (about {}, paid from another private account of theirs), more than the {amount} you are paying",
                claim.about
            );
        }
        if self.is_private(from) {
            // From a private account neither side is seen: no sender, no recipient,
            // no amount.
            println!("paying {amount} privately to {name}{NAME_SUFFIX} from a private account; generating the proof");
            let (hash, _) = NativeTokenTransfer(&self.wallet)
                .transfer(self.signer(from), recipient, amount, CreditDelivery::Automatic)
                .await
                .context("the sequencer did not accept the transfer")?;
            println!("submitted {hash}");
            let block = self.finish(hash).await.unapplied("the transfer")?;
            println!("included in block {block}; it waits for {name}{NAME_SUFFIX}'s holder as a pending credit, which they claim with `names receive`");
            if let Some(line) = fees::paid_line_of(held, self.held_by(&paying).await, amount) {
                println!("{line}");
            }
            return Ok(());
        }
        let before = self.wallet.get_account_balance(from).await?;

        println!("paying {amount} privately to {name}{NAME_SUFFIX}; generating the proof");
        println!("(paying from a public account shows that account as the payer, the amount, and the account paid, which anyone who resolves {name} can tie to it; pay from a Private/ account to hide all three)");
        let (hash, _) = NativeTokenTransfer(&self.wallet)
            .transfer(AccountIdentity::Public(from), recipient, amount, CreditDelivery::Automatic)
            .await
            .context("the sequencer did not accept the transfer")?;
        println!("submitted {hash}");
        let block = self.finish(hash).await.unapplied("the transfer")?;

        // The recipient's balance is private, so the sender's debit is all that can be
        // checked here. It is a weak check: a fee alone can exceed a small amount.
        let debited = before.saturating_sub(self.wallet.get_account_balance(from).await?);
        if debited < amount {
            bail!("transfer {hash} was included in block {block} but {from} was not debited");
        }
        println!("included in block {block}; {from} was debited {debited} (the amount, plus any fee)");
        println!("it waits for {name}{NAME_SUFFIX}'s holder as a pending credit, which they claim with `names receive`");
        if let Some(line) = fees::paid_line_of(held, self.held_by(&paying).await, amount) {
            println!("{line}");
        }
        Ok(())
    }

    /// Claims the native payments waiting for this wallet's private accounts (payments to
    /// a name's private keys arrive this way). Each claim is a private transaction whose
    /// fee comes from `fee_from`, or the private account of this wallet that holds the
    /// most: the receiving account starts empty and can't pay it (SC-1).
    async fn receive(&mut self, fee_from: Option<AccountId>, list: bool, all: bool) -> Result<()> {
        self.wallet.sync_to_latest_block().await.ok();
        let pending: Vec<_> = self
            .wallet
            .owned_pending_messages()
            .await
            .context("cannot read pending payments")?
            .into_iter()
            .filter(|message| message.native_credit().is_some())
            .collect();
        if pending.is_empty() {
            println!("nothing to receive");
            return Ok(());
        }
        let total: u128 = pending.iter().filter_map(|message| message.native_credit()).sum();
        println!("{} payment(s) waiting, {total} in all:", pending.len());
        for message in &pending {
            println!(
                "  {} to Private/{} (position {}){}",
                message.native_credit().unwrap_or(0),
                message.body.to.account_id,
                message.position,
                if is_fee_refund(message) { ", a fee's refund" } else { "" }
            );
        }
        if list {
            return Ok(());
        }
        let quote = self.wallet.client().get_fee_state().await?;
        let fee = fees::private(&quote, self.wallet.config().fee_headroom_blocks);
        // A credit worth less than claiming it costs (a private fee's refund, most often) is
        // left: claiming it would lose money. `--all` claims it anyway.
        // A fee's refund is left even with `--all`: claiming it pays a claim's fee and makes
        // a new refund of about the same.
        let (pending, left): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|message| worth_claiming(message.native_credit().unwrap_or(0), is_fee_refund(message), all, fee.about));
        for message in &left {
            let credit = message.native_credit().unwrap_or(0);
            let to = message.body.to.account_id;
            if is_fee_refund(message) && credit <= fee.about {
                println!(
                    "left waiting: {credit} to Private/{to}, a fee's refund: claiming it costs about {}, and makes a new refund of about the same",
                    fee.about
                );
            } else {
                println!(
                    "left waiting: {credit} to Private/{to}: claiming it costs about {}, more than it holds (`names receive --all` claims it anyway)",
                    fee.about
                );
            }
        }
        if pending.is_empty() {
            println!("nothing worth claiming");
            return Ok(());
        }
        prover::to_prove()?;
        // The largest first: when the payer can't pay for every claim, the most arrives.
        let mut pending = pending;
        pending.sort_by_key(|message| std::cmp::Reverse(message.native_credit().unwrap_or(0)));
        let receivers: std::collections::BTreeSet<AccountId> =
            pending.iter().map(|message| message.body.to.account_id).collect();
        let holdings = self.private_holdings().await?;
        let holds = |id: AccountId| {
            holdings.iter().find(|holding| holding.id == id).map_or(0, |holding| holding.note.saturating_add(holding.credits.iter().sum()))
        };
        let payer = match fee_from {
            Some(account) => {
                if !self.is_private(account) {
                    bail!("a claim's fee is paid inside its proof, so --fee-from must be a private account of this wallet");
                }
                account
            }
            None => holdings
                .iter()
                .map(|holding| holding.id)
                .filter(|id| !receivers.contains(id))
                .max_by_key(|id| holds(*id))
                .ok_or_else(|| {
                    anyhow!("no other private account of this wallet can pay the claim fee; move some funds into one with `names setup --shield=<amount>`")
                })?,
        };
        // Every claim is checked before the first is proven, as the wallet will pay them all
        // from the payer (multi-claim-precheck-checks-one-claim). What the payer can't pay for
        // at the worst case is left waiting, said here, never tried and failed halfway.
        let steps: Vec<plan::Step<AccountId>> = pending
            .iter()
            .map(|message| {
                let credit = message.native_credit().unwrap_or(0);
                let to = message.body.to.account_id;
                plan::Step { what: format!("claiming {} into Private/{to}", plan::grouped(credit)), acts_for: to, moves_out: 0, credits: credit, payer: Some(payer), fee }
            })
            .collect();
        let fits = plan::fitting(&holdings, &steps);
        if fits == 0 {
            let short = plan::check(&holdings, &steps[..1]).err().ok_or_else(|| anyhow!("the claim can't be checked"))?;
            bail!(plan::refusal("claiming", &holdings, &steps[..1], &short, |id| format!("Private/{id}")));
        }
        let count = pending.len();
        let later = pending.split_off(fits);
        if !later.is_empty() {
            println!(
                "claiming {fits} of {count}: Private/{payer} holds {}, enough for {fits} claim(s) if fees climb to {} each; the rest wait for another `names receive`",
                holds(payer),
                fee.at_most
            );
            for message in &later {
                println!(
                    "left waiting: {} to Private/{}: Private/{payer} can't also pay for this claim; claim it once Private/{payer} holds more",
                    message.native_credit().unwrap_or(0),
                    message.body.to.account_id
                );
            }
        }
        // Said before any claim, so a job that stops partway still names its payer.
        println!("fee paid from Private/{payer}");
        self.wallet.set_fee_params(FeeParams {
            payer: Some(AccountIdWithPrivacy::Private(payer)),
            ..Default::default()
        });
        let total = pending.len();
        let waiting: Vec<(u128, AccountId)> =
            pending.iter().chain(&later).map(|message| (message.native_credit().unwrap_or(0), message.body.to.account_id)).collect();
        let mut landed: Vec<String> = Vec::new();
        for (index, message) in pending.into_iter().enumerate() {
            let (amount, to) = waiting[index];
            // Every claim prints its own estimate and fee paid; the module adds them up.
            println!("{}", fees::estimate_line(&fee, &format!("claim {} of {total}, paid from Private/{payer} inside the proof", index + 1)));
            println!("receiving {amount} into Private/{to}; proving it on this computer (several minutes)");
            let before = self.private_wealth().await;
            let claimed = match self.wallet.receive_pending_message(message).await {
                Ok((hash, _)) => {
                    println!("submitted {hash}");
                    self.finish_landed(hash).await.unapplied("the claim")
                }
                Err(error) => Err(refused_or(error, "the sequencer did not accept the claim")),
            };
            let (block, block_fee) = match claimed {
                Ok(landed) => landed,
                Err(error) => {
                    save_wallet(&mut self.wallet)?;
                    // What stopped, what landed and what still waits, in the log the module reads
                    // (partial-claim-job-and-pages-say-nothing-true).
                    for (amount, to) in &waiting[index..total] {
                        println!("left waiting: {amount} to Private/{to}: not claimed");
                    }
                    let done = if landed.is_empty() { "nothing was claimed".to_owned() } else { format!("claimed {} of {count} ({})", landed.len(), landed.join(", ")) };
                    bail!(
                        "{done}. The claim of {} into Private/{to} stopped: {error:#}. It and the rest still wait, nothing of them is lost: run `names receive` again",
                        plan::grouped(amount)
                    );
                }
            };
            // Read once the wallet has caught up: before that it said "now holds 0".
            let after = self.private_wealth().await;
            println!("received in block {block}; Private/{to} now holds {}", private_held(&self.wallet, to));
            println!("{}", private_fee_line(block_fee, private_fee_paid(before.as_ref(), after.as_ref(), 0, 0)));
            landed.push(format!("{} into Private/{to}", plan::grouped(amount)));
        }
        save_wallet(&mut self.wallet)?;
        Ok(())
    }

    /// Where paying `name` goes, as `names pay` decides it (see [`pays_publicly`]): its
    /// public account, or its private receiving keys.
    async fn payee(&self, name: &str, public: bool, private: bool) -> Result<AccountIdentity> {
        let name = &self.following(name).await?;
        let (_, _, profile) = self.lookup(name).await?;
        if pays_publicly(&profile, public, private) {
            let to = profile
                .account
                .map(AccountId::new)
                .ok_or_else(|| anyhow!("{name} has no public account set"))?;
            return Ok(AccountIdentity::PublicNoSign(to));
        }
        private_keys_of(name, &profile)
    }

    /// The name's page, opened with its key, if it has one.
    async fn page(&self, name: &str) -> Result<Option<PageContent>> {
        if split_subname(name).is_some() {
            return self.page_subname(name).await;
        }
        let (Derived { id, key }, _, _) = self.lookup(name).await?;
        let bytes = self.actor_state(page_address(&self.program, &id)).await?;
        if bytes.is_empty() {
            return Ok(None);
        }
        let page: Page = borsh::from_slice(&bytes).context("the page account does not hold a page")?;
        Ok(open_page(&key, &page.sealed))
    }

    async fn resolve(&self, name: &str) -> Result<serde_json::Value> {
        if split_subname(name).is_some() {
            return self.resolve_subname(name).await;
        }
        let (Derived { id: slot, key }, record, profile) = self.lookup_held(name).await?;
        let settings = self.settings().await?;
        let now = local_now();
        let grace_ends = (record.expires != u64::MAX).then(|| record.expires.saturating_add(GRACE_MS));
        let past_grace = grace_ends.is_some_and(|g| now >= g);
        if past_grace {
            let (premium, premium_ends) = v8::lapsed_premium(settings.as_ref(), Some(&record), now);
            if premium > 0 {
                return Ok(serde_json::json!({
                    "name": name,
                    "registered": false,
                    "lapsed": true,
                    "in_grace": false,
                    "past_grace": true,
                    "expired_at": record.expires,
                    "grace_ended": grace_ends,
                    "rerelease_premium": premium.to_string(),
                    "premium_ends": premium_ends,
                    "price_tier": record.price_tier,
                }));
            }
            bail!("{name} is not registered");
        }
        let page_bytes = self.actor_state(page_address(&self.program, &slot)).await?;
        let page = if page_bytes.is_empty() {
            None
        } else {
            let page: Page =
                borsh::from_slice(&page_bytes).context("the page account does not hold a page")?;
            open_page(&key, &page.sealed)
        };
        let page = page.map_or(serde_json::Value::Null, |page| {
            serde_json::json!({
                "content_type": page.content_type,
                "bytes": page.body.len(),
            })
        });
        let discover_off = v8::discover_is_off(&profile);
        let token = token_of(name, &profile)?;
        let token_json = token_entry_json(token.as_ref());
        let texts: serde_json::Map<String, serde_json::Value> = profile
            .texts
            .into_iter()
            .map(|text| (text.key, text.value.into()))
            .collect();
        let in_grace = record.expires != u64::MAX && now >= record.expires;
        let nft_program = settings.as_ref().map(|s| s.nft_program).filter(|p| *p != AccountId::new([0; 32]));
        let nft_json = if record.nft_token_id != [0; 32] {
            serde_json::json!({
                "token_id": hex::encode(record.nft_token_id),
                "token_account": nft_program.map(|p| nft_token_address(&p, &record.nft_token_id).to_string()),
                "program": nft_program.map(|p| p.to_string()),
                "shielded": record.nft_shielded,
            })
        } else {
            serde_json::Value::Null
        };
        let listing_json = record.listing.map(|l| {
            let (seller, fee) = sale_split(l.price);
            serde_json::json!({
                "price": l.price.to_string(),
                "fee": fee.to_string(),
                "seller_receives": seller.to_string(),
                "pay_to": l.pay_to.to_string(),
                "expires_at": l.expires_at,
                "nonce": l.nonce,
                "in_market": l.in_market,
            })
        });
        let subname_sale_json = record.subname_sale.map(|s| {
            serde_json::json!({
                "price": s.price.to_string(),
                "payout": s.payout.to_string(),
            })
        });
        Ok(serde_json::json!({
            "name": name,
            "held_by": self.holder(name, &slot, &record).ok().map(|account| account.to_string()),
            "price_tier": record.price_tier,
            "permanent": record.expires == u64::MAX,
            "expires": (record.expires != u64::MAX).then_some(record.expires),
            "expires_date": if record.expires == u64::MAX { "never".to_owned() } else { readable(record.expires) },
            "lapsed": in_grace,
            "in_grace": in_grace,
            "grace_ends": grace_ends,
            "rerelease_premium_start": settings.as_ref().filter(|s| s.premium_start > 0).map(|s| s.premium_start.to_string()),
            "payable_privately": profile.npk.is_some() && !profile.vpk.is_empty(),
            "public_account": profile.account.map(|account| AccountId::new(account).to_string()),
            "nft": nft_json,
            "listing": listing_json,
            "subname_sale": subname_sale_json,
            "site_listed": record.site_listed,
            "discover_off": discover_off,
            "token": token_json,
            "texts": texts,
            "page": page,
        }))
    }

}

/// Whether paying a name goes to its public account: when asked (`--public`), or when the
/// name publishes no private receiving keys but a public account and `--private` was not
/// asked. Otherwise payments go to its private keys.
fn pays_publicly(profile: &Profile, public: bool, private: bool) -> bool {
    let has_keys = profile.npk.is_some() && !profile.vpk.is_empty();
    // A build that can't prove (the LEZ 0.4 tool shipped inside Names) pays a name's published
    // account rather than refusing: a private payment would need a proof.
    public || (!private && profile.account.is_some() && (!has_keys || !prover::can_prove()))
}

/// The name's private receiving keys as a payment destination. A credit to them stays
/// pending until the holder's wallet receives it.
fn private_keys_of(name: &str, profile: &Profile) -> Result<AccountIdentity> {
    let npk = profile.npk.ok_or_else(|| anyhow!("{name} has no private keys set"))?;
    let vpk = lee_core::encryption::ViewingPublicKey::from_bytes(profile.vpk.clone())
        .map_err(|error| anyhow!("{name} publishes an invalid viewing key: {error}"))?;
    Ok(AccountIdentity::PrivateForeign { npk: NullifierPublicKey(npk), vpk, kind: PrivateAccountKind::Regular })
}

/// What a page shown by `names open` may do: run its own inline script and style and
/// use data: URLs, nothing else. It loads nothing from the network, so opening a
/// name tells no third party, and the sandbox gives it an origin of its own.
const VIEWER_CSP: &str = "sandbox allow-scripts allow-popups; default-src 'none'; \
    script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; \
    media-src data:; form-action 'none'; base-uri 'none'";

/// Serves `page` to this machine only, until interrupted.
/// Escapes text for HTML: entries are written by whoever holds the name.
fn html_escape(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            '\'' => "&#39;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

/// A profile card built on this machine from the name's own entries (`display`,
/// `bio`, `avatar` and the rest): nothing beyond the record is published or fetched.
fn profile_card(name: &str, profile: &Profile, has_page: bool, storage: &str) -> String {
    let text = |key: &str| profile.texts.iter().find(|t| t.key == key).map(|t| t.value.as_str());
    let display = text("display").unwrap_or(name);
    // Only an inline image: anything else would make the browser fetch it.
    let picture = |key: &str| {
        text(key)
            .filter(|v| {
                ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/gif;base64,", "data:image/webp;base64,"]
                    .iter()
                    .any(|prefix| v.starts_with(prefix))
            })
            .map(|v| format!("<img class=\"{key}\" src=\"{}\" alt=\"\">", html_escape(v)))
            .unwrap_or_default()
    };
    let (avatar, banner) = (picture("avatar"), picture("banner"));
    let bio = text("bio").map(|v| format!("<p class=\"bio\">{}</p>", html_escape(v))).unwrap_or_default();
    let mut rows = Vec::new();
    if profile.npk.is_some() && !profile.vpk.is_empty() {
        rows.push(("pay privately".to_owned(), format!("<code>names pay {}{NAME_SUFFIX} &lt;amount&gt;</code>", html_escape(name))));
    }
    if let Some(account) = profile.account {
        rows.push(("public account".to_owned(), format!("<code>{}</code>", AccountId::new(account))));
    }
    for entry in &profile.texts {
        if ["display", "bio", "avatar", "banner", "color", "theme", "font"].contains(&entry.key.as_str()) {
            continue;
        }
        let mut value = format!("<code>{}</code>", html_escape(&entry.value));
        // Linked to the viewer's own Storage node only, never a public gateway, and
        // only for a plain CID, so an entry can't make the link point elsewhere.
        // A lez-chunk CID (ChunkTech) is a file in LEZ transactions, not on a Storage node.
        if entry.key == "cid" && lez_chunk_core::decode_cid(entry.value.trim()).is_ok() {
            value.push_str(&format!(
                " <span class=\"note\">a file stored on LEZ: <code>names chunk get {} -o &lt;file&gt;</code>, or open <code>lns://{}</code> in the LNS Browser</span>",
                html_escape(entry.value.trim()),
                html_escape(name)
            ));
        } else if entry.key == "cid" && !entry.value.is_empty() && entry.value.chars().all(|c| c.is_ascii_alphanumeric()) {
            value.push_str(&format!(
                " <a href=\"{}/api/storage/v1/data/{}/network/stream\">open from your Storage node</a>",
                html_escape(storage.trim_end_matches('/')),
                entry.value
            ));
        }
        if entry.key == "logos.account" {
            value.push_str(" <span class=\"note\">confirm with <code>names verify-account</code></span>");
        }
        rows.push((entry.key.clone(), value));
    }
    let rows: String = rows
        .iter()
        .map(|(key, value)| format!("<tr><th>{}</th><td>{value}</td></tr>", html_escape(key)))
        .collect();
    let page_link = if has_page { "<p class=\"more\"><a href=\"/page\">open the name's page</a></p>" } else { "" };
    // Styling entries are checked against fixed forms, so none can inject CSS.
    let accent = text("color")
        .filter(|v| v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or("#3b6fd8");
    let font = match text("font") {
        Some("serif") => "ui-serif,Georgia,serif",
        Some("mono") => "ui-monospace,SFMono-Regular,Menlo,monospace",
        Some("rounded") => "ui-rounded,'SF Pro Rounded',system-ui,sans-serif",
        _ => "system-ui,-apple-system,'Segoe UI',sans-serif",
    };
    let light = "--bg:#f5f5f7;--card:#fff;--text:#1d1d1f;--muted:#6e6e73;--line:#e5e5ea";
    let dark = "--bg:#111;--card:#1c1c1e;--text:#f2f2f7;--muted:#98989f;--line:#2c2c2e";
    let theme = match text("theme") {
        Some("dark") => format!(":root{{{dark}}}"),
        Some("auto") => format!(":root{{{light}}}@media(prefers-color-scheme:dark){{:root{{{dark}}}}}"),
        _ => format!(":root{{{light}}}"),
    };
    format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>{name}{NAME_SUFFIX}</title><style>{theme}:root{{--accent:{accent}}}\
         body{{font:16px/1.5 {font};margin:0;padding:3rem 1rem;color:var(--text);background:var(--bg)}}\
         .card{{max-width:34rem;margin:0 auto;background:var(--card);border-radius:18px;padding:2rem;\
         box-shadow:0 1px 3px rgba(0,0,0,.08);border-top:4px solid var(--accent)}}\
         .avatar{{width:96px;height:96px;border-radius:50%;object-fit:cover;image-rendering:pixelated;\
         border:3px solid var(--accent)}}.banner{{display:block;width:100%;aspect-ratio:3;object-fit:cover;\
         border-radius:12px;margin-bottom:1rem}}h1{{margin:.75rem 0 0;font-size:1.6rem}}\
         .handle{{color:var(--accent);margin:0;font-weight:600}}.bio{{white-space:pre-wrap;margin:1rem 0}}\
         table{{border-collapse:collapse;width:100%;margin-top:1rem}}tr+tr td,tr+tr th{{border-top:1px solid var(--line)}}\
         th{{text-align:left;font-weight:500;color:var(--muted);padding:.6rem 1rem .6rem 0;vertical-align:top;white-space:nowrap}}\
         td{{padding:.6rem 0;word-break:break-all}}code{{font-size:.88em}}a{{color:var(--accent)}}\
         .note{{color:var(--muted);font-size:.85em}}.more{{margin:1.5rem 0 0}}</style>\
         <div class=\"card\">{banner}{avatar}<h1>{}</h1><p class=\"handle\">{name}{NAME_SUFFIX}</p>{bio}<table>{rows}</table>{page_link}</div>",
        html_escape(display),
        name = html_escape(name),
    )
}

fn serve_page(name: &str, page: Option<&PageContent>, card: &str, port: u16, no_browser: bool) -> Result<()> {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))
        .with_context(|| format!("cannot listen on 127.0.0.1:{port}"))?;
    let port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}/");
    println!("{name}{NAME_SUFFIX} is at {url} (only this machine can reach it; Ctrl-C stops it)");
    if !no_browser {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        if std::process::Command::new(opener).arg(&url).spawn().is_err() {
            println!("open {url} in your browser");
        }
    }
    let allowed_hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 64 * 1024 {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => request.extend_from_slice(&buffer[..n]),
            }
        }
        let request = String::from_utf8_lossy(&request);
        let mut lines = request.lines();
        let path = lines.next().and_then(|line| line.split(' ').nth(1)).unwrap_or("");
        // Another site's page can make the browser ask a name that points at
        // 127.0.0.1 (DNS rebinding); answer only requests addressed to this server.
        let host_ok = lines
            .filter_map(|line| line.split_once(':'))
            .any(|(key, value)| key.eq_ignore_ascii_case("host") && allowed_hosts.iter().any(|h| h == value.trim()));
        let (status, content_type, body): (&str, &str, &[u8]) = if !host_ok {
            ("421 Misdirected Request", "text/plain", b"wrong host")
        } else if path == "/page" && page.is_some() {
            let page = page.expect("checked");
            ("200 OK", safe_content_type(&page.content_type), &page.body)
        } else if path == "/" || path == "/profile" {
            ("200 OK", "text/html; charset=utf-8", card.as_bytes())
        } else {
            ("404 Not Found", "text/plain", b"not found")
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Security-Policy: {VIEWER_CSP}\r\n\
             X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
             Cache-Control: no-store\r\nContent-Type: {content_type}\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
    }
    Ok(())
}

/// Rejects any `content_type` containing CR, LF or any control character, falling back to
/// `application/octet-stream` so an untrusted record can never end HTTP headers.
fn safe_content_type(raw: &str) -> &str {
    if raw.is_empty()
        || raw.bytes().any(|b| b < 0x20 || b == 0x7f)
        || raw.chars().any(char::is_control)
    {
        "application/octet-stream"
    } else {
        raw
    }
}

/// Runs `run` with this process's standard output sent nowhere. The LEZ wallet prints
/// its internals when it saves ("Stored persistent accounts at ...") and when it takes
/// in a private account's new state ("Received new acc Account { ... }"), which means
/// nothing to someone using `names` and would spoil JSON printed on stdout.
fn quietly<T>(run: impl FnOnce() -> T) -> T {
    // Under `cargo test`, libtest already captures per-thread stdout; dup2 on the process-global
    // STDOUT_FILENO races with parallel tests and can permanently redirect stdout to /dev/null.
    #[cfg(test)]
    {
        run()
    }
    #[cfg(not(test))]
    {
        use std::io::Write as _;
        use std::os::fd::AsRawFd as _;
        let _ = std::io::stdout().flush();
        let Ok(null) = std::fs::OpenOptions::new().write(true).open("/dev/null") else {
            return run();
        };
        // SAFETY: plain descriptor calls; stdout is put back before this returns.
        let saved = unsafe { libc::dup(libc::STDOUT_FILENO) };
        if saved < 0 || unsafe { libc::dup2(null.as_raw_fd(), libc::STDOUT_FILENO) } < 0 {
            if saved >= 0 {
                unsafe { libc::close(saved) };
            }
            return run();
        }
        let result = run();
        let _ = std::io::stdout().flush();
        unsafe {
            libc::dup2(saved, libc::STDOUT_FILENO);
            libc::close(saved);
        }
        result
    }
}

/// Runs the LEZ wallet's command line with `args`, as its own `wallet` binary would: the
/// hash of the transaction it sent, if it sent one.
async fn run_wallet(args: Vec<String>, overrides: Option<WalletConfigOverrides>) -> Result<Option<HashType>> {
    use clap::{CommandFactory as _, Parser as _};
    use wallet::{
        ExecutionFailureKind, FeeParams,
        cli::{Args, SubcommandReturnValue, execute_continuous_run, execute_subcommand},
    };
    let mut sent = None;

    let Args {
        continuous_run,
        dry_run,
        allow_revert,
        gas_limit,
        max_fee,
        tip,
        fee_headroom,
        fee_payer,
        refund_to,
        command,
    } = Args::parse_from(std::iter::once("names wallet".to_owned()).chain(args));
    let mut overrides = overrides.unwrap_or_default();
    if fee_headroom.is_some() {
        overrides.fee_headroom_blocks = fee_headroom;
    }
    let overrides = Some(overrides);
    write_default_wallet_files()?;
    let config_path = fetch_config_path()?;
    let storage_path = fetch_persistent_storage_path()?;

    if let Some(command) = command {
        // Making an account reads the key tree and saves it: under the wallet's lock, as
        // `names receive-privately` and the module's account_new make theirs, so concurrent
        // runs make different accounts (wallet-account-new-concurrent-same-account).
        let _lock = if makes_account(&command) {
            Some(wallet_lock(&storage_path)?)
        } else {
            None
        };
        let mut wallet = if storage_path.exists() {
            let password = wallet_password(&storage_path)?;
            let rpc = Rpc::for_wallet(&config_path, overrides.as_ref())?;
            WalletCore::new_update_chain_with_client(config_path, storage_path, overrides, &password, rpc)
                .map_err(open_storage_error)?
        } else {
            let rpc = Rpc::for_wallet(&config_path, overrides.as_ref())?;
            let (mut wallet, mnemonic) =
                WalletCore::new_init_storage_with_client(config_path, storage_path, overrides, &new_wallet_password(), rpc)?;
            wallet.start_at_chain_tip().await.ok();
            println!("Created a new wallet. Write down its recovery phrase and keep it safe;");
            println!("it is the only way to get the wallet back:");
            println!();
            println!("  {mnemonic}");
            println!();
            quietly(|| wallet.store_persistent_data())?;
            tighten_wallet_files();
            wallet
        };
        wallet.set_dry_run(dry_run);
        wallet.set_allow_revert(allow_revert);
        wallet.set_fee_params(FeeParams {
            gas_limit,
            max_fee,
            tip,
            headroom_blocks: fee_headroom,
            payer: fee_payer,
            refund_to,
        });
        match execute_subcommand(&mut wallet, command).await {
            // A dry run ends the command on the error channel with its report.
            Err(error) => match error.root_cause().downcast_ref() {
                Some(ExecutionFailureKind::DryRun(report)) => {
                    println!("{report}");
                }
                _ if wallet_gave_up_waiting(&error) => return Err(anyhow!(WALLET_NOT_SEEN_YET)),
                _ => return Err(error),
            },
            Ok(SubcommandReturnValue::TransactionExecuted { tx_hash }) => {
                // Verify the receipt: a transaction included in a block may have reverted on chain,
                // and must never be reported as done.
                if let Ok(Some(receipt)) = wallet::WalletSequencerClient::get_transaction_receipt(wallet.client(), tx_hash).await {
                    let outcome = Outcome::of_receipt(&receipt);
                    if outcome.reverted {
                        if let Some(fee) = outcome.fee {
                            println!("fee paid: {fee}");
                        }
                        let block = sequencer_service_rpc::RpcClient::get_transaction(wallet.client(), tx_hash)
                            .await
                            .ok()
                            .flatten()
                            .map(|(_, block)| block);
                        bail!("{}", reverted_text(tx_hash, block, outcome.fee));
                    }
                }
                sent = Some(tx_hash);
            }
            Ok(_) => {}
        }
    } else if continuous_run {
        let password = wallet_password(&storage_path)?;
        let rpc = Rpc::for_wallet(&config_path, overrides.as_ref())?;
        let mut wallet = WalletCore::new_update_chain_with_client(config_path, storage_path, overrides, &password, rpc)
            .map_err(open_storage_error)?;
        execute_continuous_run(&mut wallet).await?;
    } else {
        let mut help = Args::command().name("names wallet");
        println!("{}", help.render_long_help());
    }
    Ok(sent)
}

/// What `names wallet` says when the LEZ wallet's own wait for a change it sent ends: the
/// change may still land (0.21.20). Its hash is the `Transaction hash is` line above.
pub const WALLET_NOT_SEEN_YET: &str = "not seen yet, still checking: the transaction was sent (its hash is the \"Transaction hash is\" line above) and is in no block yet. It may still land, so don't send it again; check it with `names receipt <hash>`.";

/// Whether `error` is the LEZ wallet giving up its wait for a change it had sent ("Transaction
/// not found in preconfigured amount of blocks"), not a refusal.
fn wallet_gave_up_waiting(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.to_string().contains("not found in preconfigured amount of blocks"))
}

/// Whether `names wallet <command>` makes an account (`account new public|private`).
fn makes_account(command: &wallet::cli::Command) -> bool {
    matches!(command, wallet::cli::Command::Account(wallet::cli::account::AccountSubcommand::New(_)))
}

/// Why an existing wallet may not open: LEZ 0.4.0 cannot read a pre-0.4.0 wallet's file.
const OLD_WALLET: &str = "cannot open the wallet; a wallet from LEZ 0.3 or 0.4.0-rc1 does not load on 0.4.0: move it aside and bring its \
    public accounts back from its recovery phrase with `names wallet restore-keys`";

/// Preserves `WrongPassword` errors as-is instead of misreporting an encrypted v0.4.0
/// wallet as an incompatible older wallet format.
fn open_storage_error(error: anyhow::Error) -> anyhow::Error {
    if error.chain().any(|cause| cause.is::<wallet::storage::WrongPassword>()) {
        error
    } else {
        error.context(OLD_WALLET)
    }
}

/// The password of a new wallet: `LEE_WALLET_PASSWORD` if set, else none, which leaves
/// its storage unencrypted. Nothing prompts, because apps run `names` without a terminal.
fn new_wallet_password() -> String {
    std::env::var(PASSWORD_ENV_VAR).unwrap_or_default()
}

/// Writes the wallet's default config if it is missing. The wallet would make it
/// itself, but announces it on stdout, which would spoil the JSON that lookups print
/// there. A config from LEZ v0.3.0, which listed `sequencers` where v0.3.1 has one
/// `sequencer`, is rewritten in the new form, keeping its first sequencer.
/// Non-secret marker telling a detached background finisher to read its wallet unlock from stdin.
const PASSWORD_STDIN_ENV: &str = "LOGOS_NAMES_PASSWORD_STDIN";

/// Cached wallet password for this process (from terminal prompt, env, or parent stdin pipe).
static WALLET_PASSWORD: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The wallet's password, read once (`read_password` may ask at the terminal): each save
/// opens the stored wallet again to take in what other processes added (`save_wallet`).
fn wallet_password(storage_path: &std::path::Path) -> Result<String> {
    use std::io::IsTerminal as _;
    if let Some(password) = WALLET_PASSWORD.get() {
        return Ok(password.clone());
    }
    if wallet::storage::Storage::is_encrypted(storage_path).unwrap_or(false)
        && std::env::var(PASSWORD_ENV_VAR).map_or(true, |value| value.is_empty())
        && !std::io::stdin().is_terminal()
    {
        if std::env::var_os(PASSWORD_STDIN_ENV).is_some() {
            let mut line = String::new();
            std::io::BufRead::read_line(&mut std::io::stdin().lock(), &mut line)
                .context("reading wallet password from stdin")?;
            let password = line.trim_end_matches(['\r', '\n']).to_owned();
            if !password.is_empty() {
                return Ok(WALLET_PASSWORD.get_or_init(|| password).clone());
            }
        }
        bail!("this wallet is encrypted; set {PASSWORD_ENV_VAR} or run in a terminal to unlock it");
    }
    let password = read_password(storage_path)?.to_string();
    Ok(WALLET_PASSWORD.get_or_init(|| password).clone())
}

/// Holds the wallet's storage for this process alone until dropped: an exclusive lock on
/// `names-wallet.lock` beside it. Every names command that makes an account or saves the
/// wallet takes it, so two never read-modify-write the storage at once.
fn wallet_lock(storage_path: &std::path::Path) -> Result<std::fs::File> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let path = storage_path.with_file_name("names-wallet.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    // SAFETY: a plain flock on a descriptor this function owns.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        bail!("cannot lock {}: {}", path.display(), std::io::Error::last_os_error());
    }
    Ok(file)
}

/// Takes into `wallet` the accounts another process saved since this one read the storage.
/// Each process loads the storage when it starts and saves it whole, and accounts come
/// from a key tree, the next one at the first free place: a long command (a background
/// registration, a move to private) saved its old copy over an account another had
/// made, and that same account was then made again and handed out to three names
/// (concurrent-cli-processes-clobber-wallet-storage-shared-receiving-account). The
/// missing ones are made again here, in the order the tree gives them, which is how they
/// were made. Call it holding `wallet_lock`.
fn take_in_saved_accounts<C: wallet::WalletSequencerClient>(wallet: &mut WalletCore<C>) -> Result<()> {
    let path = wallet.storage_path().clone();
    if !path.exists() {
        return Ok(());
    }
    let (saved, _) = wallet::storage::Storage::from_path(&path, &wallet_password(&path)?)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let saved = saved.key_chain();
    for private in [true, false] {
        let held = |wallet: &WalletCore<C>| -> std::collections::BTreeSet<AccountId> {
            let keys = wallet.storage().key_chain();
            if private { keys.private_account_ids().map(|(id, _)| id).collect() } else { keys.public_account_ids().map(|(id, _)| id).collect() }
        };
        let on_disk: Vec<AccountId> = if private {
            saved.private_account_ids().filter(|(_, at)| at.is_some()).map(|(id, _)| id).collect()
        } else {
            saved.public_account_ids().filter(|(_, at)| at.is_some()).map(|(id, _)| id).collect()
        };
        let mine = held(wallet);
        let missing: std::collections::BTreeSet<AccountId> = on_disk.into_iter().filter(|id| !mine.contains(id)).collect();
        for _ in 0..missing.len() {
            let made = if private { wallet.create_new_account_private(None).0 } else { wallet.create_new_account_public(None).0 };
            if !missing.contains(&made) {
                eprintln!("warning: the wallet's saved accounts were not made in order; {made} was added while taking them in");
                break;
            }
        }
    }
    // Imported public accounts another process saved (`module account-import`): their keys are in
    // no tree, so they can't be made again; a process that loaded before the import and saved after
    // it would erase them. Taken in with their keys. (Imported private accounts: not yet.)
    let mine: std::collections::BTreeSet<AccountId> = wallet.storage().key_chain().public_account_ids().map(|(id, _)| id).collect();
    let imported: Vec<AccountId> = saved.public_account_ids().filter(|(id, at)| at.is_none() && !mine.contains(id)).map(|(id, _)| id).collect();
    for id in imported {
        if let Some(key) = saved.pub_account_secret(id) {
            wallet.storage_mut().key_chain_mut().add_imported_public_account(key.clone());
        }
    }
    Ok(())
}

/// How many blocks behind the wallet has to be for the app to be told how far its catch-up is.
const CATCH_UP_SHOWN: u64 = 100;
/// The most blocks a request asks for then. On the testnet 20 blocks were up to 8.4 MB of the 10 MiB
/// a reply may have, and 50 were refused in 5 of 20 places (2 January 2027).
const CATCH_UP_PIECE: u64 = 20;

/// Tells the Basecamp module how far a long catch-up is (`names-catchup.json` beside the wallet:
/// `{from, at, to}`, read there while it is fresh), until it is dropped.
struct CatchUp {
    file: PathBuf,
    from: u64,
    to: u64,
}

impl CatchUp {
    fn say(&self, at: u64) {
        let _ = std::fs::write(&self.file, serde_json::json!({ "from": self.from, "at": at, "to": self.to }).to_string());
    }
}

impl Drop for CatchUp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// The wallet's lock, taken before the wallet is opened by a command that will catch it up with the
/// chain (`Client::catch_up`). Several of them side by side on a wallet days behind each read all of
/// the chain themselves; this way one does, and the next opens the wallet it saved.
fn catch_up_turn(command: &Command) -> Result<Option<std::fs::File>> {
    let catches_up = matches!(
        command,
        Command::Balance { .. }
            | Command::Token(tokens::TokenCommand::List { .. })
            | Command::Nft(nft::NftCommand::List { .. })
            | Command::Module(
                module::Request::Token(tokens::TokenRequest::Holdings { .. })
                    | module::Request::Nft(nft::NftRequest::Holdings)
                    | module::Request::PrivateCall(_)
            )
    );
    let storage = fetch_persistent_storage_path()?;
    if !catches_up || !storage.exists() {
        return Ok(None);
    }
    let lock = wallet_lock(&storage)?;
    remove_cut_off_saves(&storage);
    Ok(Some(lock))
}

/// Removes what a save that was ended half way left beside the wallet: `storage.json.<random>.tmp`,
/// a copy of the wallet nobody reads. Only old ones: a save takes well under a second.
fn remove_cut_off_saves(storage: &std::path::Path) {
    let (Some(dir), Some(name)) = (storage.parent(), storage.file_name().and_then(|name| name.to_str())) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let middle = file.to_str().and_then(|file| file.strip_prefix(name)?.strip_prefix('.')?.strip_suffix(".tmp"));
        let ours = middle.is_some_and(|middle| !middle.is_empty() && middle.chars().all(|c| c.is_ascii_alphanumeric()));
        let old = || {
            let age = entry.metadata().ok()?.modified().ok()?.elapsed().ok()?;
            Some(age > std::time::Duration::from_secs(10 * 60))
        };
        if ours && old() == Some(true) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Saves `wallet`, keeping the accounts other processes saved meanwhile.
fn save_wallet<C: wallet::WalletSequencerClient>(wallet: &mut WalletCore<C>) -> Result<()> {
    let _lock = wallet_lock(wallet.storage_path())?;
    take_in_saved_accounts(wallet)?;
    quietly(|| wallet.store_persistent_data())
}

/// Makes a new private (or public) account in `wallet` and saves it, after taking in what
/// other processes saved: the next free place in the key tree is then really free.
fn new_account_saved<C: wallet::WalletSequencerClient>(wallet: &mut WalletCore<C>, private: bool) -> Result<AccountId> {
    let _lock = wallet_lock(wallet.storage_path())?;
    take_in_saved_accounts(wallet)?;
    let made = if private { wallet.create_new_account_private(None).0 } else { wallet.create_new_account_public(None).0 };
    quietly(|| wallet.store_persistent_data())?;
    Ok(made)
}

/// Blocks a new wallet asks the sequencer for at a time while it syncs (`seq_block_poll_max_amount`).
/// The wallet's own default, 100, passes the v0.4.1 testnet's 10 MiB reply limit near block 13165
/// ("Response is too big"); a wallet written before 0.21.20 keeps 100, and [`rpc::Rpc`] halves a
/// refused range for it (0.21.20).
pub const NEW_WALLET_BLOCK_BATCH: u64 = 20;

/// The config a new wallet is written with: the wallet's defaults, syncing
/// [`NEW_WALLET_BLOCK_BATCH`] blocks at a time.
fn new_wallet_config() -> Result<serde_json::Value> {
    let mut config = serde_json::to_value(wallet::config::WalletConfig::default())?;
    config["seq_block_poll_max_amount"] = serde_json::json!(NEW_WALLET_BLOCK_BATCH);
    Ok(config)
}

fn write_default_wallet_files() -> Result<()> {
    let config_path = fetch_config_path()?;
    if let Some(home) = config_path.parent() {
        std::fs::create_dir_all(home)
            .with_context(|| format!("failed to create the wallet home {}", home.display()))?;
    }
    tighten_wallet_files();
    let mut config = new_wallet_config()?;
    if config_path.exists() {
        let existing: serde_json::Value = serde_json::from_slice(&std::fs::read(&config_path)?)
            .with_context(|| format!("{} is not JSON", config_path.display()))?;
        let Some(old) = existing.get("sequencers").and_then(|list| list.get(0)) else {
            return Ok(());
        };
        config["sequencer"] = old.clone();
        if let Some(gas_limit) = existing.get("gas_limit") {
            config["gas_limit"] = gas_limit.clone();
        }
    }
    std::fs::write(&config_path, serde_json::to_vec_pretty(&config)?)?;
    tighten_wallet_files();
    Ok(())
}

/// Makes the wallet home readable by its owner alone: the folder 0700, the wallet, its
/// config and `names.json` 0600. Older CLIs left them 0644 in a 0755 folder (SF-4).
fn tighten_wallet_files() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let Ok(storage) = fetch_persistent_storage_path() else { return };
        let Some(home) = storage.parent() else { return };
        let set = |path: &std::path::Path, mode: u32| {
            if let Ok(meta) = std::fs::symlink_metadata(path) {
                // Never through a symlink, and only what is too open.
                if !meta.file_type().is_symlink() && meta.permissions().mode() & 0o077 != 0 {
                    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
                }
            }
        };
        set(home, 0o700);
        for file in [storage.clone(), storage.with_file_name("names.json")] {
            set(&file, 0o600);
        }
        if let Ok(config) = fetch_config_path() {
            set(&config, 0o600);
        }
    }
}

/// Opens the wallet at the wallet home. Without one, makes a new wallet and saves it,
/// or, for a lookup (`save` false), uses an empty one that is never saved or shown,
/// so lookups need no setup and leave nothing behind.
async fn open_wallet(overrides: Option<WalletConfigOverrides>, save: bool, create: bool) -> Result<WalletCore<Rpc>> {
    write_default_wallet_files()?;
    let storage_path = fetch_persistent_storage_path()?;
    let rpc = Rpc::for_wallet(&fetch_config_path()?, overrides.as_ref())?;
    // Only `names setup` makes a wallet: any other command that would then fail left a
    // new wallet behind and its recovery phrase in whatever logged it (SC-4).
    if save && !create && !storage_path.exists() {
        bail!("there is no wallet here yet: run `names setup` first (it makes one and shows its recovery phrase once)");
    }
    if storage_path.exists() {
        let password = wallet_password(&storage_path)?;
        match WalletCore::new_update_chain_with_client(fetch_config_path()?, storage_path.clone(), overrides.clone(), &password, rpc.clone()) {
            Ok(wallet) => return Ok(wallet),
            Err(error) if save => return Err(open_storage_error(error)),
            // Reading the chain signs nothing, so a wallet that won't load (one from
            // LEZ 0.3) mustn't stop it: use a throwaway one, which is never saved.
            Err(_) => {}
        }
    }
    let (mut wallet, mnemonic) =
        WalletCore::new_init_storage_with_client(fetch_config_path()?, storage_path, overrides, &new_wallet_password(), rpc)?;
    if !save {
        return Ok(wallet);
    }
    // A new wallet's keys can't have anything in past blocks, so start syncing from
    // now instead of scanning the whole chain (minutes on the testnet).
    wallet.start_at_chain_tip().await.ok();
    println!("Created a new wallet. Write down its recovery phrase and keep it safe;");
    println!("it is the only way to get the wallet back:");
    println!();
    println!("  {mnemonic}");
    println!();
    quietly(|| wallet.store_persistent_data())?;
    tighten_wallet_files();
    Ok(wallet)
}

/// The sequencer the wallet should use instead of the one in its config: `--rpc` if
/// given, else the network profile's unless `--program` names another registry. With
/// `pin_zone` (the home chain) and a LEZ that signs the zone, the profile's pinned zone is
/// checked against the sequencer's and given to the wallet; unpinned, the wallet asks.
fn sequencer_overrides(cli: &Cli, net: &network::Network, pin_zone: bool) -> Result<Option<WalletConfigOverrides>> {
    // The public testnet sometimes takes a few minutes to include a transaction; the
    // wallet's default wait gives up first and reports a failure that isn't one.
    let mut overrides = WalletConfigOverrides {
        seq_tx_poll_max_blocks: Some(TX_POLL_MAX_BLOCKS),
        ..Default::default()
    };
    let rpc = match (&cli.rpc, &cli.program) {
        (Some(rpc), _) => rpc.as_str(),
        (None, Some(_)) => return Ok(Some(overrides)),
        (None, None) => net.rpc.as_str(),
    };
    let sequencer_addr = rpc.parse().map_err(|_| anyhow!("{rpc} is not a URL"))?;
    overrides.sequencer = Some(SequencerConnectionData { sequencer_addr, basic_auth: None });
    if pin_zone {
        if let Some(zone) = net.checked_zone(rpc)? {
            set_zone(&mut overrides, zone);
        }
    }
    Ok(Some(overrides))
}

/// Has the wallet sign for `zone` (LEZ versions whose signatures cover it).
#[cfg(lez_signs_zone)]
fn set_zone(overrides: &mut WalletConfigOverrides, zone: [u8; 32]) {
    overrides.zone_id = Some(Some(sequencer_service_protocol::ZoneId(zone)));
}
/// This LEZ's signatures cover no zone (`checked_zone` gives none for it).
#[cfg(not(lez_signs_zone))]
fn set_zone(_overrides: &mut WalletConfigOverrides, _zone: [u8; 32]) {}

/// What `names setup` says of the public account before moving `shield` to private, from the
/// read of its balance (`None`: nothing to move, nothing read): nothing when it holds enough,
/// what to send when it doesn't, and an error when the read failed, never "holds 0"
/// (setup-unreachable-says-holds-0: an account holding 86,000,000 was said to hold 0).
fn setup_short<E: std::fmt::Display>(public: AccountId, read: Option<Result<u128, E>>, shield: u128) -> Result<Option<String>> {
    match read {
        None => Ok(None),
        Some(Err(error)) => bail!(
            "the accounts are made, but what Public/{public} holds could not be read ({}), so nothing was moved. Run `names setup` again when the sequencer answers.",
            format!("{error:#}").trim().trim_end_matches('.')
        ),
        Some(Ok(balance)) if balance < shield => Ok(Some(unfunded_setup(public, balance, shield))),
        Some(Ok(_)) => Ok(None),
    }
}

/// What `names setup` says when the public account `public` holds `balance`, less than
/// the `shield` to move (the Basecamp module reads its "holds" and "at least" figures).
fn unfunded_setup(public: AccountId, balance: u128, shield: u128) -> String {
    format!(
        "Public/{public} holds {}; send it at least {} testnet tokens from your LEZ wallet (or with `names bridge`), then run `names setup` again. A name is held by a refundable deposit (`names settings` shows it), so the private account needs at least that. Nothing was moved.",
        chain::grouped(balance),
        chain::grouped(shield)
    )
}

/// How many times `register` sends its reveal before giving up.
const REVEAL_ATTEMPTS: u32 = 4;
/// How many times `names register` tries its commitment when one misses its window (`past_window`).
const COMMIT_ATTEMPTS: u32 = 2;
/// Reads of chain state tried this many times when the connection drops.
const READ_TRIES: u64 = 4;

/// A connection that dropped or never opened: worth asking again. A busy RPC is not one (it
/// has its own pacing and retries), and neither is an answer the chain gave.
fn is_dropped_connection(error: &anyhow::Error) -> bool {
    !rpc::is_busy(error)
        && error.chain().any(|cause| {
            let text = cause.to_string().to_ascii_lowercase();
            ["connection reset", "connection refused", "connection error", "connection closed", "timed out", "sendrequest", "broken pipe"]
                .iter()
                .any(|needle| text.contains(needle))
        })
}

/// How many blocks to wait for a transaction to be included before giving up.
const TX_POLL_MAX_BLOCKS: usize = 60;
/// The least gas limit a registry call is sent with, so a small mis-estimate (the
/// chain changing between the run here and the sequencer's) can't fail it. The
/// whole limit is held from the payer while the call runs (at up to 9 a unit, so
/// 200,000 held 1.8M even for a commit that uses 23,214), and the 1.5x margin
/// already covers drift, so this floor is kept small. Measured on the testnet
/// (2026-10-19): commit 23,214, release 51,322, profile change 65,590, register
/// about 165,000.
const MIN_GAS_LIMIT: u64 = 30_000;

/// The names ported into the LEZ testnet's registry (the module's copy of the public port list).
const PORTED_NAMES: &str = include_str!("../../basecamp-module/rust-lib/data/ported-names.txt");

/// How old the last block may be before a public call waits for the next one (`claim_time`).
const LATE_BLOCK_MS: u64 = 40_000;

/// The gas limit for a call measured at `cycles`: 1.5 x, rounded up, at least
/// [`MIN_GAS_LIMIT`].
fn gas_limit_for(cycles: u64) -> u64 {
    // `LOGOS_NAMES_MIN_GAS` raises the floor by hand (a failed call is billed its whole limit,
    // so keep it small; the 1.5x estimate matched the official testnet on 2026-12-02: commit
    // 28,149, register 283,655 used).
    let floor = std::env::var("LOGOS_NAMES_MIN_GAS").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(MIN_GAS_LIMIT);
    cycles.saturating_add(cycles.div_ceil(2)).max(floor)
}

/// About how many cycles a registry call's public part runs, as measured on the testnet
/// (2026-10-19, see [`MIN_GAS_LIMIT`]): a private change's fee grows with them, so a reveal
/// costs more than a commit (5,811,525 against 5,199,394 on a local chain).
fn call_cycles(instruction: &Instruction) -> u64 {
    match instruction {
        Instruction::Commit { .. } | Instruction::CommitPublic { .. } => COMMIT_CYCLES,
        Instruction::Register { .. } | Instruction::Claim { .. } => REVEAL_CYCLES,
        Instruction::Release { .. } => RELEASE_CYCLES,
        _ => CHANGE_CYCLES,
    }
}

/// What a name's tied NFT adds to a call's cycles when the NFT program runs too (v8: mint on
/// Register/Claim, move on Transfer, burn on Release; the NFT program's steps, about 28,000 gas
/// each as measured for deeds on rc3, and the registry's hop), with room. Used only for a call
/// sent unchecked (no r0vm here).
const NFT_CYCLES: u64 = 150_000;

/// An image id as the bytes a header stores (eight little-endian words).
fn image_bytes(id: lee_core::program::ProgramId) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    for (chunk, word) in bytes.chunks_exact_mut(4).zip(id) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// What a public registration needs in the paying account before its commit: the deposit
/// or fee `fee`, the commit's fee, then the reveal's reserve; the reveal runs the name's NFT too;
/// without the proving tool it is sent at the unchecked limit.
fn registration_need(quote: &sequencer_service_rpc::FeeStateQuote, fee: u128, can_run: bool) -> u128 {
    let limit = |cycles: u64| if can_run { gas_limit_for(cycles) } else { unchecked_limit(cycles) };
    let reveal_cycles = REVEAL_CYCLES + NFT_CYCLES;
    let commit = fees::public(quote, COMMIT_CYCLES, limit(COMMIT_CYCLES), 512).about;
    let reveal = fees::public(quote, reveal_cycles, limit(reveal_cycles), 512).at_most;
    fee.saturating_add(commit).saturating_add(reveal)
}

/// A commitment's cycles (see [`call_cycles`]).
const COMMIT_CYCLES: u64 = 23_214;
/// A reveal's cycles, which registers the name (see [`call_cycles`]).
const REVEAL_CYCLES: u64 = 165_000;
/// A profile change's or a hand-over's cycles (see [`call_cycles`]).
const CHANGE_CYCLES: u64 = 65_590;
/// A release's cycles (see [`call_cycles`]).
const RELEASE_CYCLES: u64 = 51_322;

/// An amount for one line: 1,440,624 as "1.44M", 636,156 as "636,156".
fn short_amount(amount: u128) -> String {
    if amount >= 1_000_000 {
        let hundredths = (amount + 5_000) / 10_000;
        let text = format!("{}.{:02}", hundredths / 100, hundredths % 100);
        format!("{}M", text.trim_end_matches('0').trim_end_matches('.'))
    } else {
        chain::grouped(amount)
    }
}

/// The gas limit a call measured at `cycles` is sent with when it can't be tried here first
/// (`prover::can_run`): twice the measured run, then the usual 1.5x margin (3x in all), for a
/// chain whose state makes it run longer than when it was measured.
fn unchecked_limit(cycles: u64) -> u64 {
    gas_limit_for(cycles.saturating_mul(2))
}

/// The arguments of the background `names register` that finishes a registration: the same
/// name, holder and term, `--public` only when this registration asked for it.
fn finisher_args(name: &str, owner: AccountId, term: u8, public: bool) -> Vec<String> {
    let term = ["30d", "1y", "5y", "permanent"][usize::from(term)];
    let mut args: Vec<String> = ["register", name, "--owner", &owner.to_string(), "--term", term, "--wait"].iter().map(|arg| (*arg).to_owned()).collect();
    if public {
        args.push("--public".to_owned());
    }
    args
}

impl Defaults {
    /// `name` is registered to this wallet. Asked to be public (`public`), it is kept as
    /// asked until it is (`names mine` says "not public yet"); registered without it, no
    /// earlier request for it stays.
    fn registered(&mut self, name: &str, public: bool) {
        if !self.names.iter().any(|known| known == name) {
            self.names.push(name.to_owned());
        }
        if public {
            if !self.then_public.iter().any(|queued| queued == name) {
                self.then_public.push(name.to_owned());
            }
        } else {
            self.then_public.retain(|queued| queued != name);
            self.public_failed.remove(name);
        }
    }

    /// A registration of `name` was refused or failed: a request to make it public goes
    /// with it, unless the name is this wallet's (then it stays for `names make-public`) or
    /// its commitment is kept to resume (then `names register <name>` finishes it as asked,
    /// public-request-lost-when-registration-fails-after-commit).
    fn registration_failed(&mut self, name: &str) {
        if !self.names.iter().any(|known| known == name) && !self.pending.contains_key(name) {
            self.then_public.retain(|queued| queued != name);
            self.public_failed.remove(name);
        }
    }
}

/// Who funds a name's gas when it is made public: its holder if it holds `PUBLIC_GAS_FUND`
/// (`holds`), else the main private account (an anon's own account holds only its deposit).
fn gas_payer(holder: AccountId, holds: u128, main: AccountId) -> AccountId {
    if holds >= board::PUBLIC_GAS_FUND { holder } else { main }
}

impl Client {
    /// The private steps of registering `name` for `owner` (a private account), and of making
    /// it public after (`public`): each at the fee its calls' cycles allow at worst.
    async fn registration_steps(&mut self, name: &str, owner: AccountId, amount: u128, deposit: bool, public: bool) -> Result<Vec<plan::Step<AccountId>>> {
        let kind = if deposit { "deposit" } else { "fee" };
        let mut steps = vec![
            plan::Step {
                what: format!("committing to {name}{NAME_SUFFIX}"),
                acts_for: owner,
                moves_out: 0,
                credits: 0,
                payer: None,
                fee: self.private_fee(gas_limit_for(COMMIT_CYCLES)).await?,
            },
            plan::Step {
                what: format!("registering {name}{NAME_SUFFIX} for a {kind} of {}", plan::grouped(amount)),
                acts_for: owner,
                moves_out: amount,
                credits: 0,
                payer: None,
                fee: self.private_fee(gas_limit_for(REVEAL_CYCLES)).await?,
            },
        ];
        if public {
            let holdings = self.private_holdings().await?;
            let holds = holdings.iter().find(|holding| holding.id == owner).map_or(0, |holding| holding.note.saturating_add(holding.credits.iter().sum()));
            let after: u128 = steps.iter().map(|step| step.fee.at_most.saturating_add(step.moves_out)).sum();
            let main = default_private().unwrap_or(owner);
            steps.extend(self.public_steps(name, owner, gas_payer(owner, holds.saturating_sub(after), main)).await?);
        }
        Ok(steps)
    }
}

/// Execution gas for a public native-token transfer: the native token is a built-in
/// that meters no cycles (only the transaction's bytes are billed, outside this), and
/// the whole limit is reserved from the sender while the transfer runs.
const NATIVE_TRANSFER_GAS_LIMIT: u64 = 1_000;

/// The move to private `names setup` makes when `--shield` isn't given.
const DEFAULT_SHIELD: u128 = 50_000_000;

/// `names setup`: a public and a private account, and, once the public one is funded,
/// some of its tokens moved to the private account so names can be held and paid
/// privately. A `--shield` asked for (`asked`) that
/// the public account can't cover is an error; the default one only says what to do.
async fn setup(client: &mut Client, asked: Option<u128>) -> Result<()> {
    let shield = asked.unwrap_or(DEFAULT_SHIELD);
    let mut defaults = load_defaults();
    let public: AccountId = match defaults.public.as_deref().and_then(|id| id.parse().ok()) {
        Some(id) => id,
        None => new_account_saved(&mut client.wallet, false)?,
    };
    let private: AccountId = match defaults.private.as_deref().and_then(|id| id.parse().ok()) {
        Some(id) => id,
        None => new_account_saved(&mut client.wallet, true)?,
    };
    save_wallet(&mut client.wallet)?;
    defaults.public = Some(public.to_string());
    defaults.private = Some(private.to_string());
    save_defaults(&defaults)?;
    println!("public account   Public/{public}");
    println!("private account  Private/{private}");

    // Accounts only: nothing to read.
    let read = if shield > 0 { Some(client.wallet.get_account_balance(public).await) } else { None };
    if let Some(short) = setup_short(public, read, shield)? {
        // Asked for and not made, it is an error, so a script never takes it for done.
        if asked.is_some() {
            bail!(short);
        }
        println!("{short}");
        return Ok(());
    }
    if shield > 0 {
        // Checked as the wallet will pay it, before any proving: the fee comes from what moves
        // when the private account is empty, or from another private account that holds the
        // reserve (shield-refused-before-proving-though-wallet-would-pay).
        let fee = client.private_fee(0).await?;
        let steps = [plan::Step {
            what: format!("moving {} to Private/{private}", plan::grouped(shield)),
            acts_for: private,
            moves_out: 0,
            credits: shield,
            payer: None,
            fee,
        }];
        let costed = client.plan_private("moving to private", &steps).await?;
        let payer = costed.payers.first().copied().unwrap_or(private);
        // The same line every private change prints, so the job carries its fee (shield-job-fee-about-null).
        println!("{}", fees::estimate_line(&fee, &format!("a move to private, paid inside the proof from Private/{payer}")));
        println!("moving {shield} to the private account; generating the proof (a few minutes)");
        let before = client.private_wealth().await;
        let (hash, _) = NativeTokenTransfer(&client.wallet)
            .transfer(
                AccountIdentity::Public(public),
                AccountIdentity::PrivateOwned(private),
                shield,
                CreditDelivery::Automatic,
            )
            .await
            .map_err(|error| refused_or(error, "the sequencer did not accept the transfer"))?;
        let (_, block_fee) = client.finish_landed(hash).await.unapplied("the transfer")?;
        save_wallet(&mut client.wallet)?;
        let after = client.private_wealth().await;
        println!("{}", private_fee_line(block_fee, private_fee_paid(before.as_ref(), after.as_ref(), shield, 0)));
    }
    println!("ready: `names register <name>` holds a name privately, `names pay <name> <amount>` pays one");
    Ok(())
}

/// Whether `message` is a private fee's refund: the surplus of a proof's fee reserve,
/// which the fee inbox sends back as a credit. Every private change makes a new one, so
/// claiming one only pays a claim's fee to get it back as another
/// (receive-all-refund-credit-pure-loss).
fn is_fee_refund(message: &wallet::PendingMessage) -> bool {
    message.body.from.account_id == system_accounts::fee_inbox_account_id()
}

/// Whether `receive` claims a credit of `credit`: one worth more than a claim costs
/// (`about`), or any with `all`, but never a fee's refund worth less than a claim.
fn worth_claiming(credit: u128, refund: bool, all: bool, about: u128) -> bool {
    credit > about || (all && !refund)
}

/// The credits waiting for `account`, by position: `(position, value)`. A fee's refund is
/// addressed to one of the account's aliases; its recipient is the account itself, which is
/// how the wallet picks the credits a private change sweeps into its payer's fee reserve.
fn credits_to(pending: &[wallet::PendingMessage], account: AccountId) -> Vec<(u64, u128)> {
    pending
        .iter()
        .filter(|message| message.recipient.account_id() == account)
        .map(|message| (u64::from(message.position), message.native_credit().unwrap_or(0)))
        .collect()
}

/// What the private account `id` holds, as the wallet last saw it.
fn private_held<C: wallet::WalletSequencerClient>(wallet: &WalletCore<C>, id: AccountId) -> u128 {
    wallet.get_account_private(id).and_then(|account| account.data.native_balance().ok()).unwrap_or(0)
}

/// Whether the process `pid` still runs.
fn still_running(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists; nothing is sent.
    i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, 0) } == 0)
}

/// What this wallet's private accounts hold together, waiting credits included, and the
/// positions of the waiting credits that are not a fee's refund (`Client::private_wealth`).
struct Wealth {
    total: u128,
    others: std::collections::BTreeSet<u64>,
}

/// The fee a private change paid, from what the wallet's private accounts held before and after
/// it, with what it moved into them (`moved_in`: a move to private) and out of them
/// (`moved_out`: a deposit, a payment). Its payer's swept credits and the refund it sent back
/// stay inside the total, so they need no counting (fee-paid-ignores-swept-refund-credits), nor
/// does it matter which account paid. Unknown when a payment arrived meanwhile, or it doesn't
/// add up (jobs-report-no-fee-paid).
fn private_fee_paid(before: Option<&Wealth>, after: Option<&Wealth>, moved_in: u128, moved_out: u128) -> Option<u128> {
    let (before, after) = (before?, after?);
    if after.others.iter().any(|position| !before.others.contains(position)) {
        return None;
    }
    before.total.checked_add(moved_in)?.checked_sub(moved_out)?.checked_sub(after.total)
}

/// The `fee paid:` line of a private change: its block's fee when it was the block's only
/// charged transaction, else what left the private accounts (`private_fee_paid`).
fn private_fee_line(block_fee: Option<u128>, measured: Option<u128>) -> String {
    match block_fee.or(measured) {
        Some(fee) => format!("fee paid: {fee}"),
        None => "fee paid: unknown".to_owned(),
    }
}

/// A private change's failure, with the wallet's refusal to build one whose payer can't hold
/// the fee reserve said plainly (`plan::build_refusal`): that one never reached the sequencer,
/// so `context` ("the sequencer did not accept …") would be untrue for it.
fn refused_or(error: impl Into<anyhow::Error>, context: &'static str) -> anyhow::Error {
    let error: anyhow::Error = error.into();
    match plan::build_refusal(&format!("{error:#}")) {
        Some(plain) => anyhow!(plain),
        None => error.context(context),
    }
}

/// Most notes one deposit may spend: the node signs at most 32 items per transaction.
const MAX_DEPOSIT_NOTES: usize = 30;

/// The notes a deposit of `amount` spends, at most `most` of them, and what they hold
/// together: whole notes are deposited, so the least that covers it. While no single
/// note covers what is still needed the largest is taken (fewest notes); then the
/// smallest note that covers the rest, an exact one when there is one
/// (cli-bridge-spends-largest-note-not-nearest: 1,000 spent a 1,000,000 note beside an
/// exact 1,000 one). Short of `amount` when the notes can't cover it.
fn pick_notes(mut notes: Vec<(String, u128)>, amount: u128, most: usize) -> (Vec<String>, u128) {
    // Smallest first, ties by ID, so the same notes are picked every time.
    notes.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let (mut picked, mut total) = (Vec::new(), 0_u128);
    while total < amount && picked.len() < most && !notes.is_empty() {
        let needed = amount - total;
        let at = notes.iter().position(|(_, value)| *value >= needed).unwrap_or(notes.len() - 1);
        let (id, value) = notes.remove(at);
        total += value;
        picked.push(id);
    }
    (picked, total)
}

/// Reads a key's notes from the Logos Blockchain node's `/wallet/<key>/balance` reply.
/// Accepts note values encoded either as JSON numbers or as decimal strings (0.19.5, #6).
fn bridge_notes(wallet: &serde_json::Value) -> Option<Vec<(String, u128)>> {
    Some(
        wallet["notes"]
            .as_object()?
            .iter()
            .filter_map(|(id, value)| Some((id.clone(), value.as_u64().map(u128::from).or_else(|| value.as_str()?.parse().ok())?)))
            .collect(),
    )
}

/// Refuses a bridge deposit whose remaining notes outside `total` cannot cover `max_fee`,
/// before `--yes` submits anything (0.19.5, #6).
fn bridge_fee_shortfall(from_key: &str, held: u128, total: u128, max_fee: u64) -> Option<String> {
    let left = held.saturating_sub(total);
    (left < u128::from(max_fee)).then(|| {
        format!(
            "{from_key} keeps {left} outside this deposit, less than the fee of up to {max_fee}; bridge less (at most {}), or add a note to this key first. Nothing was sent.",
            held.saturating_sub(u128::from(max_fee))
        )
    })
}

/// Deposits whole notes of `from_key` into the LEZ channel through the user's own node,
/// crediting `to` (`bridge_destination`): the deposit's metadata is what the sequencer's
/// LEZ decodes (`bridge_metadata`), and it credits the account once the deposit is final.
/// Everything that can be refused is checked before the node is asked for anything.
#[allow(clippy::too_many_arguments)]
async fn bridge(
    rpc: &str,
    overrides: Option<WalletConfigOverrides>,
    node: &str,
    amount: u128,
    to: &str,
    programs: &[AccountId],
    from_key: &str,
    max_fee: u64,
    yes: bool,
) -> Result<()> {
    let node = node.trim_end_matches('/');
    if amount == 0 {
        bail!("Enter an amount above 0.");
    }
    let (to, key) = bridge_destination(to, programs).map_err(|error| anyhow!(error))?;
    let from_key = from_key.trim().to_lowercase();
    if from_key.len() != 64 || hex::decode(&from_key).is_err() {
        bail!("--from-key must be a 64-character hex public key");
    }
    let metadata = bridge_metadata(rpc, overrides, to, key).await?;
    let channel = rpc_call(rpc, "getChannelId", serde_json::json!({}))?;
    let channel = channel
        .as_str()
        .filter(|c| c.len() == 64)
        .ok_or_else(|| anyhow!("the sequencer did not return a channel ID"))?
        .to_owned();

    let wallet: serde_json::Value = serde_json::from_str(
        &ureq::get(&format!("{node}/wallet/{from_key}/balance"))
            .call()
            .with_context(|| format!("cannot reach your Logos Blockchain node at {node}"))?
            .body_mut()
            .read_to_string()?,
    )
    .context("the node's wallet reply is not JSON")?;
    let notes = bridge_notes(&wallet).ok_or_else(|| anyhow!("the node lists no notes for {from_key}"))?;
    let held: u128 = notes.iter().map(|(_, value)| value).sum();
    let (picked, total) = pick_notes(notes, amount, MAX_DEPOSIT_NOTES);
    if total < amount {
        bail!(
            "{} note(s) of {from_key} hold {total}, less than {amount}; one deposit spends at most {MAX_DEPOSIT_NOTES} notes, so bridge in smaller steps",
            picked.len()
        );
    }
    // The fee comes from the key's other notes: said now, not after --yes (0.19.5).
    if let Some(short) = bridge_fee_shortfall(&from_key, held, total, max_fee) {
        bail!(short);
    }
    println!("deposit {total} from {} note(s) of {from_key}", picked.len());
    println!("  into LEZ channel {channel}, credited to Public/{to}");
    println!("  through {node}, fee at most {max_fee}");
    if !yes {
        println!("nothing sent; run again with --yes to deposit (it cannot be undone)");
        return Ok(());
    }
    let note_list = picked.join(",");
    let meta_hex = hex::encode(&metadata);
    let body = serde_json::json!({
        "tip": null,
        "deposit": { "channel_id": channel, "inputs": picked, "metadata": metadata },
        "change_public_key": from_key,
        "funding_public_keys": [from_key],
        "max_tx_fee": max_fee,
    });
    let mut response = ureq::post(&format!("{node}/channel/deposit"))
        .config()
        .http_status_as_error(false)
        .build()
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .with_context(|| format!("cannot reach your Logos Blockchain node at {node}"))?;
    let status = response.status();
    let text = response.body_mut().read_to_string()?;
    if !status.is_success() {
        bail!("the node refused the deposit (HTTP {status}): {text}");
    }
    let reply: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    println!("submitted deposit {}", reply["hash"].as_str().unwrap_or(&text));
    println!("  notes {note_list}");
    println!("  metadata {meta_hex}");
    println!(
        "LEZ credits Public/{to} once the Logos Blockchain block holding it is final, which can take hours; check with `names wallet account get --account-id Public/{to}`"
    );
    Ok(())
}

/// How long a change sent is waited for, at least, before it is said not to be in a block.
const INCLUSION_WAIT_S: u64 = 120;
/// New blocks made without a change sent after which it is said to have been dropped.
const INCLUSION_BLOCKS: u64 = 4;
/// The longest a change sent is waited for, however slowly the chain makes blocks.
const INCLUSION_MAX_WAIT_S: u64 = 600;

/// Whether to stop waiting for a change sent `waited` seconds ago, while the chain made `blocks`
/// new blocks (None: the height could not be read, so only the time counts).
fn inclusion_given_up(waited: u64, blocks: Option<u64>) -> bool {
    waited >= INCLUSION_MAX_WAIT_S || (waited >= INCLUSION_WAIT_S && blocks.is_none_or(|b| b >= INCLUSION_BLOCKS))
}

/// A change sent as `hash` that is in no block yet when the wait for it ended (after `waited`
/// seconds). It may still land: the sequencer keeps a change it hasn't taken (no expiry), and
/// on the v0.4.1 testnet sequencers take turns (deal-room spike S6: landed 3 minutes after the
/// old wait said "not applied"). So it is never called "not applied" or failed, and nothing
/// offers to send it again (0.21.20).
#[derive(Debug, Clone)]
pub struct NotSeenYet {
    pub hash: HashType,
    pub waited: Option<u64>,
    /// The last poll's error, when the poll itself failed.
    pub last_error: Option<String>,
}

/// How [`NotSeenYet`] begins; the Basecamp module looks for it.
pub const NOT_SEEN_YET: &str = "not seen yet, still checking";

impl std::fmt::Display for NotSeenYet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hash = self.hash;
        let after = self.waited.map_or_else(String::new, |s| format!(" after {s} s"));
        write!(
            f,
            "{NOT_SEEN_YET}: {hash} was sent and is in no block yet{after}. It may still land, so don't send it again; check it with `names receipt {hash}`."
        )?;
        if let Some(error) = &self.last_error {
            write!(f, " (The last check said: {error}.)")?;
        }
        Ok(())
    }
}

impl std::error::Error for NotSeenYet {}

/// A change that is in block `block` whose outcome (its receipt, or the block) couldn't be read.
#[derive(Debug, Clone)]
pub struct OutcomeUnread {
    pub hash: HashType,
    pub block: u64,
    pub why: String,
}

impl std::fmt::Display for OutcomeUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let OutcomeUnread { hash, block, why } = self;
        write!(f, "{hash} is in block {block}, but whether it ran couldn't be read yet ({why}); still checking: check it with `names receipt {hash}` before sending it again")
    }
}

impl std::error::Error for OutcomeUnread {}

/// Whether `error` says the change may still have landed: [`NotSeenYet`] or [`OutcomeUnread`].
pub fn may_still_land(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.is::<NotSeenYet>() || cause.is::<OutcomeUnread>())
}

/// `.context("<what> was not applied")` for a change's wait, said only when it is so: a change
/// that may still land ([`may_still_land`]) keeps its own words on top (0.21.20).
pub trait Unapplied<T> {
    fn unapplied(self, what: &str) -> Result<T>;
}

impl<T> Unapplied<T> for Result<T> {
    fn unapplied(self, what: &str) -> Result<T> {
        self.map_err(|error| if may_still_land(&error) { error } else { error.context(format!("{what} was not applied")) })
    }
}

/// Waits for `hash` with `look` (`Ok(Some)`: in a block; `Ok(None)`: not yet; `Err`: the look
/// failed), pausing `pause` between looks, until it is found or [`inclusion_given_up`] says to
/// stop, with `waited` the seconds since it was sent and `height` the chain's height.
async fn wait_for_inclusion<T, L, LF, H, HF>(
    hash: HashType,
    mut look: L,
    mut height: H,
    mut waited: impl FnMut() -> u64,
    pause: std::time::Duration,
) -> Result<T, NotSeenYet>
where
    L: FnMut() -> LF,
    LF: std::future::Future<Output = Result<Option<T>, String>>,
    H: FnMut() -> HF,
    HF: std::future::Future<Output = Option<u64>>,
{
    let first = height().await;
    loop {
        let last_error = match look().await {
            Ok(Some(found)) => return Ok(found),
            Ok(None) => None,
            Err(error) => Some(error),
        };
        let seconds = waited();
        let blocks = match (first, height().await) {
            (Some(first), Some(now)) => Some(now.saturating_sub(first)),
            _ => None,
        };
        if inclusion_given_up(seconds, blocks) {
            return Err(NotSeenYet { hash, waited: Some(seconds), last_error });
        }
        tokio::time::sleep(pause).await;
    }
}

/// Waits for `hash` to be in a block (`getTransaction`, every 5 s): the transaction and its
/// block, or [`NotSeenYet`].
async fn watch_inclusion(wallet: &WalletCore<Rpc>, hash: HashType) -> Result<(LeeTransaction, u64)> {
    let started = std::time::Instant::now();
    let found = wait_for_inclusion(
        hash,
        move || async move {
            match tokio::time::timeout(std::time::Duration::from_secs(30), sequencer_service_rpc::RpcClient::get_transaction(wallet.client(), hash)).await {
                Ok(Ok(found)) => Ok(found),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Ok(None),
            }
        },
        move || async move { wallet.get_last_block_id().await.ok() },
        || started.elapsed().as_secs(),
        std::time::Duration::from_secs(5),
    )
    .await?;
    Ok(found)
}

/// How a change in a block fared: from its receipt (`getTransactionReceipt`: `success` and the
/// fee charged), else from the block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outcome {
    reverted: bool,
    fee: Option<u128>,
}

impl Outcome {
    /// From a receipt: whether it ran, and the fee charged (base fee and tip).
    fn of_receipt(receipt: &common::block::TransactionReceipt) -> Self {
        let charged = receipt.fee.fee_base > 0 || receipt.fee.tip > 0 || receipt.fee.gas_exec > 0 || receipt.fee.gas_stor > 0;
        Self { reverted: !receipt.success, fee: charged.then(|| receipt.fee.fee_base.saturating_add(receipt.fee.tip)) }
    }

    /// The block and fee of a change that ran; a reverted one is an error that says its fee
    /// was charged (and prints `fee paid:`, so what it cost is kept). The wallet's own dry run
    /// may have said it applies (deal-room spike S3).
    fn applied(&self, hash: HashType, block: u64) -> Result<(u64, Option<u128>)> {
        if self.reverted {
            if let Some(fee) = self.fee {
                println!("fee paid: {fee}");
            }
            bail!("{}", reverted_text(hash, Some(block), self.fee));
        }
        Ok((block, self.fee))
    }
}

/// What a change that reverted in `block` (when known) is reported as.
fn reverted_text(hash: HashType, block: Option<u64>, fee: Option<u128>) -> String {
    let fee = fee.map_or_else(|| "its fee".to_owned(), |fee| format!("its fee of {fee}"));
    let block = block.map_or_else(|| "a block".to_owned(), |block| format!("block {block}"));
    format!("{hash} was included in {block} but reverted: it failed on chain or raced with another change; {fee} was charged and nothing else applied")
}

/// The outcome of `hash`, which is in block `block`: its receipt first; the block's own
/// receipts if the sequencer gives none. [`OutcomeUnread`] when neither can be read.
async fn outcome_in(wallet: &WalletCore<Rpc>, hash: HashType, block: u64) -> Result<Outcome> {
    let receipt = wallet::WalletSequencerClient::get_transaction_receipt(wallet.client(), hash).await;
    if let Ok(Some(receipt)) = &receipt {
        return Ok(Outcome::of_receipt(receipt));
    }
    match wallet.get_block(block).await {
        Ok(Some(read)) => match landed_in(&read, &hash) {
            Some(landed) => Ok(Outcome { reverted: landed.reverted, fee: landed.fee }),
            None => Err(OutcomeUnread { hash, block, why: format!("block {block} doesn't hold it") }.into()),
        },
        Ok(None) => Err(OutcomeUnread { hash, block, why: format!("block {block} is missing") }.into()),
        Err(error) => Err(OutcomeUnread { hash, block, why: format!("{error}") }.into()),
    }
}

/// `names receipt <hash>`: whether a change sent is in a block, and how it fared.
async fn print_receipt(rpc: &str, hash: &str) -> Result<()> {
    let bytes = parse_hex32(hash.trim().trim_start_matches("0x")).ok_or_else(|| anyhow!("a transaction hash is 64 hex characters"))?;
    let hash = HashType(bytes);
    let client = Rpc::new(rpc, None)?;
    let receipt = wallet::WalletSequencerClient::get_transaction_receipt(&client, hash).await?;
    let block = match &receipt {
        Some(_) => sequencer_service_rpc::RpcClient::get_transaction(&client, hash).await.ok().flatten().map(|(_, block)| block),
        None => None,
    };
    println!("{}", receipt_line(hash, receipt.as_ref(), block));
    Ok(())
}

/// [`print_receipt`]'s line for a receipt (None: in no block yet) and the block, if known.
fn receipt_line(hash: HashType, receipt: Option<&common::block::TransactionReceipt>, block: Option<u64>) -> String {
    let at = block.map_or_else(String::new, |block| format!(" in block {block}"));
    match receipt.map(Outcome::of_receipt) {
        None => format!("{NOT_SEEN_YET}: {hash} is in no block yet. A change the sequencer took can still land later; don't send it again yet."),
        Some(Outcome { reverted: false, fee }) => {
            format!("applied: {hash} ran{at}{}", fee.map_or_else(String::new, |fee| format!("; fee paid: {fee}")))
        }
        Some(Outcome { reverted: true, fee }) => format!("reverted: {}", reverted_text(hash, block, fee)),
    }
}

/// Why a change sent as `hash` is not in a block, after `waited` seconds (or when the
/// wallet gave up): [`NotSeenYet`]'s words. Kept for the callers that wait on their own.
fn not_included(hash: HashType, waited: Option<u64>) -> String {
    NotSeenYet { hash, waited, last_error: None }.to_string()
}

/// `names wallet` arguments with every `--amount` read as every other amount is
/// (`tokens::parse_amount`) and written plainly: `1,000` is sent as 1000; 0, `-5` and
/// `1,5` are refused before anything is sent (wallet-auth-transfer-send-amount-not-unified:
/// `--amount 0` posted a transfer that moved nothing and still paid its fee).
fn wallet_amounts(mut args: Vec<String>) -> Result<Vec<String>, String> {
    let mut at = 0;
    while at < args.len() {
        if args[at] == "--" {
            break;
        }
        if let Some(value) = args[at].strip_prefix("--amount=") {
            args[at] = format!("--amount={}", tokens::parse_amount(value)?);
        } else if args[at] == "--amount" {
            if let Some(value) = args.get(at + 1) {
                args[at + 1] = tokens::parse_amount(value)?.to_string();
                at += 1;
            }
        }
        at += 1;
    }
    Ok(args)
}

/// Rewrites `names wallet auth-transfer send --to lezpay:<id>+<key>` to
/// `--to-initial-key=<key>` alone (never also `--to`, which LEZ v0.4.1 refuses),
/// rejecting any key/account mismatch.
/// When `--to` is a bare `Public/<id>` without `--to-initial-key` or `--to-pk`,
/// returns `Some(id)` so the caller can refuse unseen accounts before simulation.
fn prepare_wallet_transfer_args(mut args: Vec<String>) -> Result<(Vec<String>, Option<String>), String> {
    if !args.windows(2).any(|pair| pair[0] == "auth-transfer" && pair[1] == "send") {
        return Ok((args, None));
    }
    let mut existing_initial_key: Option<String> = None;
    let mut has_to_pk = false;
    let mut to_slot: Option<(usize, bool, String)> = None;
    let mut at = 0;
    while at < args.len() {
        if args[at] == "--" {
            break;
        }
        if let Some(value) = args[at].strip_prefix("--to-initial-key=") {
            existing_initial_key = Some(value.to_owned());
        } else if args[at] == "--to-initial-key" {
            if let Some(value) = args.get(at + 1) {
                existing_initial_key = Some(value.clone());
                at += 1;
            }
        } else if args[at] == "--to-pk" || args[at].starts_with("--to-pk=") {
            has_to_pk = true;
            if args[at] == "--to-pk" && at + 1 < args.len() {
                at += 1;
            }
        } else if let Some(value) = args[at].strip_prefix("--to=") {
            to_slot = Some((at, true, value.to_owned()));
        } else if args[at] == "--to" {
            if let Some(value) = args.get(at + 1) {
                to_slot = Some((at + 1, false, value.clone()));
                at += 1;
            }
        }
        at += 1;
    }
    let Some((slot, inline, raw_to)) = to_slot else {
        return Ok((args, None));
    };
    let trimmed = raw_to.trim();
    let key_recipient = if trimmed.starts_with(pay_address::PREFIX) {
        Some(pay_address::parse(trimmed)?)
    } else if trimmed.len() == 66 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(pay_address::parse_initial_key(trimmed)?)
    } else {
        None
    };
    if let Some(parsed) = key_recipient {
        let key_hex = parsed.initial_key_hex();
        if let Some(given) = existing_initial_key {
            if given.trim().to_ascii_lowercase() != key_hex {
                return Err("initial key in --to does not match --to-initial-key".to_owned());
            }
            // The --to goes: LEZ v0.4.1 refuses --to with --to-initial-key.
            if inline {
                args.remove(slot);
            } else {
                args.drain(slot - 1..=slot);
            }
            return Ok((args, None));
        }
        // LEZ v0.4.1 refuses --to with --to-initial-key: rewrite to --to-initial-key alone
        // (the wallet derives the account from it).
        if inline {
            args[slot] = format!("--to-initial-key={key_hex}");
        } else {
            args[slot - 1] = "--to-initial-key".to_owned();
            args[slot] = key_hex;
        }
        return Ok((args, None));
    }
    if existing_initial_key.is_none() && !has_to_pk && trimmed.starts_with("Public/") {
        if let pay_address::Recipient::PublicAccount(id) = pay_address::parse_recipient(trimmed)? {
            return Ok((args, Some(pay_address::encode_base58_32(&id))));
        }
    }
    Ok((args, None))
}

/// Whether the chain at `rpc` has seen the public account `id` (base58), via `getAccountView`.
fn account_seen_at(rpc: &str, id: &str) -> Option<bool> {
    let params = serde_json::json!([{ "account_id": id, "program_account_id": "11111111111111111111111111111111" }]);
    let result = rpc_call(rpc, "getAccountView", params).ok()?;
    Some(!result.is_null())
}

/// Whether the local wallet owns `target` as a public account (without prompting for a password).
fn wallet_owns_public(target: AccountId) -> bool {
    let Ok(path) = fetch_persistent_storage_path() else { return false };
    if !path.exists() {
        return false;
    }
    let encrypted = wallet::storage::Storage::is_encrypted(&path).unwrap_or(true);
    let password = if encrypted {
        match std::env::var(PASSWORD_ENV_VAR) {
            Ok(p) if !p.is_empty() => p,
            _ => return false,
        }
    } else {
        String::new()
    };
    wallet::storage::Storage::from_path(&path, &password)
        .ok()
        .is_some_and(|(saved, _)| saved.key_chain().public_account_ids().any(|(id, _)| id == target))
}

/// `wallet auth-transfer send`'s arguments: the recipient named one way only
/// (`pay_address::transfer_recipient_args`; `key_hex` only for an account the chain hasn't seen).
fn transfer_args(from_arg: &str, to: &AccountId, key_hex: Option<&str>, amount: u128) -> Vec<String> {
    let mut args = vec!["auth-transfer".to_owned(), "send".to_owned(), format!("--from={from_arg}")];
    args.extend(pay_address::transfer_recipient_args(&to.to_string(), key_hex));
    args.push(format!("--amount={amount}"));
    args
}

/// Sends a native transfer to `Public/<to>` via `wallet auth-transfer send`, passing
/// `--to-initial-key` INSTEAD of `--to` when `key_hex` is supplied (an unseen LEZ v0.4.1 account).
async fn send_public_via_wallet(
    from_arg: String,
    to: AccountId,
    key_hex: Option<String>,
    amount: u128,
    overrides: Option<WalletConfigOverrides>,
) -> Result<()> {
    let mut overrides = overrides.unwrap_or_default();
    if overrides.gas_limit.is_none() {
        overrides.gas_limit = Some(NATIVE_TRANSFER_GAS_LIMIT);
    }
    let args = transfer_args(&from_arg, &to, key_hex.as_deref(), amount);
    run_wallet(args, Some(overrides)).await?;
    Ok(())
}

/// The public payer and the amount of `wallet auth-transfer send --from=Public/<id>
/// --to=… --amount=N` (either flag form), when it pays another account.
fn native_send_parts(args: &[String]) -> Option<(String, u128)> {
    if !args.windows(2).any(|pair| pair[0] == "auth-transfer" && pair[1] == "send") {
        return None;
    }
    let value = |flag: &str| -> Option<String> {
        let long = format!("--{flag}");
        args.iter().enumerate().find_map(|(at, arg)| match arg.strip_prefix(&format!("{long}=")) {
            Some(value) => Some(value.to_owned()),
            None if *arg == long => args.get(at + 1).cloned(),
            None => None,
        })
    };
    let from = value("from")?.strip_prefix("Public/")?.to_owned();
    if value("to").is_some_and(|to| to.strip_prefix("Public/").unwrap_or(&to) == from) {
        return None;
    }
    Some((from, value("amount")?.parse().ok()?))
}

/// `program`'s state in a LEZ 0.3 sequencer's `getAccountView` reply, which lists every
/// program's bytes under `shards`; empty when the account has none of it. `None` when the
/// reply isn't a 0.3 one, so a reply that can't be read is never taken for an empty account.
fn lez03_actor_state(reply: &serde_json::Value, program: &str) -> Option<Vec<u8>> {
    let shards = reply["data"]["shards"].as_object()?;
    match shards.get(program) {
        None => Some(Vec::new()),
        Some(state) => state.as_array()?.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect(),
    }
}

/// A name record as this build reads it: v5/v6/v7 records are upgraded to v8 defaults.
fn lez03_record(bytes: Vec<u8>) -> Vec<u8> {
    v8::upgrade_record_bytes(bytes)
}

/// The settings as this build reads them: v5/v6/v7 settings are upgraded to v8 defaults.
fn lez03_settings(bytes: Vec<u8>) -> Vec<u8> {
    v8::upgrade_settings_bytes(bytes)
}

/// A native balance from a sequencer's `getAccountView` result (16 little-endian bytes
/// under the native program; null or none is 0).
fn native_balance_of(result: &serde_json::Value) -> Option<u128> {
    let native = "11111111111111111111111111111111";
    let state = &result["data"]["actor_states"][native];
    if result.is_null() || state.is_null() {
        return Some(0);
    }
    let bytes: Vec<u8> = state.as_array()?.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect::<Option<_>>()?;
    Some(u128::from_le_bytes(bytes.try_into().ok()?))
}

/// What the public account `id` (base58) holds, read from the sequencer at `rpc`.
fn public_balance_at(rpc: &str, id: &str) -> Option<u128> {
    let params = serde_json::json!([{ "account_id": id, "program_account_id": "11111111111111111111111111111111" }]);
    native_balance_of(&rpc_call(rpc, "getAccountView", params).ok()?)
}

/// A public send's fee line: what left the payer besides `amount`, only when no other
/// transaction (`others`) touched the payer between the reads; else unknown, never a
/// smaller figure.
fn send_fee_line(before: u128, after: Option<u128>, amount: u128, others: Option<usize>) -> String {
    match (others, after) {
        (Some(0), Some(after)) => fees::paid_line(before, after, amount),
        _ => None,
    }
    .unwrap_or_else(|| "fee paid: unknown".to_owned())
}

/// The sequencer's last block, or `None` when it can't be read.
async fn last_block_at(rpc: &str) -> Option<u64> {
    let client = Rpc::new(rpc, None).ok()?;
    sequencer_service_rpc::RpcClient::get_last_block_id(&client).await.ok()
}

/// Most blocks `transactions_touching` reads; past this the count is not known.
const MAX_BLOCKS_SCANNED: u64 = 300;

/// Reads blocks `after + 1 ..= last`: how many of their transactions touch the public
/// account `id` (base58), signing for it, crediting it or naming it, and how the
/// transaction `sent` fared in the block that holds it. `None` when a block can't be read.
async fn scan_blocks(rpc: &str, id: &str, sent: Option<&HashType>, after: u64, last: u64) -> Option<(usize, Option<Landed>)> {
    let account: AccountId = id.parse().ok()?;
    if last.saturating_sub(after) > MAX_BLOCKS_SCANNED {
        return None;
    }
    let client = Rpc::new(rpc, None).ok()?;
    let mut count = 0;
    let mut landed = None;
    for block_id in after.saturating_add(1)..=last {
        let block = sequencer_service_rpc::RpcClient::get_block(&client, block_id).await.ok()??;
        count += block.body.transactions.iter().filter(|tx| touches(tx, &account)).count();
        if let (None, Some(sent)) = (&landed, sent) {
            landed = landed_in(&block, sent);
        }
    }
    Some((count, landed))
}

/// How a sent transaction fared in its block.
#[derive(Debug, PartialEq, Eq)]
struct Landed {
    /// Its action reverted: it moved nothing and still paid its fee.
    reverted: bool,
    /// What it paid, when it can be told from the block alone.
    fee: Option<u128>,
}

/// The transaction `sent` in `block`, if the block holds it. In LEZ v0.4.0 each user
/// transaction has a parallel [`common::block::TransactionReceipt`] giving its exact outcome
/// and fee; if a block carries no receipt at `position`, fall back to the trailing fee
/// transaction's summary.
fn landed_in(block: &common::block::Block, sent: &HashType) -> Option<Landed> {
    let transactions = &block.body.transactions;
    let position = transactions.iter().position(|tx| tx.hash() == *sent)?;
    if let Some(receipt) = block.body.receipts.get(position) {
        let charged = receipt.fee.fee_base > 0
            || receipt.fee.tip > 0
            || receipt.fee.gas_exec > 0
            || receipt.fee.gas_stor > 0;
        return Some(Landed {
            reverted: !receipt.success,
            fee: charged.then(|| receipt.fee.fee_base.saturating_add(receipt.fee.tip)),
        });
    }
    let users = transactions.len().checked_sub(2)?;
    let charged: Vec<bool> = transactions[..users]
        .iter()
        .map(|tx| match tx {
            LeeTransaction::PrivacyPreserving(_) => true,
            LeeTransaction::Public(tx) => tx.message().fee.is_some(),
        })
        .collect();
    let summary = match transactions.get(users) {
        Some(LeeTransaction::Public(fee_tx)) => match borsh::from_slice::<fee_core::Message>(&fee_tx.message().execution.root.message) {
            Ok(fee_core::Message::Distribute { summary, .. }) => Some(BlockFees {
                gas_used_exec: summary.gas_used_exec,
                gas_used_stor: summary.gas_used_stor,
                revenue_base: summary.revenue_base,
                revenue_tip: summary.revenue_tip,
            }),
            _ => None,
        },
        _ => None,
    };
    // A public transaction's storage gas is its serialized size, as the chain prices it.
    let own = match &transactions[position] {
        LeeTransaction::Public(tx) => tx
            .message()
            .fee
            .and_then(|fee| Some((u64::try_from(borsh::to_vec(&transactions[position]).ok()?.len()).ok()?, u128::from(fee.tip)))),
        LeeTransaction::PrivacyPreserving(_) => None,
    };
    let reverted: Vec<u64> = block
        .body
        .receipts
        .iter()
        .enumerate()
        .filter_map(|(i, receipt)| (!receipt.success).then(|| u64::try_from(i).ok()).flatten())
        .collect();
    Some(landing(position, &charged, &reverted, summary, own))
}

/// A block's fee summary: the gas its charged transactions used and what they paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlockFees {
    gas_used_exec: u64,
    gas_used_stor: u64,
    revenue_base: u128,
    revenue_tip: u128,
}

/// `landed_in` on what it read: the transaction at `position` among a block's user
/// transactions (`charged`, whether each pays a fee), the block's reverted positions, its
/// fee summary and, for a public transaction, its own storage gas and tip. Its fee is the
/// summary's whole revenue when it is the block's sole charged transaction; beside others,
/// when no transaction in the block used execution gas (native transfers), the block's
/// storage base fee is the revenue over the storage gas, and its fee is its own share.
fn landing(position: usize, charged: &[bool], reverted: &[u64], summary: Option<BlockFees>, own: Option<(u64, u128)>) -> Landed {
    let alone = charged.get(position) == Some(&true) && charged.iter().filter(|charged| **charged).count() == 1;
    let fee = summary.and_then(|summary| {
        if alone {
            return summary.revenue_base.checked_add(summary.revenue_tip);
        }
        let (bytes, tip) = own.filter(|_| charged.get(position) == Some(&true))?;
        let stor = u128::from(summary.gas_used_stor);
        if summary.gas_used_exec != 0 || stor == 0 || summary.revenue_base % stor != 0 {
            return None;
        }
        (summary.revenue_base / stor).checked_mul(u128::from(bytes))?.checked_add(tip)
    });
    Landed { reverted: u64::try_from(position).is_ok_and(|position| reverted.contains(&position)), fee }
}

/// Why a public send of `amount` from `from` (holding `balance`) is refused before it is
/// sent: more than it holds, or too little left beside it for the fee reserve (up to
/// `reserve`), which leaves the payer before the transfer runs.
fn send_shortfall(from: &str, balance: u128, amount: u128, reserve: u128) -> Option<String> {
    let shown = chain::grouped;
    if balance < amount {
        return Some(format!("Public/{from} holds {}, less than {}. Nothing was sent.", shown(balance), shown(amount)));
    }
    (balance < amount.saturating_add(reserve)).then(|| {
        format!(
            "Public/{from} holds {}; sending {} also needs up to {} held for the fee while it runs. Send a little less. Nothing was sent.",
            shown(balance),
            shown(amount),
            shown(reserve)
        )
    })
}

/// The failure of a public send that was included but reverted.
fn reverted_send(amount: u128, fee: Option<u128>) -> String {
    let fee = fee.map_or_else(|| "its fee".to_owned(), |fee| format!("its fee of {fee}"));
    format!("nothing was sent: the transfer of {amount} was included in a block but did not run, since the payer could not hold it and the fee together; {fee} was still taken")
}

/// The chain's fee market, or `None` when it can't be read.
async fn fee_quote_at(rpc: &str) -> Option<sequencer_service_rpc::FeeStateQuote> {
    let client = Rpc::new(rpc, None).ok()?;
    sequencer_service_rpc::RpcClient::get_fee_state(&client).await.ok()
}

/// Whether `tx` touches the public account `account`.
fn touches(tx: &LeeTransaction, account: &AccountId) -> bool {
    match tx {
        LeeTransaction::Public(tx) => tx.affected_public_account_ids().contains(account),
        LeeTransaction::PrivacyPreserving(tx) => tx.affected_public_account_ids().contains(account),
    }
}

/// Whether `command` can run on a zone other than home: the ones about the wallet, its
/// tokens and the blockchain node can; the ones about names can't, since names are kept on
/// home (`zone::Applied::names_elsewhere`).
fn runs_off_home(command: &Command) -> bool {
    match command {
        Command::Setup { .. }
        | Command::Balance { .. }
        | Command::Receive { .. }
        | Command::Wallet { .. }
        | Command::Receipt { .. }
        | Command::Bridge { .. }
        | Command::Token(_)
        | Command::Swap(_)
        | Command::Wrap(_)
        | Command::Unwrap(_)
        | Command::Chunk(_)
        | Command::Module(_)
        | Command::Zone(_)
        | Command::Man { .. }
        | Command::ClaimsRoot { .. }
        | Command::AccountLogEntry { .. }
        | Command::Address { .. } => true,
        Command::Pay {
            name: pay_address::Recipient::InitialKey(_)
                | pay_address::Recipient::PayAddress(_)
                | pay_address::Recipient::PublicAccount(_),
            ..
        } => true,
        Command::Chain(command) => command.name().is_none(),
        _ => false,
    }
}

fn rpc_call(rpc: &str, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
    let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let reply: serde_json::Value = serde_json::from_str(&rpc::post(rpc, &body)?)
        .with_context(|| format!("the sequencer at {rpc} did not answer in JSON"))?;
    if let Some(error) = reply.get("error") {
        bail!("{method}: {error}");
    }
    Ok(reply["result"].clone())
}

#[tokio::main]
async fn main() -> Result<()> {
    // A refusal for going too fast ends `names` with the one plain line the wallet shows.
    run().await.map_err(rpc::plain_when_busy).map_err(old_wallet_hint)
}

/// A wallet folder written by another LEZ version (LEZ v0.4.1 changed how public keys are
/// stored, so older storage says "missing field `secret`", and a newer one read by an older
/// names "`sk`"): said plainly, with the way out, above the wallet's own error (2026-12-10: a
/// tester's 0.3-era ~/.lee/wallet stopped every command with only the serde error).
fn old_wallet_hint(error: anyhow::Error) -> anyhow::Error {
    let whole = format!("{error:#}");
    if !(whole.contains("Failed to parse storage") && whole.contains("missing field")) {
        return error;
    }
    let dir = std::env::var("LEE_WALLET_HOME_DIR").ok().filter(|dir| !dir.is_empty()).unwrap_or_else(|| "~/.lee/wallet".to_owned());
    error.context(format!(
        "The wallet in {dir} was made by a different LEZ version than this names (LEZ {}), so it can't be read. \
         Keep it (it still holds that version's keys) and give this one a new folder: \
         export LEE_WALLET_HOME_DIR=~/.lee/wallet-041, then names setup.",
        env!("NAMES_LEZ_TAG")
    ))
}

async fn run() -> Result<()> {
    // Where programs run and proofs are made: the r0vm the installer puts next to `names`
    // unless RISC0_SERVER_PATH names another, or in-process in a local-prove build (`prover`).
    let waited_for_by = parent::named();
    prover::start();
    let mut cli = Cli::parse();
    if let Some(parent) = waited_for_by {
        parent::watch(parent, &cli.command);
    }
    if let Command::Man { dir } = &cli.command {
        return write_man_pages(dir);
    }
    if let Command::ProverStatus = &cli.command {
        let mut status = prover::status();
        status["unchecked_gas_limit"] = serde_json::json!({
            "commit": unchecked_limit(COMMIT_CYCLES).to_string(),
            "register": unchecked_limit(REVEAL_CYCLES + NFT_CYCLES).to_string(),
            "release": unchecked_limit(RELEASE_CYCLES + NFT_CYCLES).to_string(),
            "change": unchecked_limit(CHANGE_CYCLES).to_string(),
        });
        status["unchecked_max_fee"] = serde_json::json!({
            "commit": max_fee_for(unchecked_limit(COMMIT_CYCLES)).to_string(),
            "register": max_fee_for(unchecked_limit(REVEAL_CYCLES + NFT_CYCLES)).to_string(),
            "release": max_fee_for(unchecked_limit(RELEASE_CYCLES + NFT_CYCLES)).to_string(),
            "change": max_fee_for(unchecked_limit(CHANGE_CYCLES)).to_string(),
        });
        println!("{status}");
        return Ok(());
    }
    // The network: its sequencer, LEZ version, pinned zone and registry (networks/*.json).
    let net = network::Network::load(cli.network.as_deref())?;
    if let Command::Zone(command) = &cli.command {
        let home_wallet = fetch_persistent_storage_path().ok().and_then(|storage| storage.parent().map(std::path::Path::to_owned));
        return zone::run(command, &net.rpc, home_wallet.as_deref());
    }
    // The zone this command runs on (`names zone`): its sequencer, and for an added zone its
    // own wallet folder. `--rpc` names a sequencer directly and sets the zones aside.
    let on_zone = match zone::config_dir() {
        Ok(dir) => zone::applied(&dir, &net.rpc, cli.rpc.is_some(), cli.zone.as_deref())?,
        Err(nowhere) if cli.zone.is_some() => return Err(nowhere),
        Err(_) => None,
    };
    // The profile pins the home chain's zone; an added zone is another chain.
    let on_home = on_zone.as_ref().is_none_or(|zone| zone.home);
    if let Some(on_zone) = on_zone {
        if !on_zone.home {
            if !runs_off_home(&cli.command) {
                bail!(on_zone.names_elsewhere());
            }
            if let Some(wallet) = on_zone.wallet_ready()? {
                // SAFETY: set as `names` starts, before the wallet is opened or anything
                // else reads the environment (as `prover::start` sets its own above).
                unsafe { std::env::set_var("LEE_WALLET_HOME_DIR", wallet) };
            }
            // Said on every command that runs away from home, apart from its own output.
            eprintln!("zone: {} ({})", on_zone.name, on_zone.sequencer.as_deref().unwrap_or_default());
        }
        if let Some(sequencer) = on_zone.sequencer {
            cli.rpc = Some(sequencer);
        }
    }
    let pay_rpc = cli.rpc.clone().unwrap_or_else(|| net.rpc.clone());
    let pay_overrides = if matches!(cli.command, Command::Pay { .. }) {
        sequencer_overrides(&cli, &net, on_home)?
    } else {
        None
    };
    let overrides = sequencer_overrides(&cli, &net, on_home)?;
    // A public Send takes its account's turn for the whole command (0.21.16, `turn`): an upload
    // from the same account pauses at its next batch, and the Send goes then.
    let _turn = match &cli.command {
        Command::Wallet { args } => turn::wallet_send_from(args).map(|from| turn::take_now(&from)).transpose()?,
        Command::Pay { from: Some(from), .. } => Some(turn::take_now(&from.to_string())?),
        _ => None,
    };
    match cli.command {
        Command::Wallet { args } => {
            // Every --amount is read as every other amount, before anything is sent.
            let args = wallet_amounts(args).map_err(|problem| anyhow!(problem))?;
            // Rewrite lezpay:<id>+<key> to --to-initial-key=<key> alone, and
            // refuse bare unseen Public/<id> before simulation with the plain message.
            let (args, bare_public_to) = prepare_wallet_transfer_args(args).map_err(|problem| anyhow!(problem))?;
            if let Some(to_id) = bare_public_to {
                let own = to_id.parse::<AccountId>().ok().is_some_and(wallet_owns_public);
                if !own && account_seen_at(&pay_rpc, &to_id) == Some(false) {
                    bail!("{}", pay_address::UNSEEN_ACCOUNT_MSG);
                }
            }
            // Native-token transfers meter no execution gas, and the whole limit is
            // reserved while one runs, so keep the limit tiny for them.
            let mut overrides = overrides.unwrap_or_default();
            if args.iter().any(|arg| arg == "auth-transfer") && overrides.gas_limit.is_none() {
                overrides.gas_limit = Some(NATIVE_TRANSFER_GAS_LIMIT);
            }
            // A public send says what it paid, as the names commands do: the wallet prints
            // no fee, and LEZ 0.4 keeps no receipt of one (jobs-report-no-fee-paid).
            let paying = Some(pay_rpc.clone()).zip(native_send_parts(&args)); // the network's own when no --rpc (0.19.5, #3)
            // The blocks the send can land in, read around the balance reads: any other
            // transaction there that touches the payer (money coming in) makes the balance
            // difference no measure of the fee (send-fee-measured-from-balance-absorbs-concurrent-credit).
            let first_block = match &paying {
                Some((rpc, _)) => last_block_at(rpc).await,
                None => None,
            };
            let before = paying.as_ref().and_then(|(rpc, (from, _))| public_balance_at(rpc, from));
            // The fee reserve leaves the payer before the transfer runs: a payer that can't
            // hold both has its transfer revert and still pays the fee, so it is refused here
            // (full-balance-public-send-done-nothing-moved).
            if let (Some((rpc, (from, amount))), Some(before)) = (&paying, before) {
                let limit = overrides.gas_limit.unwrap_or(NATIVE_TRANSFER_GAS_LIMIT);
                if let Some(quote) = fee_quote_at(rpc).await {
                    if let Some(short) = send_shortfall(from, before, *amount, fees::native_public(&quote, limit).at_most) {
                        bail!(short);
                    }
                }
            }
            let sent = run_wallet(args, Some(overrides)).await;
            if let (Ok(hash), Some((rpc, (from, amount))), Some(before)) = (&sent, &paying, before) {
                let after = public_balance_at(rpc, from);
                let scan = match (first_block, last_block_at(rpc).await) {
                    (Some(first), Some(last)) => scan_blocks(rpc, from, hash.as_ref(), first, last).await,
                    _ => None,
                };
                let others = scan.as_ref().map(|(count, _)| count.saturating_sub(1));
                let landed = scan.and_then(|(_, landed)| landed);
                // The block's own fee summary is the fee when the send is the block's only
                // charged transaction: money arriving meanwhile doesn't change it
                // (send-fee-measured-from-balance-absorbs-concurrent-credit).
                match landed.as_ref().and_then(|landed| landed.fee) {
                    Some(fee) => println!("fee paid: {fee}"),
                    None => println!("{}", send_fee_line(before, after, *amount, others)),
                }
                if let Some(landed) = landed.filter(|landed| landed.reverted) {
                    bail!(reverted_send(*amount, landed.fee));
                }
            }
            return sent.map(|_| ());
        }
        Command::Receipt { hash } => {
            let rpc = cli.rpc.as_deref().unwrap_or(&net.rpc);
            return print_receipt(rpc, &hash).await;
        }
        Command::Bridge { amount, to, from_key, node, max_fee, yes } => {
            let rpc = cli.rpc.as_deref().unwrap_or(&net.rpc);
            return bridge(rpc, overrides, &node, amount, &to, &bridge_sinks(&net, cli.program, cli.token_program), &from_key, max_fee, yes).await;
        }
        Command::Chunk(command) => {
            let rpc = cli.rpc.as_deref().unwrap_or(&net.rpc);
            return chunk::run(command, rpc, &net, overrides).await;
        }
        // Only a name target needs the registry; everything else is between you and your node.
        Command::Chain(command) if command.name().is_none() => return chain::run(command.clone(), None),
        // Runs where the wallet does not open, so it can't wait for the client below.
        Command::Module(module::Request::Restore { accounts }) => return module::restore(accounts, overrides).await,
        // Needs no wallet: the Basecamp module asks for a proof here, so it needn't carry the list.
        Command::Module(module::Request::LengthProof { id }) => {
            let id = parse_hex32(id.trim()).ok_or_else(|| anyhow!("an identifier is 32 bytes of hex"))?;
            let (proof, tier) = length_proof(&id)?;
            println!("{}", module::length_proof_json(&proof, tier));
            return Ok(());
        }
        _ => {}
    }
    let program = match cli.program {
        Some(program) => program,
        None => net
            .registry
            .as_deref()
            .ok_or_else(|| anyhow!("the network profile {} names no registry: pass --program (or LOGOS_NAMES_PROGRAM)", net.source))?
            .parse()
            .map_err(|_| anyhow!("the registry in the network profile {} isn't an account id", net.source))?,
    };

    if let Command::ClaimsRoot { snapshot } = &cli.command {
        let snapshot = claims::Snapshot::load(snapshot)?;
        println!("root    {}", hex::encode(snapshot.root()));
        println!("program {}", snapshot.program);
        println!("height  {}", snapshot.height);
        println!("names   {}", snapshot.leaves().len());
        return Ok(());
    }
    if let Command::AccountLogEntry { name } = &cli.command {
        println!("{}", hex::encode(names_accountlog::name_entry(&format!("{name}{LEGACY_SUFFIX}"))));
        return Ok(());
    }
    if let Command::Address { name } = &cli.command {
        if let Some((_, parent)) = split_subname(name) {
            let parent_slot = v8::slot_id(parent, &derive(parent).id);
            let sub_id = derive(name).id;
            println!("parent_slot {}", hex::encode(parent_slot));
            println!("sub_id      {}", hex::encode(sub_id));
            println!("record      {}", subname_record_address(&program, &parent_slot, &sub_id));
            println!("page        {}", subname_page_address(&program, &parent_slot, &sub_id));
            return Ok(());
        }
        let Derived { id: base_id, .. } = derive(name);
        let tier = price_tier_for_len(name.len());
        let slot = tiered_id(&base_id, tier);
        println!("base_id {}", hex::encode(base_id));
        println!("slot_id {}", hex::encode(slot));
        println!("tier    {} ({})", tier, v8::tier_label(tier));
        println!("record  {}", record_address(&program, &slot));
        println!("page    {}", page_address(&program, &slot));
        println!("deposit {}", deposit_address(&program, &slot));
        return Ok(());
    }

    let catching_up = catch_up_turn(&cli.command)?;
    let mut client = Client {
        wallet: open_wallet(
            overrides,
            !matches!(
                cli.command,
                Command::Resolve { .. }
                    // Signs a messaging-pass request and prints it; saves nothing, sends nothing.
                    | Command::RlnAuth { .. }
                    | Command::Chain(_)
                    | Command::Open { .. }
                    | Command::Settings
                    | Command::Market { .. }
                    | Command::Sites { .. }
                    | Command::VerifyAccount { .. }
                    | Command::Token(
                        tokens::TokenCommand::Info { .. }
                            | tokens::TokenCommand::ReceiveAddress { .. },
                    )
                    | Command::Swap(swap::SwapArgs {
                        action: Some(swap::SwapAction::Quote { .. }),
                        ..
                    })
                    | Command::Wrap(wrap::WrapArgs { dry_run: true, .. })
                    | Command::Unwrap(wrap::UnwrapArgs { dry_run: true, .. })
                    | Command::Nft(nft::NftCommand::Info { .. })
                    | Command::Module(
                        module::Request::AccountNew { .. }
                            | module::Request::AccountLabel { .. }
                            | module::Request::AccountUse { .. }
                            | module::Request::Fee
                            | module::Request::Estimate
                            // Reads only: a private call's plan and an app's secrets may run
                            // while a job that saves the wallet does.
                            | module::Request::AppSecret
                            | module::Request::AccountScheme
                            | module::Request::PrivateCall(module::CallRequest::Plan)
                            // A public call another account pays for: planned and signed, never sent.
                            | module::Request::PublicCall(module::PublicCallRequest::Plan | module::PublicCallRequest::Sign { .. })
                    )
            ),
            matches!(cli.command, Command::Setup { .. }),
        )
        .await?,
        program,
        proved_ms: None,
        sending: None,
        catching_up,
    };

    // The network's official token program (the profile's `programs.token`) and its companion
    // programs (ATA, faucet, legacy token programs): in the home zone, `names token` defaults to
    // `programs.token` with `OfficialCodec` and still reads legacy tokens with `CanonicalCodec`.
    let official_token = if on_home { net.token.as_deref().and_then(|id| parse_account(id.trim()).ok()) } else { None };
    let legacy_tokens: Vec<AccountId> = if on_home {
        net.legacy_tokens.iter().filter_map(|id| parse_account(id.trim()).ok()).collect()
    } else {
        Vec::new()
    };
    let mut known_tokens = if on_home { net.tokens.clone() } else { Vec::new() };
    if on_home {
        if let Some(w) = net.wrapped_native.as_ref() {
            if !known_tokens.iter().any(|t| t.definition == w.definition) {
                known_tokens.push(network::KnownToken {
                    symbol: w.symbol.clone(),
                    name: w.symbol.clone(),
                    definition: w.definition.clone(),
                    decimals: 0,
                });
            }
        }
    }
    let token_env = tokens::TokenEnv {
        ata_program: cli.ata_program.or_else(|| if on_home { net.ata.as_deref().and_then(|id| parse_account(id.trim()).ok()) } else { None }),
        faucet_program: cli.faucet_program.or_else(|| if on_home { net.faucet.as_deref().and_then(|id| parse_account(id.trim()).ok()) } else { None }),
        legacy_tokens: legacy_tokens.clone(),
        amounts: amounts::Amounts::new(known_tokens),
    };
    let swap_env = swap::SwapEnv {
        amm_program: cli.amm_program.or_else(|| if on_home { net.amm.as_deref().and_then(|id| parse_account(id.trim()).ok()) } else { None }),
        amm_config: cli.amm_config.or_else(|| if on_home { net.amm_config.as_deref().and_then(|id| parse_account(id.trim()).ok()) } else { None }),
        ata_program: token_env.ata_program,
        amounts: token_env.amounts.clone(),
    };
    let wrap_env = wrap::WrapEnv {
        wlez_program: cli.wlez_program.or_else(|| {
            if on_home {
                net.wrapped_native.as_ref().and_then(|w| parse_account(w.program.trim()).ok())
            } else {
                None
            }
        }),
        wlez_definition: if on_home && cli.wlez_program.is_none() {
            net.wrapped_native.as_ref().and_then(|w| parse_account(w.definition.trim()).ok())
        } else {
            None
        },
        wlez_symbol: if on_home {
            net.wrapped_native.as_ref().map_or_else(|| "wLEZ".to_owned(), |w| w.symbol.clone())
        } else {
            "wLEZ".to_owned()
        },
        token_program: cli.token_program.or(official_token),
        ata_program: token_env.ata_program,
    };
    match cli.command {
        Command::Setup { shield } => setup(&mut client, shield).await,
        Command::Chain(command) => {
            let asked = command.name().expect("key targets ran before the wallet opened").to_owned();
            let name = client.following(&parse_name(&asked).map_err(|e| anyhow!(e))?).await?;
            let (_, _, profile) = client.lookup(&name).await?;
            let key = chain::key_of(&profile).ok_or_else(|| {
                anyhow!("{name} publishes no Logos Blockchain key; its holder can add one with `names set-text {name} {} <key>`", chain::BLOCKCHAIN_KEY)
            })?;
            chain::run(command, Some((name, key)))
        }
        Command::Token(command) => {
            let tokens = tokens::Tokens::select_for_network(cli.token_program, &cli.token_codec, official_token, &legacy_tokens)?;
            client.token(&tokens, &token_env, command).await
        }
        Command::Swap(args) => client.swap(&swap_env, args).await,
        Command::Wrap(args) => client.wrap(&wrap_env, args).await,
        Command::Unwrap(args) => client.unwrap(&wrap_env, args).await,
        Command::Module(module::Request::Token(request)) => {
            let tokens = tokens::Tokens::select_for_network(cli.token_program, &cli.token_codec, official_token, &legacy_tokens)?;
            client.module_token(&tokens, request).await
        }
        Command::Nft(command) => client.nft(nft::program(cli.nft_program)?, command).await,
        Command::Module(module::Request::Nft(request)) => client.module_nft(nft::program(cli.nft_program)?, request).await,
        Command::Module(request) => client.module(request).await,
        Command::Balance { no_public } => {
            // A sequencer that doesn't answer is said so, never read as balances of 0: the
            // Basecamp module takes every rise between two reads for money that arrived.
            let synced = client.catch_up().await;
            let defaults = load_defaults();
            let key_chain = client.wallet.storage().key_chain();
            let publics: Vec<AccountId> = key_chain.public_account_ids().map(|(id, _)| id).collect();
            let privates: Vec<AccountId> = key_chain.private_account_ids().map(|(id, _)| id).collect();
            let mut total_private = 0_u128;
            let mut unread = 0_usize;
            println!("public accounts (seen on chain):");
            for id in publics {
                let tag = if defaults.public.as_deref() == Some(&id.to_string()) { "  (default)" } else { "" };
                if no_public {
                    println!("  Public/{id}  not-read{tag}");
                    continue;
                }
                match client.wallet.get_account_balance(id).await {
                    Ok(balance) => println!("  Public/{id}  {balance}{tag}"),
                    Err(_) => {
                        unread += 1;
                        println!("  Public/{id}  unknown{tag}");
                    }
                }
            }
            println!("private accounts (only this wallet sees them):");
            for id in privates {
                let balance = client
                    .wallet
                    .get_account_private(id)
                    .and_then(|account| account.data.native_balance().ok())
                    .unwrap_or(0);
                total_private += balance;
                let tag = if defaults.private.as_deref() == Some(&id.to_string()) { "  (default)" } else { "" };
                if balance > 0 || !tag.is_empty() {
                    println!("  Private/{id}  {balance}{tag}");
                }
            }
            println!("private total: {total_private}");
            // Payments to your name's private keys wait until you claim them (SC-1); those
            // worth less than a claim costs (a fee's refund) are told apart.
            if let Ok(pending) = client.wallet.owned_pending_messages().await {
                // A fee's refund comes back after every private change: not counted as waiting.
                let refunds: Vec<u128> = pending.iter().filter(|message| is_fee_refund(message)).filter_map(|message| message.native_credit()).collect();
                let credits: Vec<u128> = pending.iter().filter(|message| !is_fee_refund(message)).filter_map(|message| message.native_credit()).collect();
                let claim = match client.wallet.client().get_fee_state().await {
                    Ok(quote) => fees::private(&quote, client.wallet.config().fee_headroom_blocks).about,
                    Err(_) => 0,
                };
                let (worth, small): (Vec<u128>, Vec<u128>) = credits.into_iter().partition(|amount| *amount > claim);
                if !worth.is_empty() {
                    println!(
                        "waiting to be claimed: {} payment(s), {} in all; run `names receive`",
                        worth.len(),
                        worth.iter().sum::<u128>()
                    );
                }
                if !small.is_empty() {
                    println!(
                        "also waiting, worth less than claiming costs (about {claim}): {} credit(s), {} in all",
                        small.len(),
                        small.iter().sum::<u128>()
                    );
                }
                if !refunds.is_empty() {
                    println!(
                        "fees' refunds waiting: {} credit(s), {} in all; claiming one costs about {claim} and makes a new refund, so they are left",
                        refunds.len(),
                        refunds.iter().sum::<u128>()
                    );
                }
            }
            balance_read(synced.is_ok(), unread)
        }
        Command::Receive { fee_from, list, all } => client.receive(fee_from, list, all).await,
        Command::Mine { add, discover } => {
            if discover {
                // The ported names (public list, the module's copy): each one this wallet holds is listed.
                let mut defaults = load_defaults();
                let mut found = Vec::new();
                for name in PORTED_NAMES.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
                    if defaults.names.iter().any(|known| known == name) {
                        continue;
                    }
                    if let Ok((Derived { id, .. }, record, _)) = client.lookup(name).await {
                        if client.holder(name, &id, &record).is_ok() {
                            found.push(name.to_owned());
                        }
                    }
                }
                if !found.is_empty() {
                    defaults.names.extend(found.iter().cloned());
                    save_defaults(&defaults)?;
                    println!("found {}: this wallet holds {}", found.len(), found.join(", "));
                }
            }
            if let Some(name) = add {
                if split_subname(&name).is_some() {
                    let (_, sub_derived, sub, _, _) = client.lookup_subname(&name, true).await?;
                    client
                        .subname_holder(&name, &sub_derived.id, &sub)
                        .with_context(|| format!("this wallet doesn't hold {name}{NAME_SUFFIX}, so it isn't added"))?;
                } else {
                    let (Derived { id, .. }, record, _) = client.lookup(&name).await?;
                    client
                        .holder(&name, &id, &record)
                        .with_context(|| format!("this wallet doesn't hold {name}{NAME_SUFFIX}, so it isn't added"))?;
                }
                let mut defaults = load_defaults();
                if !defaults.names.contains(&name) {
                    defaults.names.push(name.clone());
                    save_defaults(&defaults)?;
                }
                println!("added {name}{NAME_SUFFIX}: this wallet holds it");
            }
            let defaults = load_defaults();
            for (name, pending) in &defaults.pending {
                match &pending.failed {
                    Some(why) => println!(
                        "{name}{NAME_SUFFIX}  NOT registered: {why}; run `names register {name}` to try again (log: {})",
                        register_log(name)?.display()
                    ),
                    None => println!(
                        "{name}{NAME_SUFFIX}  registering, {} (log: {})",
                        until(pending.made.saturating_add(commit_wait_ms(pending.public))),
                        register_log(name)?.display()
                    ),
                }
            }
            if defaults.names.is_empty() && defaults.pending.is_empty() {
                println!("no names yet; register one with `names register <name>`");
                println!("(a name someone transferred to you shows here once you run `names mine --add <name>`)");
            }
            // A name whose record the sequencer didn't give is unknown, never "no longer
            // held": an app takes that for a name gone (cli-mine-empty-list-when-account-views-fail).
            let mut unread = 0_usize;
            for name in &defaults.names {
                if let Some((_, parent)) = split_subname(name) {
                    let parent_slot = v8::slot_id(parent, &derive(parent).id);
                    let sub_id = derive(name).id;
                    let sub = match client.subname_record(&parent_slot, &sub_id).await {
                        Ok(sub) => sub,
                        Err(_) => {
                            unread += 1;
                            println!("{name}{NAME_SUFFIX}  unknown: the sequencer didn't answer");
                            continue;
                        }
                    };
                    match sub {
                        Some(sub) if client.subname_holder(name, &sub_id, &sub).is_ok() => {
                            let private = matches!(client.subname_holder(name, &sub_id, &sub), Ok(a) if client.is_private(a));
                            let by = if private { "; held privately" } else { "; held by a public account" };
                            let kind = match sub.kind {
                                names_core::SubnameKind::Permanent => "permanent subname",
                                names_core::SubnameKind::Revocable { .. } => "revocable subname",
                            };
                            println!("{name}{NAME_SUFFIX}  {kind}{by}");
                        }
                        _ => println!("{name}{NAME_SUFFIX}  no longer held by this wallet"),
                    }
                    continue;
                }
                let slot = v8::slot_id(name, &derive(name).id);
                let record = match client.record(&slot).await {
                    Ok(record) => record.filter(|record| local_now() < record.expires.saturating_add(GRACE_MS)),
                    Err(_) => {
                        unread += 1;
                        println!("{name}{NAME_SUFFIX}  unknown: the sequencer didn't answer");
                        continue;
                    }
                };
                match record {
                    Some(record) if client.holder(name, &slot, &record).is_ok() => {
                        // Apps read this suffix to tell a private holder from a public one.
                        let private = matches!(client.holder(name, &slot, &record), Ok(account) if client.is_private(account));
                        let by = if private { "; held privately" } else { "; held by a public account" };
                        let listed = record
                            .listing
                            .map(|l| format!("; listed for {}", l.price))
                            .unwrap_or_default();
                        if record.expires == u64::MAX {
                            println!("{name}{NAME_SUFFIX}  permanent (no expiry){listed}{by}");
                        } else if local_now() >= record.expires {
                            let grace_end = record.expires.saturating_add(GRACE_MS);
                            println!(
                                "{name}{NAME_SUFFIX}  lapsed (grace until {}){listed}{by}",
                                readable(grace_end)
                            );
                        } else {
                            println!("{name}{NAME_SUFFIX}  held until {}{listed}{by}", readable(record.expires));
                        }
                        if private && defaults.then_public.contains(name) && !defaults.pending.contains_key(name) {
                            match defaults.public_failed.get(name) {
                                Some(why) => println!("{name}{NAME_SUFFIX}  not public yet: making it public stopped: {why}; `names make-public {name}` tries again"),
                                None if defaults.background.get(name).is_some_and(|pid| still_running(*pid)) => {
                                    println!("{name}{NAME_SUFFIX}  not public yet: it is being made public");
                                }
                                None => println!("{name}{NAME_SUFFIX}  not public yet: `names make-public {name}` makes it public"),
                            }
                        }
                    }
                    _ => println!("{name}{NAME_SUFFIX}  no longer held by this wallet"),
                }
            }
            mine_read(unread)
        }
        Command::Register {
            name,
            owner,
            term,
            now,
            wait,
            commit_only,
            public,
        } => {
            let owner = match owner {
                Some(owner) => owner,
                None => default_private()?,
            };
            // `--public` belongs to this registration: nothing is queued for a later one, and a
            // refusal or failure leaves no request behind (then-public-survives-refused-register).
            // `register` queues it with the commitment, never before it, so a refused `--public`
            // leaves nothing that a later plain registration would act on.
            let finished = async {
                let finish = if commit_only { Finish::CommitOnly } else if wait { Finish::Wait } else { Finish::Background };
                if !client.register(&name, owner, term, now, finish, public, cli.rpc.as_deref()).await? {
                    return Ok(());
                }
                let mut defaults = load_defaults();
                // As the commitment asked: a resumed one made with `--public` stays public.
                let public = public || defaults.then_public.contains(&name);
                defaults.registered(&name, public);
                save_defaults(&defaults)?;
                // Registered privately first, so nothing showed who registered it; now moved to a
                // public account that a private transfer funds. The request stays until it is
                // done, and a stop is kept for `names mine` (register-as-public-silently-stays-private).
                if public {
                    if let Err(error) = client.make_public(&name).await {
                        let why = format!("{error:#}").trim_end_matches('.').to_owned();
                        let mut defaults = load_defaults();
                        defaults.public_failed.insert(name.clone(), why.clone());
                        save_defaults(&defaults)?;
                        bail!(
                            "{name}{NAME_SUFFIX} is registered, and held privately: making it public stopped. {why}. `names make-public {name}` tries again"
                        );
                    }
                }
                Ok::<(), anyhow::Error>(())
            }
            .await;
            if finished.is_err() {
                let mut defaults = load_defaults();
                defaults.registration_failed(&name);
                save_defaults(&defaults)?;
            }
            // A registration finishing in the background is no longer running.
            if wait {
                let mut defaults = load_defaults();
                if defaults.background.get(&name) == Some(&std::process::id()) {
                    defaults.background.remove(&name);
                    save_defaults(&defaults)?;
                }
            }
            finished
        }
        Command::Renew { name, term, payer } => client.renew(&name, term, payer).await,
        Command::Claim { name, snapshot } => client.claim(&name, &snapshot).await,
        Command::Configure {
            admin,
            treasury,
            prices,
            mode,
            deposits,
            premium_start,
            nft_program,
            signer,
            claims_snapshot,
            claims_root,
            claims_program,
            claims_until,
        } => {
            let claims = claims::ClaimSettings::from_args(claims_snapshot, claims_root, claims_program, claims_until)?;
            let prices = v8::parse_prices_matrix(&prices).map_err(|e| anyhow!(e))?;
            let deposits = <[u128; 2]>::try_from(deposits)
                .map_err(|_| anyhow!("--deposits takes two amounts: normal,three-character"))?;
            let mode = if mode == "deposit" { MODE_DEPOSIT } else { MODE_FEE };
            client
                .configure(
                    admin,
                    treasury,
                    prices,
                    mode,
                    deposits,
                    premium_start,
                    nft_program,
                    signer,
                    claims,
                )
                .await
        }
        Command::SetPrice { tier, term, price, signer } => {
            client.set_price(tier, term, price, signer).await
        }
        Command::SetPremium { amount, signer } => client.set_premium(amount, signer).await,
        Command::SetTreasury { treasury, signer } => client.set_treasury(treasury, signer).await,
        Command::Subname(cmd) => client.subname(cmd).await,
        Command::List {
            name,
            price,
            pay_to,
            expires,
            public_name,
        } => {
            client
                .list_name(&name, price, pay_to, expires.as_deref(), public_name)
                .await
        }
        Command::Cancel { name } => client.cancel_listing(&name).await,
        Command::Buy { name, buyer } => {
            let buyer = match buyer {
                Some(b) => b,
                None => default_private()?,
            };
            client.buy_name(&name, buyer).await
        }
        Command::Market { json } => client.market(json).await,
        Command::Sites { json } => client.sites(json).await,
        Command::ShieldDeed { name, deed } => client.shield_deed(&name, deed).await,
        Command::UnshieldDeed { name } => client.unshield_deed(&name).await,
        Command::RefreshDeed { name } => client.refresh_deed(&name).await,
        Command::Settings => {
            let settings = client.settings().await?.map(|settings| {
                serde_json::json!({
                    "version": settings.version,
                    "admin": settings.admin.to_string(),
                    "mode": if settings.mode == MODE_DEPOSIT { "deposit" } else { "fee" },
                    "deposits": {
                        "normal": settings.deposits[0].to_string(),
                        "three_characters": settings.deposits[1].to_string(),
                    },
                    "treasury": settings.treasury.to_string(),
                    "prices": v8::prices_json(&settings.prices),
                    "premium_start": settings.premium_start.to_string(),
                    "nft_program": settings.nft_program.to_string(),
                    "claims": {
                        "root": hex::encode(settings.claims_root),
                        "until": settings.claims_until,
                        "program": settings.claims_program.to_string(),
                    },
                })
            });
            println!("{}", serde_json::to_string_pretty(&settings)?);
            Ok(())
        }
        Command::SetAccount { name, account } => {
            client
                .edit(&name, |profile| {
                    profile.account = Some(account.into_value());
                    Ok(())
                })
                .await
        }
        Command::ClearAccount { name } => {
            // A public holder's name always points at it (SPEC.md §6): only another account set
            // on it (a shop's) comes off, and the holder's goes back in its place.
            let (Derived { id, .. }, record, profile) = client.lookup_held(&name).await?;
            let holder = client.holder(&name, &id, &record)?;
            if !client.is_private(holder) && profile.account == Some(holder.into_value()) {
                bail!("{name}{NAME_SUFFIX} is held by Public/{holder}, so it always points at it; nothing was sent");
            }
            client
                .edit(&name, |profile| {
                    profile.account = None;
                    Ok(())
                })
                .await
        }
        Command::Repair { name } => client.repair(&name).await,
        Command::ReceivePrivately { name } => {
            // Checked first, so a name this wallet doesn't hold leaves no new account behind (SC-7).
            let (Derived { id, .. }, record, _) = client.lookup(&name).await?;
            client.holder(&name, &id, &record)?;
            let (account, npk, vpk) = client.new_receiving_keys()?;
            println!("made private account Private/{account} to receive payments to {name}{NAME_SUFFIX}");
            client
                .edit(&name, |profile| {
                    profile.npk = Some(npk);
                    profile.vpk = vpk;
                    Ok(())
                })
                .await?;
            println!("payments arrive privately; see them with `names wallet account sync-private`");
            // A name handed to this wallet is listed by `names mine` from now on.
            let mut defaults = load_defaults();
            if !defaults.names.contains(&name) {
                defaults.names.push(name.clone());
                save_defaults(&defaults)?;
            }
            Ok(())
        }
        Command::SetLogosAccount { name, address } => {
            if !address.is_empty() {
                names_accountlog::parse_address(&address).map_err(|e| anyhow!(e))?;
            }
            client
                .edit(&name, |profile| {
                    profile.texts.retain(|text| text.key != LOGOS_ACCOUNT_KEY);
                    if !address.is_empty() {
                        profile.texts.push(TextRecord { key: LOGOS_ACCOUNT_KEY.to_owned(), value: address });
                    }
                    Ok(())
                })
                .await
        }
        Command::VerifyAccount { name, log } => {
            let (_, _, profile) = client.lookup(&name).await?;
            let address = profile
                .texts
                .iter()
                .find(|text| text.key == LOGOS_ACCOUNT_KEY)
                .map(|text| text.value.clone())
                .ok_or_else(|| anyhow!("{name}{NAME_SUFFIX} names no Logos account"))?;
            let bytes = std::fs::read(&log).with_context(|| format!("cannot read {}", log.display()))?;
            // Accept the log as raw bytes or as hex text.
            let text = String::from_utf8_lossy(&bytes);
            let compact: String = text.split_whitespace().collect();
            let signed = hex::decode(&compact).unwrap_or(bytes);
            let account = names_accountlog::parse_address(&address).map_err(|e| anyhow!(e))?;
            let live = names_accountlog::verify(&account, &signed)
                .map_err(|e| anyhow!("the account log is not valid for {address}: {e}"))?;
            // Log entries carry the name in its long form, `jef.lez` (SPEC 7); a bare one counts too.
            let full_name = format!("{name}{LEGACY_SUFFIX}");
            let endorsed = names_accountlog::endorses_name(&live, &full_name) || names_accountlog::endorses_name(&live, &name);
            let entries: Vec<_> = live
                .iter()
                .map(|entry| {
                    let value = match &entry.data {
                        names_accountlog::Data::Ed25519Key(key) => hex::encode(key),
                        names_accountlog::Data::Text(text) => text.clone(),
                    };
                    serde_json::json!({ "index": entry.index, "context": entry.context, "value": value })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "name": full_name,
                    "logos_account": address,
                    "verified": endorsed,
                    "live_entries": entries,
                }))?
            );
            if !endorsed {
                bail!("the account's log does not endorse {full_name} (no live `{}` entry)", names_accountlog::NAME_CONTEXT);
            }
            Ok(())
        }
        Command::Profile { name, display, bio, avatar, banner, theme, color, font, cid, set, mut clear, replace, no_discover, discover } => {
            let mut changes: Vec<(String, String)> = Vec::new();
            for (key, value) in [("display", display), ("bio", bio), ("theme", theme), ("color", color), ("font", font), ("cid", cid)] {
                if let Some(value) = value {
                    changes.push((key.to_owned(), value));
                }
            }
            if let Some(path) = avatar {
                changes.push(("avatar".to_owned(), image_data_url(&path)?));
            }
            if let Some(path) = banner {
                changes.push(("banner".to_owned(), image_data_url(&path)?));
            }
            if no_discover {
                changes.push((v8::DISCOVER_KEY.to_owned(), "off".to_owned()));
            } else if discover {
                clear.push(v8::DISCOVER_KEY.to_owned());
            }
            changes.extend(set);
            if changes.is_empty() && clear.is_empty() && !replace {
                bail!("nothing to change: give at least one entry, --set, --clear, --no-discover, --discover or --replace");
            }
            client
                .edit(&name, |profile| {
                    if replace {
                        profile.texts.clear();
                    }
                    for key in &clear {
                        profile.texts.retain(|text| &text.key != key);
                    }
                    for (key, value) in changes {
                        match profile.texts.iter_mut().find(|text| text.key == key) {
                            Some(text) => text.value = value,
                            None => profile.texts.push(TextRecord { key, value }),
                        }
                    }
                    Ok(())
                })
                .await
        }
        Command::SetText { name, key, value } => {
            validate_text_key(&key).map_err(|reason| anyhow!(reason))?;
            let value = if key == chain::BLOCKCHAIN_KEY && !value.is_empty() {
                chain::parse_key(&value).ok_or_else(|| anyhow!("a `{}` entry is a Logos Blockchain public key: 64 hex characters", chain::BLOCKCHAIN_KEY))?
            } else {
                value
            };
            client
                .edit(&name, |profile| {
                    let existing = profile.texts.iter().position(|text| text.key == key);
                    match (existing, value.is_empty()) {
                        (Some(index), true) => {
                            profile.texts.remove(index);
                        }
                        (Some(index), false) => profile.texts[index].value = value,
                        (None, true) => bail!("{name} has no `{key}` entry to remove"),
                        (None, false) => profile.texts.push(TextRecord { key, value }),
                    }
                    Ok(())
                })
                .await
        }
        Command::Forward { name, to, clear } => {
            let to = if clear { String::new() } else { to.expect("clap requires TO without --clear") };
            if to == name {
                bail!("a name can't forward to itself");
            }
            if !to.is_empty() {
                client.lookup(&to).await.map_err(|_| anyhow!("{to} is not registered, so {name} can't point to it"))?;
            }
            client
                .edit(&name, |profile| {
                    let existing = profile.texts.iter().position(|text| text.key == FORWARD_KEY);
                    match (existing, to.is_empty()) {
                        (Some(index), true) => {
                            profile.texts.remove(index);
                        }
                        (Some(index), false) => profile.texts[index].value = to.clone(),
                        (None, true) => bail!("{name} doesn't forward anywhere"),
                        (None, false) => profile.texts.push(TextRecord { key: FORWARD_KEY.to_owned(), value: to.clone() }),
                    }
                    Ok(())
                })
                .await
        }
        Command::Transfer { name, new_owner, via_nft } => {
            if via_nft {
                client.transfer_via_nft(&name, new_owner).await
            } else {
                client.transfer(&name, new_owner).await
            }
        }
        Command::Release { name } => client.release(&name).await,
        Command::Open { name, port, no_browser, storage } => {
            let name = client.following(&name).await?;
            let (_, _, profile) = client.lookup(&name).await?;
            let page = client.page(&name).await?;
            let card = profile_card(&name, &profile, page.is_some(), &storage);
            serve_page(&name, page.as_ref(), &card, port, no_browser)
        }
        Command::SetPage {
            name,
            file,
            content_type,
            no_discover,
            discover,
            title,
        } => {
            let body = std::fs::read(&file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            client
                .set_page_with_opts(
                    &name,
                    Some(PageContent { content_type, body }),
                    no_discover,
                    discover,
                    title.as_deref(),
                )
                .await
        }
        Command::ClearPage { name } => client.set_page(&name, None).await,
        Command::Pay { name, amount, from, public, private } => match name {
            pay_address::Recipient::InitialKey(addr) => {
                if private {
                    bail!("an initial key pays a public account; omit --private");
                }
                let from = from.map_or_else(default_public_account, Ok)?;
                let from_arg = if client.is_private(from) {
                    prover::to_prove()?;
                    format!("Private/{from}")
                } else {
                    format!("Public/{from}")
                };
                let to = AccountId::new(addr.account);
                drop(client);
                send_public_via_wallet(from_arg, to, Some(addr.initial_key_hex()), amount, pay_overrides).await
            }
            pay_address::Recipient::PayAddress(addr) => {
                if private {
                    bail!("a payment address pays a public account; omit --private");
                }
                let from = from.map_or_else(default_public_account, Ok)?;
                let from_arg = if client.is_private(from) {
                    prover::to_prove()?;
                    format!("Private/{from}")
                } else {
                    format!("Public/{from}")
                };
                let to = AccountId::new(addr.account);
                // A seen account is paid by --to; an unseen one by its initial key alone.
                let own = client.wallet.storage().key_chain().public_account_ids().any(|(id, _)| id == to);
                let seen = own || {
                    let before = client.wallet.get_account_balance(to).await.unwrap_or(0);
                    let nonce = client.wallet.get_accounts_nonces(&[to]).await.ok().and_then(|n| n.first().copied()).unwrap_or_default();
                    before != 0 || nonce != lee_core::account::Nonce::default() || account_seen_at(&pay_rpc, &to.to_string()) == Some(true)
                };
                drop(client);
                send_public_via_wallet(from_arg, to, (!seen).then(|| addr.initial_key_hex()), amount, pay_overrides).await
            }
            pay_address::Recipient::PublicAccount(account) => {
                if private {
                    bail!("a public account can't be paid privately; omit --private");
                }
                let to = AccountId::new(account);
                let own = client.wallet.storage().key_chain().public_account_ids().any(|(id, _)| id == to);
                if !own {
                    let before = client.wallet.get_account_balance(to).await?;
                    let nonce = client.wallet.get_accounts_nonces(&[to]).await?.first().copied().unwrap_or_default();
                    let unseen = before == 0
                        && nonce == lee_core::account::Nonce::default()
                        && account_seen_at(&pay_rpc, &to.to_string()) != Some(true);
                    if unseen {
                        bail!("{}", pay_address::UNSEEN_ACCOUNT_MSG);
                    }
                }
                let from = from.map_or_else(default_public_account, Ok)?;
                let from_arg = if client.is_private(from) {
                    prover::to_prove()?;
                    format!("Private/{from}")
                } else {
                    format!("Public/{from}")
                };
                drop(client);
                send_public_via_wallet(from_arg, to, None, amount, pay_overrides).await
            }
            pay_address::Recipient::Name(name) => {
                let from = match from {
                    Some(from) => from,
                    None => default_private()?,
                };
                let name = client.following(&name).await?;
                let (_, _, profile) = client.lookup(&name).await?;
                if pays_publicly(&profile, public, private) {
                    let account = profile
                        .account
                        .ok_or_else(|| anyhow!("{name} has no public account set"))?;
                    let to = AccountId::new(account);
                    let own = client.wallet.storage().key_chain().public_account_ids().any(|(id, _)| id == to);
                    let seen = if own {
                        true
                    } else {
                        let before = client.wallet.get_account_balance(to).await?;
                        let nonce = client.wallet.get_accounts_nonces(&[to]).await?.first().copied().unwrap_or_default();
                        !(before == 0 && nonce == lee_core::account::Nonce::default())
                    };
                    let (to, key_hex) = pay_name_public_target(&name, &profile, seen).map_err(|msg| anyhow!(msg))?;
                    if let Some(key_hex) = key_hex {
                        let from_arg = if client.is_private(from) {
                            prover::to_prove()?;
                            format!("Private/{from}")
                        } else {
                            format!("Public/{from}")
                        };
                        drop(client);
                        send_public_via_wallet(from_arg, to, Some(key_hex), amount, pay_overrides).await
                    } else {
                        client.pay(&name, amount, from).await
                    }
                } else {
                    client.pay_private(&name, amount, from).await
                }
            }
        },
        Command::Resolve { name } => {
            let used = if split_subname(&name).is_some() {
                name.clone()
            } else {
                client.following(&name).await.unwrap_or_else(|_| name.clone())
            };
            let mut resolved = client.resolve(&used).await?;
            if used != name {
                resolved["forwarded_from"] = name.into();
            }
            println!("{}", serde_json::to_string_pretty(&resolved)?);
            Ok(())
        }
        Command::RlnAuth { name, action, device, audience, domain } => {
            client.rln_auth(&name, &action, device, &audience, &domain).await
        }
        Command::Post { as_name, text, cids, reply } => client.post(&as_name, text, cids, reply).await,
        Command::Like { as_name, post, undo } => client.like(&as_name, post, undo).await,
        Command::Hide { post } => client.hide(post).await,
        Command::Anon { public } => client.anon(public, cli.rpc.as_deref()).await,
        Command::MakePublic { name } => client.make_public(&name).await,
        Command::Stats { blocks } => client.stats(blocks).await,
        Command::Feed { following, blocks, json } => {
            board::print_posts(&client.feed(blocks, &following).await?, json)
        }
        Command::PostsOf { name, before, count, json } => {
            let (total, posts) = client.posts_of(&name, before, count.min(50)).await?;
            if json {
                println!("{}", serde_json::json!({ "total": total, "posts": posts }));
                Ok(())
            } else {
                println!("{name} has {total} post{}", if total == 1 { "" } else { "s" });
                board::print_posts(&posts, false)
            }
        }
        Command::Thread { post, blocks, json } => board::print_posts(&client.thread(post, blocks).await?, json),
        Command::Address { .. }
        | Command::ClaimsRoot { .. }
        | Command::AccountLogEntry { .. }
        | Command::Wallet { .. }
        | Command::Receipt { .. }
        | Command::Bridge { .. }
        | Command::Chunk(_)
        | Command::Zone(_)
        | Command::Man { .. }
        | Command::ProverStatus => {
            unreachable!("handled before the wallet is opened")
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    /// A per-test temporary directory with a unique path, removed on drop.
    pub(crate) struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        pub(crate) fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "names-test-{label}-{}-{seq}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create test temp dir");
            Self { path }
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }
    }

    impl AsRef<Path> for TempDir {
        fn as_ref(&self) -> &Path {
            &self.path
        }
    }

    impl std::ops::Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod shortlist_tests {
    /// The list shipped in the CLI is the one the program's root commits to, and it
    /// sorts names into the right tiers.
    #[test]
    fn the_published_list_matches_the_program() {
        // The repository's copy, loaded directly by path so this test never mutates
        // the process environment or populates the global shortlist OnceLock.
        let path = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../shortlist/shortlist.bin"));
        let list = super::load_shortlist_file(path, false).expect("the list loads");
        assert_eq!(list.root(), names_core::SHORTLIST_ROOT);
        // 1-4 characters and the reserved list are locked; anything else is a normal name.
        for (name, tier) in [
            ("ab", names_core::TIER_LOCKED),
            ("jef", names_core::TIER_LOCKED),
            ("apps", names_core::TIER_LOCKED),
            ("logos", names_core::TIER_LOCKED),
            ("names", names_core::TIER_LOCKED),
            ("nameswallet", names_core::TIER_LOCKED),
            ("logosappstore", names_core::TIER_LOCKED),
            ("walletci", names_core::TIER_NORMAL),
        ] {
            let (_, got) = super::length_proof_with(&list, &names_seal::derive(name).id).expect("a proof");
            assert_eq!(got, tier, "{name}");
        }
    }
}

/// The deposit encoding the module and `names bridge` share (`deposit.rs`), fed to LEZ
/// 0.4's own decoder (`bridge_core`, v0.4.0): real-bridges-to-lez-0.4-never-mint. The
/// sequencer runs `DepositMetadata::try_from_slice` on a final deposit's metadata and
/// credits `recipient.account_id()`; a decode failure leaves the deposit in custody.
#[cfg(test)]
mod bridge_metadata_tests {
    use super::deposit::{self, Evidence, Lez};
    use borsh::BorshDeserialize as _;
    use bridge_core::DepositMetadata;
    use lee::AccountId;
    use lee_core::{
        program::PdaSeed,
        signing_key::{KeyType, SigningKeyState},
    };
    use sha2::Digest as _;

    /// 32 bytes that look random, the same every run.
    fn bytes(seed: u64) -> [u8; 32] {
        sha2::Sha256::digest(seed.to_le_bytes()).into()
    }

    /// The wallet's own accounts: the initial signing key (`SigningKeyState`, 33 bytes)
    /// makes metadata that LEZ 0.4.0 decodes to that very account.
    #[test]
    fn a_wallet_accounts_key_decodes_to_that_account() {
        for seed in 0..64 {
            let key = SigningKeyState { key_type: KeyType::Schnorr, key_commitment: bytes(seed) };
            let account = AccountId::for_initial_key(&key).expect("schnorr account");
            let encoded: [u8; 33] = borsh::to_vec(&key).expect("borsh").try_into().expect("33 bytes");
            assert_eq!(deposit::key_account(&encoded), *account.value(), "the account of a key");
            let metadata = deposit::metadata(Lez::V04, account.value(), Some(&Evidence::Key(encoded))).expect("metadata");
            let decoded = DepositMetadata::try_from_slice(&metadata).expect("LEZ 0.4 decodes it");
            assert_eq!(decoded.recipient.account_id(), Some(account), "credits the account");
            assert_eq!(deposit::credited(Lez::V04, &metadata), Some(*account.value()));
        }
    }

    /// The bytes the module and the CLI sent until now (the account's 32 bytes) are what
    /// LEZ 0.4 can't decode: every such bridge stayed in custody. LEZ 0.3 reads them.
    #[test]
    fn the_bare_account_is_lez_0_3_metadata_and_lez_0_4_refuses_it() {
        let account = AccountId::new(bytes(7));
        let metadata = deposit::metadata(Lez::V03, account.value(), None).expect("metadata");
        assert_eq!(metadata, borsh::to_vec(&account).expect("borsh"), "0.3's DepositMetadata {{ recipient_id }}");
        assert_eq!(AccountId::try_from_slice(&metadata).expect("0.3 decodes it"), account);
        assert!(DepositMetadata::try_from_slice(&metadata).is_err(), "0.4 can't");
    }

    /// The key-type check in `deposit.rs` agrees with LEZ v0.4.0's `DepositMetadata` decoder
    /// for every 1-byte tag (`0x00` = Schnorr valid, `0x01..=0xff` rejected).
    #[test]
    fn the_key_type_check_agrees_with_lez() {
        for tag in 0..=255_u8 {
            let mut candidate = [0_u8; 33];
            candidate[0] = tag;
            candidate[1..].copy_from_slice(&bytes(u64::from(tag)));
            let decodes = DepositMetadata::try_from_slice(&[&[1, 0][..], &candidate[..]].concat()).is_ok();
            assert_eq!(deposit::valid_public_key(&candidate), decodes, "tag {tag:#x}");
            let made = deposit::metadata(Lez::V04, &deposit::key_account(&candidate), Some(&Evidence::Key(candidate)));
            assert_eq!(made.is_ok(), decodes, "tag {tag:#x}");
        }
    }

    /// A program's account (PDA evidence) decodes to it too.
    #[test]
    fn pda_evidence_decodes_to_the_programs_account() {
        let (program, seed) = (bytes(1), bytes(2));
        let account = AccountId::for_public_pda(&AccountId::new(program), &PdaSeed::new(seed));
        assert_eq!(deposit::pda_account(&program, &seed), *account.value());
        let metadata = deposit::metadata(Lez::V04, account.value(), Some(&Evidence::Pda { program, seed })).expect("metadata");
        assert_eq!(DepositMetadata::try_from_slice(&metadata).expect("decodes").recipient.account_id(), Some(account));
    }

    /// The receipt LEZ writes when it mints a deposit, and the bridge program, as LEZ 0.4's
    /// bridge derives them: the module follows a bridge by this account.
    #[test]
    fn the_receipt_is_lez_0_4s_own() {
        assert_eq!(deposit::bridge_program(), *bridge_core::bridge_account_id().value());
        for seed in 0..16 {
            let op = bytes(seed);
            assert_eq!(deposit::receipt(&op), *bridge_core::deposit_receipt_account_id(bridge_core::bridge_account_id(), op).value());
        }
    }

    /// For an account the wallet doesn't hold, LEZ 0.4 needs the key; the refusal says how
    /// to give it, and that nothing was sent.
    #[test]
    fn a_foreign_account_without_its_key_is_refused_in_plain_words() {
        let account = AccountId::new(bytes(9));
        let refusal = deposit::metadata(Lez::V04, account.value(), None).unwrap_err();
        let said = refusal.words(&|id: &[u8; 32]| AccountId::new(*id).to_string());
        assert!(said.contains(&format!("doesn't hold Public/{account}")), "{said}");
        assert!(said.contains("public key (66 hex characters"), "{said}");
        assert!(said.ends_with("Nothing was sent."), "{said}");
    }
}

#[cfg(test)]
mod unchecked_tests {
    use super::{call_cycles, gas_limit_for, unchecked_limit, CHANGE_CYCLES, COMMIT_CYCLES, RELEASE_CYCLES, REVEAL_CYCLES};
    use names_core::Instruction;

    /// A call that can't be tried here first goes with three times its measured run, per
    /// operation (never one cap for every call), and always more than a checked call's limit.
    #[test]
    fn an_unchecked_call_has_its_own_measured_cap() {
        assert_eq!(unchecked_limit(COMMIT_CYCLES), 69_642);
        for cycles in [COMMIT_CYCLES, REVEAL_CYCLES, RELEASE_CYCLES, CHANGE_CYCLES] {
            assert!(unchecked_limit(cycles) >= cycles * 3 && unchecked_limit(cycles) > gas_limit_for(cycles), "{cycles}");
        }
        assert_ne!(unchecked_limit(COMMIT_CYCLES), unchecked_limit(REVEAL_CYCLES));
        assert_eq!(call_cycles(&Instruction::Release { id: [0; 32], refund: 0 }), RELEASE_CYCLES);
        assert_eq!((super::short_amount(1_440_624), super::short_amount(38_080_000), super::short_amount(636_156), super::short_amount(2_000_000)), ("1.44M".to_owned(), "38.08M".to_owned(), "636,156".to_owned(), "2M".to_owned()));
    }
}

#[cfg(test)]
mod new_owner_tests {
    use super::{holds_already, owner_tag, parse_new_owner};

    /// transfer-to-self-wipes-receiving-keys: `B transfer xferecho Public/<its holder>`
    /// was applied (fee 378312) and cleared the name's receiving keys and texts.
    #[test]
    fn a_hand_over_to_the_holder_is_seen_as_one() {
        let id = [9_u8; 32];
        let holder = parse_new_owner("HE1J2z3HkZdk2KX4yGrrGM1cSbbfSdBmoLspqtTv8KUK").expect("an account");
        let other = parse_new_owner("9A9G9ta7LZFgumdsBiWDdmCfvEmyYifnbfTLq4YEqhPs").expect("an account");
        let owner = owner_tag(&id, &holder);
        assert!(holds_already(&id, &owner, &holder));
        assert!(!holds_already(&id, &owner, &other));
    }

    /// transfer-case-mangled-id-loses-name: `names transfer xferalpha Public/<lower-cased
    /// id>` and the all-zero account reached the send (only the dry run stopped them).
    #[test]
    fn a_new_holder_that_was_mangled_or_is_empty_is_refused() {
        let held = "9Dk3PQD467hXAbsbMzrFYVPu5HFvUqKkU7VdoQD9oirA";
        assert!(parse_new_owner(&format!("Public/{held}")).is_ok());
        assert!(parse_new_owner(&format!("Private/{held}")).is_ok());
        assert!(parse_new_owner(held).is_ok(), "the CLI still takes a bare ID");
        let lower = held.to_ascii_lowercase();
        assert!(lower.parse::<super::AccountId>().is_ok(), "it still decodes");
        for bad in [format!("Public/{lower}"), lower.clone(), held.to_ascii_uppercase(), "11111111111111111111111111111111".to_owned()] {
            assert!(parse_new_owner(&bad).is_err(), "{bad}");
        }
        assert!(parse_new_owner(&format!("Private/Public/{held}")).is_err(), "a prefix is written once");
    }
}

#[cfg(test)]
mod wallet_config_tests {
    /// 0.21.20: a new wallet syncs 20 blocks at a time, and the wallet reads that back.
    #[test]
    fn a_new_wallet_syncs_in_small_batches() {
        let config = super::new_wallet_config().unwrap();
        assert_eq!(config["seq_block_poll_max_amount"], 20);
        let read: wallet::config::WalletConfig = serde_json::from_value(config).unwrap();
        assert_eq!(read.seq_block_poll_max_amount, super::NEW_WALLET_BLOCK_BATCH);
        assert_eq!(read.seq_tx_poll_max_blocks, wallet::config::WalletConfig::default().seq_tx_poll_max_blocks, "nothing else changed");
    }
}

#[cfg(test)]
mod inclusion_tests {
    /// second-concurrent-transfer-hangs, then 0.21.20 (deal-room spike S6): a change not in a
    /// block when the wait ends is "not seen yet, still checking", never "not applied".
    #[test]
    fn a_change_not_in_a_block_is_not_seen_yet_never_not_applied() {
        let hash = super::HashType([0xf3; 32]);
        let text = super::not_included(hash, Some(super::INCLUSION_WAIT_S));
        assert!(text.starts_with(super::NOT_SEEN_YET) && text.contains("after 120 s"), "{text}");
        assert!(text.contains("don't send it again") && text.contains("names receipt"), "{text}");
        assert!(!text.contains("not applied"), "{text}");
        assert!(super::INCLUSION_WAIT_S <= 180);
    }

    /// 0.21.20: `.unapplied(…)` puts "<what> was not applied" on top only when that is known.
    #[test]
    fn not_applied_is_said_only_when_known() {
        use super::Unapplied as _;
        let hash = super::HashType([0xf3; 32]);
        let late: anyhow::Result<()> = Err(super::NotSeenYet { hash, waited: Some(130), last_error: Some("couldn't poll".to_owned()) }.into());
        let late = late.unapplied("the transaction").unwrap_err();
        assert!(late.to_string().starts_with(super::NOT_SEEN_YET), "{late:#}");
        assert!(!format!("{late:#}").contains("not applied"), "{late:#}");
        let unread: anyhow::Result<()> = Err(super::OutcomeUnread { hash, block: 9, why: "block 9 is missing".to_owned() }.into());
        let unread = unread.unapplied("the transfer").unwrap_err();
        assert!(!format!("{unread:#}").contains("not applied") && unread.to_string().contains("still checking"), "{unread:#}");
        let reverted: anyhow::Result<()> = Err(anyhow::anyhow!(super::reverted_text(hash, Some(13695), Some(300_000))));
        let reverted = reverted.unapplied("the transfer").unwrap_err();
        assert_eq!(reverted.to_string(), "the transfer was not applied");
        assert!(format!("{reverted:#}").contains("but reverted") && format!("{reverted:#}").contains("its fee of 300000 was charged"));
    }

    /// 0.21.20: a receipt that comes after a few looks is waited for (no "not applied" meanwhile),
    /// and one that never comes ends `NotSeenYet`, after the same waits as before.
    #[tokio::test]
    async fn a_pending_change_that_lands_is_waited_for() {
        use std::cell::Cell;
        let hash = super::HashType([0x00; 32]);
        // Each look takes a minute and the chain makes one block meanwhile; it lands at look 3.
        let looks = Cell::new(0u64);
        let landed = super::wait_for_inclusion(
            hash,
            || {
                looks.set(looks.get() + 1);
                let at = looks.get();
                async move { Ok::<_, String>((at >= 3).then_some(13809u64)) }
            },
            || {
                let height = 13800 + looks.get();
                async move { Some(height) }
            },
            || looks.get() * 60,
            std::time::Duration::ZERO,
        )
        .await;
        assert_eq!(landed.unwrap(), 13809);
        // Never there: given up after 120 s and 4 blocks, as `NotSeenYet` with the poll's error.
        let looks = Cell::new(0u64);
        let never = super::wait_for_inclusion(
            hash,
            || {
                looks.set(looks.get() + 1);
                async { Err::<Option<u64>, _>("connection refused".to_owned()) }
            },
            || {
                let height = 100 + 2 * looks.get();
                async move { Some(height) }
            },
            || looks.get() * 60,
            std::time::Duration::ZERO,
        )
        .await
        .unwrap_err();
        assert_eq!(never.waited, Some(120));
        assert!(never.to_string().contains("connection refused") && !never.to_string().contains("not applied"));
    }

    /// The v0.4.1 receipts (`getTransactionReceipt`): success with its fee, a revert with the
    /// fee charged (shaped as spike S3's, faaca9db…, block 13695), and none yet.
    #[test]
    fn receipts_say_applied_reverted_or_not_seen_yet() {
        let hash = super::HashType([0xfa; 32]);
        let receipt = |success: bool| -> common::block::TransactionReceipt {
            serde_json::from_value(serde_json::json!({
                "success": success,
                "fee": { "gas_exec": 13997, "gas_stor": 900, "fee_base": 300_000, "tip": 0, "refund": 12 }
            }))
            .unwrap()
        };
        let ok = super::Outcome::of_receipt(&receipt(true));
        assert_eq!(ok, super::Outcome { reverted: false, fee: Some(300_000) });
        assert_eq!(ok.applied(hash, 13843).unwrap(), (13843, Some(300_000)));
        let bad = super::Outcome::of_receipt(&receipt(false));
        let error = bad.applied(hash, 13695).unwrap_err().to_string();
        assert!(error.contains("block 13695 but reverted") && error.contains("its fee of 300000 was charged"), "{error}");
        assert!(super::receipt_line(hash, Some(&receipt(false)), Some(13695)).starts_with("reverted: "));
        assert!(super::receipt_line(hash, Some(&receipt(true)), None).starts_with("applied: "));
        assert!(super::receipt_line(hash, None, None).starts_with(super::NOT_SEEN_YET));
    }

    /// The LEZ wallet's own give-up is told as not seen yet.
    #[test]
    fn the_wallets_own_give_up_is_not_seen_yet() {
        let error = anyhow::anyhow!("Transaction not found in preconfigured amount of blocks");
        assert!(super::wallet_gave_up_waiting(&error));
        assert!(!super::wallet_gave_up_waiting(&anyhow::anyhow!("insufficient balance")));
        assert!(super::WALLET_NOT_SEEN_YET.starts_with(super::NOT_SEEN_YET));
    }

    /// 0.19.13: a slow chain (3-4 minutes a block) is waited for; a chain making blocks
    /// without the change gives up after 4 of them; nothing waits past 10 minutes.
    #[test]
    fn inclusion_waits_for_blocks_not_only_seconds() {
        use super::inclusion_given_up as up;
        assert!(!up(60, Some(10)));
        assert!(!up(210, Some(2)));
        assert!(!up(400, Some(3)));
        assert!(up(130, Some(4)));
        assert!(up(130, None));
        assert!(!up(100, None));
        assert!(up(600, Some(0)));
    }
}

#[cfg(test)]
mod paid_tests {
    use super::{native_balance_of, native_send_parts, wallet_amounts};

    /// wallet-auth-transfer-send-amount-not-unified: `--amount 0` posted a transfer and
    /// paid its fee; `1,000` and `-5` got clap's raw errors.
    #[test]
    fn a_wallet_amount_is_read_as_every_amount() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let send = |amount: &str| wallet_amounts(args(&["auth-transfer", "send", "--from", "Public/F", "--to", "Public/G", "--amount", amount]));
        assert_eq!(send("1,000").unwrap()[7], "1000");
        assert_eq!(send("0"), Err("Enter an amount above 0.".to_owned()));
        assert_eq!(send("-5"), Err("-5 is negative. Enter an amount above 0.".to_owned()));
        assert!(send("1,5").unwrap_err().contains("groups of three"));
        assert_eq!(wallet_amounts(args(&["auth-transfer", "send", "--amount=1_000"])).unwrap()[2], "--amount=1000");
        assert_eq!(wallet_amounts(args(&["auth-transfer", "send", "--amount=0"])), Err("Enter an amount above 0.".to_owned()));
        assert_eq!(wallet_amounts(args(&["account", "list"])).unwrap(), args(&["account", "list"]));
        // What follows a bare `--` is left to the wallet.
        assert_eq!(wallet_amounts(args(&["x", "--", "--amount", "0"])).unwrap()[3], "0");
        // The parsed form is what the fee and shortfall checks read.
        let read = send("20,000").unwrap();
        assert_eq!(native_send_parts(&read), Some(("F".to_owned(), 20_000)));
    }

    /// jobs-report-no-fee-paid: the module's pay_account (`wallet auth-transfer send`)
    /// printed no fee, so its entries said fee None while the chain took 4088.
    #[test]
    fn a_public_send_is_told_apart_and_its_balance_read() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let f = "6iArKUXxhUJqS7kCaPNhwMWt3ro71PDyBj7jwAyE2VQV";
        assert_eq!(
            native_send_parts(&args(&["auth-transfer", "send", &format!("--from=Public/{f}"), "--to=Public/8eh", "--amount=5000"])),
            Some((f.to_owned(), 5000))
        );
        assert_eq!(native_send_parts(&args(&["auth-transfer", "send", "--from", &format!("Public/{f}"), "--to-pk", "ab", "--amount", "7"])), Some((f.to_owned(), 7)));
        assert_eq!(native_send_parts(&args(&["auth-transfer", "send", &format!("--from=Private/{f}"), "--to=Public/8eh", "--amount=5"])), None, "a private payer's fee is in its proof");
        assert_eq!(native_send_parts(&args(&["auth-transfer", "send", &format!("--from=Public/{f}"), &format!("--to=Public/{f}"), "--amount=5"])), None);
        assert_eq!(native_send_parts(&args(&["account", "get", "--account-id", "Public/x"])), None);
        let view = serde_json::json!({ "nonce": 1, "data": { "actor_states": { "11111111111111111111111111111111": [120, 123, 114, 78, 24, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] } } });
        assert_eq!(native_balance_of(&view), Some(9_999_999_990_648));
        assert_eq!(native_balance_of(&serde_json::Value::Null), Some(0), "an account never used holds nothing");
    }
}

#[cfg(test)]
mod balance_tests {
    use super::balance_read;

    /// The Basecamp module logged every account's whole balance as an arrival after one
    /// `names balance` with the sequencer down printed 0 for each and exited 0.
    #[test]
    fn a_balance_the_sequencer_did_not_give_fails_the_command() {
        assert!(balance_read(true, 0).is_ok());
        let unread = balance_read(true, 3).expect_err("unknown balances fail").to_string();
        assert!(unread.contains("3 public balance(s) are unknown"), "{unread}");
        assert!(balance_read(false, 0).is_err(), "not caught up with the chain fails too");
    }

    /// cli-mine-empty-list-when-account-views-fail: with the sequencer failing account
    /// reads, `names mine` said each name was "no longer held by this wallet" and exited
    /// 0, and the module answered an empty list. A name not read is unknown and fails it.
    #[test]
    fn a_name_the_sequencer_did_not_give_fails_names_mine() {
        assert!(super::mine_read(0).is_ok());
        let unread = super::mine_read(2).expect_err("unknown names fail").to_string();
        assert!(unread.contains("2 name(s) are unknown"), "{unread}");
    }
}

#[cfg(test)]
mod lez03_tests {
    use super::{lez03_actor_state, lez03_record, lez03_settings};
    use names_core::{NameRecord, Settings};
    use serde_json::json;

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()
    }

    /// cli-cannot-read-the-0.3-testnet: `names resolve` on the public testnet failed with
    /// "unknown field `shards`, expected `actor_states`". Its sequencer lists each
    /// program's bytes under `shards`; a reply in another form is not an empty account.
    #[test]
    fn a_lez_0_3_reply_gives_the_programs_state() {
        let reply = json!({ "nonce": 0, "data": { "shards": { "prog": [5, 6], "other": [1] } } });
        assert_eq!(lez03_actor_state(&reply, "prog"), Some(vec![5, 6]));
        assert_eq!(lez03_actor_state(&json!({ "nonce": 0, "data": { "shards": {} } }), "prog"), Some(Vec::new()));
        assert_eq!(lez03_actor_state(&json!({ "data": { "actor_states": { "prog": [9] } } }), "prog"), None);
        assert_eq!(lez03_actor_state(&json!(null), "prog"), None);
        assert_eq!(lez03_actor_state(&json!({ "data": { "shards": { "prog": [300] } } }), "prog"), None);
    }

    /// The testnet's records are version 5 (no `claimed`) and its settings have no claims
    /// list; version 6 ones are read as they are.
    #[test]
    fn version_5_records_and_settings_decode() {
        let v5 = unhex(&format!("05{}{}01000000ab", "01".repeat(32), "ff".repeat(8)));
        let record: NameRecord = borsh::from_slice(&lez03_record(v5)).expect("a v5 record decodes");
        assert_eq!((record.version, record.owner, record.expires, record.sealed, record.claimed), (5, [1; 32], u64::MAX, vec![0xab], false));
        let v6 = unhex(&format!("06{}{}01000000ab01", "01".repeat(32), "ff".repeat(8)));
        let record: NameRecord = borsh::from_slice(&lez03_record(v6)).expect("a v6 record decodes");
        assert!(record.claimed);

        let admin = "b6b80d9b12a1f9e36d60476dd4e41b4a2d5412671592f7447827728f83557808";
        let live = unhex(&format!("05{admin}{admin}{}01{}{}", "00".repeat(48), "00e1f505000000000000000000000000", "00943577000000000000000000000000"));
        let settings: Settings = borsh::from_slice(&lez03_settings(live)).expect("the live v5 settings decode");
        assert_eq!((settings.deposits, settings.claims_root, settings.claims_until), ([100_000_000, 2_000_000_000], [0; 32], 0));
    }
}

#[cfg(test)]
mod pay_tests {
    use super::{
        AccountId, Profile, TextRecord, TokenEntry, forward_of, parse_token_entry, pays_publicly,
        private_keys_of, token_entry_json, token_of,
    };

    /// SPEC.md §7, Forwarding: a valid other name, normalised; anything else is ignored.
    #[test]
    fn a_forward_names_another_valid_name() {
        let with = |value: &str| Profile {
            texts: vec![TextRecord { key: "forward".into(), value: value.into() }],
            ..Profile::default()
        };
        assert_eq!(forward_of("nameswallet", &with("names")).as_deref(), Some("names"));
        assert_eq!(forward_of("nameswallet", &with("  @Names ")).as_deref(), Some("names"), "normalised");
        assert_eq!(forward_of("names", &with("names")), None, "not to itself");
        for bad in ["", "-bad", "a b", "Has.Dots.lez.x", &"x".repeat(33)] {
            assert_eq!(forward_of("a", &with(bad)), None, "{bad:?}");
        }
        assert_eq!(forward_of("a", &Profile::default()), None);
    }

    /// SPEC.md §7, Naming a token: `<definition>` or `<definition>@<token program>`, validated as
    /// base58 account IDs, ignored otherwise; two `token` entries in one profile are ambiguous and refused.
    #[test]
    fn a_token_entry_validates_and_refuses_ambiguous_duplicates() {
        let def = AccountId::new([7; 32]);
        let prog = AccountId::new([9; 32]);
        let def_s = def.to_string();
        let prog_s = prog.to_string();
        let zero_s = AccountId::new([0; 32]).to_string();

        assert_eq!(
            parse_token_entry(&format!("  {def_s}  ")),
            Some(TokenEntry { definition: def, program: None })
        );
        assert_eq!(
            parse_token_entry(&format!("{def_s}@{prog_s}")),
            Some(TokenEntry { definition: def, program: Some(prog) })
        );
        for bad in [
            "",
            "   ",
            "not-an-account",
            &zero_s,
            &format!("{def_s}@{zero_s}"),
            &format!("{zero_s}@{prog_s}"),
            &format!("Public/{def_s}"),
            &format!("{def_s} @ {prog_s}"),
            &format!("{def_s}@"),
            &format!("@{prog_s}"),
            &format!("{def_s}@{prog_s}@{prog_s}"),
        ] {
            assert_eq!(parse_token_entry(bad), None, "{bad:?}");
        }

        let single = |value: &str| Profile {
            texts: vec![TextRecord { key: "token".into(), value: value.into() }],
            ..Profile::default()
        };
        assert_eq!(
            token_of("mint", &single(&def_s)).unwrap(),
            Some(TokenEntry { definition: def, program: None })
        );
        assert_eq!(token_of("mint", &single("not-valid")).unwrap(), None, "invalid ignored");
        assert_eq!(token_of("mint", &Profile::default()).unwrap(), None);

        let ambiguous = Profile {
            texts: vec![
                TextRecord { key: "token".into(), value: def_s.clone() },
                TextRecord { key: "token".into(), value: prog_s.clone() },
            ],
            ..Profile::default()
        };
        assert!(token_of("mint", &ambiguous).unwrap_err().to_string().contains("ambiguous"));

        let json_some = token_entry_json(Some(&TokenEntry { definition: def, program: Some(prog) }));
        assert_eq!(json_some["definition"], def_s);
        assert_eq!(json_some["program"], prog_s);
        assert_eq!(token_entry_json(None), serde_json::Value::Null);
    }

    /// `names pay` and `names token send` pick a name's destination the same way.
    #[test]
    fn a_name_is_paid_privately_unless_it_has_only_a_public_account() {
        let both = Profile { npk: Some([1; 32]), vpk: vec![2; 33], account: Some([3; 32]), ..Profile::default() };
        assert!(!pays_publicly(&both, false, false), "private keys are the default");
        assert!(pays_publicly(&both, true, false), "--public asks for the account");
        let public_only = Profile { account: Some([3; 32]), ..Profile::default() };
        assert!(pays_publicly(&public_only, false, false));
        assert!(!pays_publicly(&public_only, false, true), "--private insists on keys");
        assert!(private_keys_of("alice", &public_only).is_err(), "and there are none");
        let keys_only = Profile { npk: Some([1; 32]), vpk: vec![2; 33], ..Profile::default() };
        assert!(!pays_publicly(&keys_only, false, false));
    }
}

#[cfg(test)]
mod fee_line_tests {
    use super::{Wealth, private_fee_line, private_fee_paid, refused_or};

    /// What the private accounts hold together, and the waiting payments that aren't refunds.
    fn wealth(total: u128, others: &[u64]) -> Option<Wealth> {
        Some(Wealth { total, others: others.iter().copied().collect() })
    }

    fn paid(before: Option<Wealth>, after: Option<Wealth>, moved_in: u128, moved_out: u128) -> String {
        private_fee_line(None, private_fee_paid(before.as_ref(), after.as_ref(), moved_in, moved_out))
    }

    /// jobs-report-no-fee-paid: shield 6,000,000, the private account 24,619,017 ->
    /// 25,548,401 (+929,384): 5,070,616 went as the fee, and no fee line was printed.
    #[test]
    fn a_move_to_private_says_what_it_paid() {
        assert_eq!(paid(wealth(24_619_017, &[]), wealth(25_548_401, &[]), 6_000_000, 0), "fee paid: 5070616");
        assert_eq!(paid(wealth(0, &[]), wealth(7_000_000, &[]), 6_000_000, 0), "fee paid: unknown");
        // A move of 1,000 costing 5,070,616: the accounts end lower than they started.
        assert_eq!(paid(wealth(25_548_401, &[]), wealth(20_478_785, &[]), 1_000, 0), "fee paid: 5070616");
        // Its block's fee, when the block tells it, is taken first.
        assert_eq!(private_fee_line(Some(4_000), Some(5_000)), "fee paid: 4000");
    }

    /// fee-paid-ignores-swept-refund-credits: a shield's payer I7 held 3,260,249 and a waiting
    /// refund of 3,169,135, which the move swept into its reserve; the surplus 1,358,768 came
    /// back as a new refund. Counted together, the swept and the new refund need no tracking.
    #[test]
    fn swept_credits_and_new_refunds_stay_inside_the_total() {
        let before = wealth(3_260_249 + 3_169_135 + 2_000_000, &[230]);
        let after = wealth(1_000_000 + 2_000_000 + 1_358_768, &[230]);
        assert_eq!(paid(before, after, 1_000_000, 0), "fee paid: 5070616");
        // The 2-claim receive: E3 9,619,017 and its refund 3,169,135 paid two claims of
        // 1,000,000 each, which became notes, and 2,646,920 came back.
        let before = wealth(9_619_017 + 3_169_135 + 2_000_000, &[300, 301]);
        assert_eq!(paid(before, wealth(2_000_000 + 2_646_920, &[]), 0, 0), "fee paid: 10141232");
    }

    /// shield-refused-before-proving-though-wallet-would-pay (b): Q paid the fee of a move into
    /// E; measured on E alone it read as no fee at all. The total doesn't care who paid.
    #[test]
    fn the_fee_is_told_whichever_account_paid_it() {
        let before = wealth(8_929_384, &[]);
        let after = wealth(689_633 + 3_169_135 + 14_000_000, &[]);
        assert_eq!(paid(before, after, 14_000_000, 0), "fee paid: 5070616");
        // A deposit leaves the private accounts besides the fee.
        assert_eq!(paid(wealth(29_289_152, &[]), wealth(29_289_152 - 1_000_000 - 5_811_525, &[]), 0, 1_000_000), "fee paid: 5811525");
    }

    /// A payment that arrived meanwhile would read as a smaller fee: unknown instead.
    #[test]
    fn a_payment_arriving_meanwhile_makes_the_fee_unknown() {
        assert_eq!(paid(wealth(10_000_000, &[7]), wealth(10_000_000 - 5_070_616 + 3_000, &[7, 9]), 0, 0), "fee paid: unknown");
        assert_eq!(paid(None, wealth(1, &[]), 0, 0), "fee paid: unknown");
    }

    /// unaffordable-shield-refusal-wording and partial-claim-job-and-pages-say-nothing-true: the
    /// wallet's refusal at build was told as "the sequencer did not accept …", which never saw it.
    #[test]
    fn a_change_the_wallet_refused_to_build_is_not_blamed_on_the_sequencer() {
        let raw = anyhow::anyhow!("Failed to build transaction: Invalid input: Fee reserve of 5070616 from payer APRe fails, though the transaction runs without it: Invalid native transfer: sender APRe holds less than the transferred amount");
        let said = format!("{:#}", refused_or(raw, "the sequencer did not accept the claim"));
        assert!(!said.contains("sequencer"), "{said}");
        assert!(said.contains("Private/APRe pays its fee and can't hold the fee reserve of 5,070,616"), "{said}");
        let other = format!("{:#}", refused_or(anyhow::anyhow!("connection refused"), "the sequencer did not accept the claim"));
        assert_eq!(other, "the sequencer did not accept the claim: connection refused");
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    /// cli-bridge-direct-amount-zero-and-private-prefix: `names bridge 0 --yes` posted a
    /// deposit with no inputs, `--to Private/<id>` was credited to Public/<id>, and the
    /// empty account was accepted.
    #[test]
    fn a_bridge_is_refused_before_anything_is_asked() {
        let net = network::Network::built_in("lez-testnet").unwrap();
        let default_program = net.registry.clone().unwrap();
        let registry: AccountId = default_program.parse().unwrap();
        let someone = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
        assert_eq!(bridge_destination(&format!("Private/{someone}"), &[registry]).unwrap_err(), "the bridge credits a public account: give --to as Public/<id>");
        assert_eq!(bridge_destination("Public/11111111111111111111111111111111", &[registry]).unwrap_err(), "that is the empty account (all 1s), which no one holds");
        assert_eq!(bridge_destination(&format!("Public/{default_program}"), &[registry]).unwrap_err(), "that is a program's account, which can't take a bridge");
        let (id, key) = bridge_destination(&format!("Public/{someone}"), &[registry]).unwrap();
        assert_eq!((id.to_string().as_str(), key), (someone, None));
        // Its initial signing key (SigningKeyState, 66 hex) names the account too, and is kept for the deposit's metadata.
        let key = "00f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
        let (id, given) = bridge_destination(key, &[registry]).unwrap();
        assert_eq!(id, AccountId::for_initial_key(&key.parse::<lee_core::signing_key::SigningKeyState>().unwrap()).unwrap());
        assert_eq!(given.map(hex::encode).as_deref(), Some(key));
        // An unknown KeyType tag (0x01) is refused whatever LEZ runs, before the sequencer is asked.
        let off = bridge_destination("01eefdea4cdb677750a420fee807eacf21eb9898ae79b9768766e4faa04a2d4a34", &[registry]).unwrap_err();
        assert!(off.contains("isn't a public key LEZ accepts") && off.ends_with("Nothing was sent."), "{off}");
        // cli-bridge-retired-registry-account-accepted: v2 and v4.1 took a deposit.
        let sinks = bridge_sinks(&net, None, Some(someone.parse().unwrap()));
        for program in std::iter::once(default_program.as_str()).chain(net.retired_registries.iter().map(String::as_str)).chain([someone]) {
            assert_eq!(bridge_destination(&format!("Public/{program}"), &sinks).unwrap_err(), "that is a program's account, which can't take a bridge", "{program}");
        }
        // The profile's registry, its retired ones and the token program given.
        assert_eq!(sinks.len(), 2 + net.retired_registries.len());
        // Nothing reached the network: the unreachable node and sequencer were never asked.
        let refused = |amount, to: String| {
            futures::executor::block_on(bridge("http://127.0.0.1:9", None, "http://127.0.0.1:9", amount, &to, &[registry], &"66".repeat(32), 100_000, true))
        };
        let zero = refused(0, format!("Public/{someone}"));
        assert_eq!(zero.unwrap_err().to_string(), "Enter an amount above 0.");
        let private = refused(1_000, format!("Private/{someone}"));
        assert_eq!(private.unwrap_err().to_string(), "the bridge credits a public account: give --to as Public/<id>");
        assert_eq!(Cli::try_parse_from(["names", "bridge", "0", "--to", someone, "--from-key", "k"]).err().map(|e| e.to_string().contains("Enter an amount above 0.")), Some(true));
    }

    /// cli-bridge-spends-largest-note-not-nearest: notes 1,000,000 / 500,000 / 1,000 and a
    /// bridge of 1,000 spent the 1,000,000 note.
    #[test]
    fn a_bridge_spends_the_least_that_covers_it() {
        let notes = || vec![("aa".to_owned(), 1_000_000), ("bb".to_owned(), 500_000), ("cc".to_owned(), 1_000)];
        let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        assert_eq!(pick_notes(notes(), 1_000, 30), (ids(&["cc"]), 1_000), "the exact note");
        assert_eq!(pick_notes(notes(), 900, 30), (ids(&["cc"]), 1_000), "the smallest that covers it");
        assert_eq!(pick_notes(notes(), 400_000, 30), (ids(&["bb"]), 500_000));
        assert_eq!(pick_notes(notes(), 600_000, 30), (ids(&["aa"]), 1_000_000));
        assert_eq!(pick_notes(notes(), 1_200_000, 30), (ids(&["aa", "bb"]), 1_500_000), "the largest, then what covers the rest");
        assert_eq!(pick_notes(notes(), 1_001_000, 30), (ids(&["aa", "cc"]), 1_001_000));
        assert_eq!(pick_notes(notes(), 2_000_000, 30).1, 1_501_000, "short: every note, still less");
        assert_eq!(pick_notes(notes(), 1_200_000, 1), (ids(&["aa"]), 1_000_000), "at most one note");
        assert_eq!(pick_notes(Vec::new(), 1, 30), (Vec::new(), 0));
    }

    /// cli-message-wording-bundle: clap's raw errors for `pay hopper -5`, `pay Public/<id>`,
    /// `bridge 1,000` and `setup --shield 5,000,000`.
    #[test]
    fn every_amount_reads_the_same_way_and_an_account_is_not_a_name() {
        let refused = |args: &[&str]| Cli::try_parse_from(args).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(refused(&["names", "pay", "hopper", "-5"]).contains("-5 is negative. Enter an amount above 0."), "{}", refused(&["names", "pay", "hopper", "-5"]));
        // cli-wording-leftovers: `-1,000` and `setup --shield -5` were clap's "unexpected argument".
        for args in [&["names", "pay", "hopper", "-1,000"][..], &["names", "setup", "--shield", "-5"], &["names", "bridge", "-1,000", "--to", "x", "--from-key", "k"]] {
            let said = refused(args);
            assert!(said.contains("is negative. Enter an amount above 0."), "{args:?}: {said}");
        }
        assert!(matches!(Cli::try_parse_from(["names", "setup", "--shield", "00"]).map(|cli| cli.command), Ok(Command::Setup { shield: Some(0) })));
        assert!(matches!(Cli::try_parse_from(["names", "setup"]).map(|cli| cli.command), Ok(Command::Setup { shield: None })));
        assert!(matches!(Cli::try_parse_from(["names", "pay", "hopper", "100", "--public"]).map(|cli| cli.command), Ok(Command::Pay { amount: 100, public: true, .. })));
        let private = refused(&["names", "pay", "Private/FNZ3fvu5mRwYEtr3Rf7fSbFJUKXKPFnAT1rSQkkDHyBE", "100"]);
        assert!(private.contains("is a private account") && private.contains("pay its name") && !private.contains("auth-transfer"), "{private}");
        let id = "Public/FNZ3fvu5mRwYEtr3Rf7fSbFJUKXKPFnAT1rSQkkDHyBE";
        assert!(matches!(
            Cli::try_parse_from(["names", "pay", id, "100"]).map(|cli| cli.command),
            Ok(Command::Pay { name: pay_address::Recipient::PublicAccount(_), amount: 100, .. })
        ));
        assert!(matches!(Cli::try_parse_from(["names", "bridge", "1,000", "--to", "x", "--from-key", "k"]).map(|cli| cli.command), Ok(Command::Bridge { amount: 1_000, .. })));
        assert!(matches!(Cli::try_parse_from(["names", "setup", "--shield", "5,000,000"]).map(|cli| cli.command), Ok(Command::Setup { shield: Some(5_000_000) })));
        assert!(matches!(Cli::try_parse_from(["names", "setup", "--shield", "0"]).map(|cli| cli.command), Ok(Command::Setup { shield: Some(0) })));
        assert!(matches!(Cli::try_parse_from(["names", "pay", "hopper", "1,000"]).map(|cli| cli.command), Ok(Command::Pay { amount: 1_000, .. })));
        assert!(matches!(Cli::try_parse_from(["names", "pay", "hopper", "--public", "100"]).map(|cli| cli.command), Ok(Command::Pay { amount: 100, public: true, .. })), "a flag is still a flag");
    }

    #[test]
    fn payment_address_matches_lee_core_and_rewrites_wallet_and_name_sends() {
        let key_hex = "00f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
        let state: lee_core::signing_key::SigningKeyState = key_hex.parse().unwrap();
        let expected_id = AccountId::for_initial_key(&state).unwrap();
        let key_bytes = pay_address::decode_hex_33(key_hex).unwrap();
        assert_eq!(AccountId::new(pay_address::key_account(&key_bytes)), expected_id);

        let pay_addr = pay_address::encode(expected_id.value(), &key_bytes).unwrap();
        assert!(pay_addr.starts_with(pay_address::PREFIX));
        let parsed = pay_address::parse(&pay_addr).unwrap();
        assert_eq!(AccountId::new(parsed.account), expected_id);

        // `names pay` accepts a payment address and refuses a mismatched one.
        assert!(matches!(
            Cli::try_parse_from(["names", "pay", &pay_addr, "500"]).map(|cli| cli.command),
            Ok(Command::Pay { name: pay_address::Recipient::PayAddress(_), amount: 500, .. })
        ));
        let mut other_key = [9u8; 33];
        other_key[0] = 0;
        let mismatched = format!("lezpay:{expected_id}+{}", pay_address::encode_hex(&other_key));
        let err = Cli::try_parse_from(["names", "pay", &mismatched, "500"]).err().unwrap().to_string();
        assert!(err.contains("mismatch"), "{err}");

        // `names wallet auth-transfer send --to lezpay:...` rewrites to --to-initial-key alone.
        let (rewritten, bare) = prepare_wallet_transfer_args(vec![
            "auth-transfer".into(),
            "send".into(),
            "--from".into(),
            "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk".into(),
            "--to".into(),
            pay_addr.clone(),
            "--amount".into(),
            "100".into(),
        ])
        .unwrap();
        assert_eq!(bare, None);
        // 0.19.5: the key alone (LEZ v0.4.1 refuses --to with --to-initial-key).
        assert_eq!((rewritten[4].as_str(), rewritten[5].as_str()), ("--to-initial-key", &key_hex[..]), "{rewritten:?}");
        assert!(!rewritten.iter().any(|arg| arg == "--to" || arg.starts_with("--to=")), "{rewritten:?}");

        // Bare Public/<id> without --to-initial-key is flagged for unseen check.
        let (_, bare) = prepare_wallet_transfer_args(vec![
            "auth-transfer".into(),
            "send".into(),
            "--from=Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk".into(),
            format!("--to=Public/{expected_id}"),
            "--amount=100".into(),
        ])
        .unwrap();
        assert_eq!(bare.as_deref(), Some(expected_id.to_string().as_str()));

        // Mismatch in `wallet auth-transfer send` is refused before running wallet.
        assert!(prepare_wallet_transfer_args(vec![
            "auth-transfer".into(),
            "send".into(),
            format!("--to={mismatched}"),
            "--amount=100".into(),
        ])
        .unwrap_err()
        .contains("mismatch"));

        // LNS name with `pay` text resolves to initial key for unseen account; without `pay` refuses.
        let profile_with_pay = Profile {
            name: "alice".into(),
            account: Some(*expected_id.value()),
            npk: None,
            vpk: Vec::new(),
            texts: vec![TextRecord { key: pay_address::PAY_TEXT_KEY.into(), value: pay_addr.clone() }],
        };
        assert_eq!(
            pay_name_public_target("alice", &profile_with_pay, false).unwrap(),
            (expected_id, Some(key_hex.to_owned()))
        );
        assert_eq!(
            pay_name_public_target("alice", &profile_with_pay, true).unwrap(),
            (expected_id, None)
        );
        let profile_without_pay = Profile {
            name: "bob".into(),
            account: Some(*expected_id.value()),
            npk: None,
            vpk: Vec::new(),
            texts: Vec::new(),
        };
        assert_eq!(
            pay_name_public_target("bob", &profile_without_pay, false).unwrap_err(),
            pay_address::UNSEEN_ACCOUNT_MSG
        );
        // Mismatched `pay` text is ignored and refused with the unseen message.
        let profile_bad_pay = Profile {
            name: "eve".into(),
            account: Some(*expected_id.value()),
            npk: None,
            vpk: Vec::new(),
            texts: vec![TextRecord { key: pay_address::PAY_TEXT_KEY.into(), value: mismatched }],
        };
        assert_eq!(
            pay_name_public_target("eve", &profile_bad_pay, false).unwrap_err(),
            pay_address::UNSEEN_ACCOUNT_MSG
        );
    }

    /// wallet-account-new-concurrent-same-account: four concurrent `names wallet account new
    /// private` all made Private/BTTNMK… at /3. Making an account is done under the lock.
    #[test]
    fn making_an_account_takes_the_wallet_lock() {
        use clap::Parser as _;
        let parsed = |args: &[&str]| wallet::cli::Args::parse_from(std::iter::once("names wallet").chain(args.iter().copied())).command.expect("a command");
        assert!(makes_account(&parsed(&["account", "new", "private"])));
        assert!(makes_account(&parsed(&["account", "new", "public"])));
        assert!(!makes_account(&parsed(&["account", "list"])));
    }

    #[test]
    fn only_old_saves_cut_off_half_way_are_removed() {
        let dir = std::env::temp_dir().join(format!("names-cut-saves-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, minutes: u64| {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(minutes * 60)).unwrap();
        };
        put("storage.json", 60);
        put("storage.json.aB3xYz.tmp", 60);
        put("storage.json.fresh1.tmp", 1);
        put("storage.json.lez-0.3", 60);
        put("storage.json.my copy.tmp", 60);
        put("names.json.aB3xYz.tmp", 60);
        remove_cut_off_saves(&dir.join("storage.json"));
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["names.json.aB3xYz.tmp", "storage.json", "storage.json.fresh1.tmp", "storage.json.lez-0.3", "storage.json.my copy.tmp"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod send_fee_tests {
    use super::send_fee_line;

    /// send-fee-measured-from-balance-absorbs-concurrent-credit (G1): F 9,999,998,691,296 ->
    /// 9,999,998,669,944 for a send of 20,000 while 3,000 came in: "fee paid: 1352", the
    /// real fee being 4,352.
    #[test]
    fn a_send_whose_payer_was_also_paid_meanwhile_has_an_unknown_fee() {
        assert_eq!(send_fee_line(9_999_998_691_296, Some(9_999_998_669_944), 20_000, Some(1)), "fee paid: unknown");
        assert_eq!(send_fee_line(9_999_998_691_296, Some(9_999_998_669_944), 20_000, None), "fee paid: unknown", "blocks not read");
        assert_eq!(send_fee_line(1_000, Some(400), 500, Some(0)), "fee paid: 100");
        assert_eq!(send_fee_line(1_000, None, 500, Some(0)), "fee paid: unknown");
    }

    /// G1 again: the send was its block's only charged transaction, so the block's fee
    /// summary (4,352) is its fee, whatever arrived meanwhile; beside another charged
    /// transaction the sum isn't its alone.
    #[test]
    fn a_send_alone_in_its_block_has_the_blocks_fee() {
        use super::{BlockFees, Landed, landing};
        let block = |exec: u64, stor: u64, base: u128| Some(BlockFees { gas_used_exec: exec, gas_used_stor: stor, revenue_base: base, revenue_tip: 0 });
        assert_eq!(landing(0, &[true], &[], block(0, 544, 4_352), Some((544, 0))), Landed { reverted: false, fee: Some(4_352) });
        assert_eq!(landing(1, &[false, true], &[], block(0, 544, 4_352), Some((544, 0))), Landed { reverted: false, fee: Some(4_352) }, "beside a fee-exempt deposit");
        // Beside B's send of 3,000 to F in the same block: both native transfers, no execution
        // gas, so the storage base fee is 8,704 / 1,088 = 8 and F's send paid 544 x 8.
        assert_eq!(landing(0, &[true, true], &[], block(0, 1_088, 8_704), Some((544, 0))), Landed { reverted: false, fee: Some(4_352) });
        assert_eq!(landing(0, &[true, true], &[], block(1_000, 1_088, 16_704), Some((544, 0))), Landed { reverted: false, fee: None }, "another used execution gas");
        assert_eq!(landing(0, &[true], &[], None, Some((544, 0))), Landed { reverted: false, fee: None });
    }

    /// full-balance-public-send-done-nothing-moved: H held 100,000 and sent 100,000; the
    /// transfer was included in block 5, reverted, took a 12,088 fee and the CLI exited 0.
    #[test]
    fn a_send_the_payer_cant_hold_with_its_fee_is_refused_and_a_revert_fails() {
        use super::{landing, reverted_send, send_shortfall};
        let short = send_shortfall("H", 100_000, 100_000, 13_000).expect("refused");
        assert_eq!(short, "Public/H holds 100,000; sending 100,000 also needs up to 13,000 held for the fee while it runs. Send a little less. Nothing was sent.");
        assert_eq!(send_shortfall("H", 113_000, 100_000, 13_000), None);
        // cli-wording-leftovers: an amount above the balance is said as that, not as the fee.
        assert_eq!(send_shortfall("H", 100_000, 99_999_999, 18_000).as_deref(), Some("Public/H holds 100,000, less than 99,999,999. Nothing was sent."));
        let block = Some(super::BlockFees { gas_used_exec: 1_000, gas_used_stor: 511, revenue_base: 12_088, revenue_tip: 0 });
        assert_eq!(landing(0, &[true], &[0], block, Some((511, 0))), super::Landed { reverted: true, fee: Some(12_088) });
        assert!(!landing(1, &[true, true], &[0], None, None).reverted, "another transaction reverted");
        assert!(reverted_send(100_000, Some(12_088)).starts_with("nothing was sent"));
        assert!(reverted_send(100_000, Some(12_088)).contains("its fee of 12088 was still taken"));
    }
}

#[cfg(test)]
mod receive_tests {
    use super::worth_claiming;

    /// receive-all-refund-credit-pure-loss: `receive --all` claimed a fee's refund of
    /// 3,169,135 for a claim costing 5,070,616, and the claim made a new refund of 3,169,135.
    #[test]
    fn all_leaves_a_fees_refund_worth_less_than_a_claim() {
        assert!(!worth_claiming(3_169_135, true, true, 5_070_616), "a refund, even with --all");
        assert!(worth_claiming(1_000, false, true, 5_070_616), "a small payment with --all");
        assert!(!worth_claiming(1_000, false, false, 5_070_616));
        assert!(worth_claiming(9_000_000, true, false, 5_070_616), "a refund worth more than a claim is claimed");
    }
}

#[cfg(test)]
mod wallet_storage_tests {
    use super::{AccountId, WalletCore, new_account_saved, save_wallet};
    use sequencer_service_rpc::SequencerClient;

    fn wallet_at(dir: &std::path::Path) -> WalletCore<SequencerClient> {
        WalletCore::new_update_chain(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").expect("the wallet opens")
    }

    fn saved_private(dir: &std::path::Path) -> Vec<AccountId> {
        wallet_at(dir).storage().key_chain().private_account_ids().map(|(id, _)| id).collect()
    }

    /// concurrent-cli-processes-clobber-wallet-storage-shared-receiving-account and
    /// background-registrations-share-one-receiving-account: each names process loaded the
    /// wallet when it started and saved it whole; two background registrations and a
    /// receive-privately made the same "new" private account (8Z31…) for three names, and
    /// a move to private saved over it in between.
    #[test]
    fn processes_that_each_make_an_account_get_their_own_and_keep_each_others() {
        let dir = crate::test_support::TempDir::new("wallet-storage");
        std::fs::write(dir.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
        let (first, _) = WalletCore::<SequencerClient>::new_init_storage(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").unwrap();
        first.store_persistent_data().unwrap();
        let before = saved_private(&dir).len();
        // Three processes start from the same saved wallet.
        let (mut register_one, mut register_two, mut shield) = (wallet_at(&dir), wallet_at(&dir), wallet_at(&dir));
        let one = new_account_saved(&mut register_one, true).unwrap();
        let two = new_account_saved(&mut register_two, true).unwrap();
        // The long one saves its old copy at its end.
        save_wallet(&mut shield).unwrap();
        // A fourth, started before all that, makes one too.
        let mut late = wallet_at(&dir);
        let three = new_account_saved(&mut wallet_at(&dir), true).unwrap();
        let four = new_account_saved(&mut late, true).unwrap();
        let made = [one, two, three, four];
        assert_eq!(made.iter().collect::<std::collections::BTreeSet<_>>().len(), 4, "each its own account: {made:?}");
        let saved = saved_private(&dir);
        assert!(made.iter().all(|id| saved.contains(id)), "every account made is still in the wallet: {made:?} vs {saved:?}");
        assert_eq!(saved.len(), before + 4);
    }

    /// An imported account's key survives a process that loaded the wallet before the import and
    /// saves after it (review 2026-11-19: a stale `save_wallet` dropped it; imported keys can't be
    /// made again from the phrase).
    #[test]
    fn an_imported_key_survives_a_stale_process_saving_after_the_import() {
        let dir = crate::test_support::TempDir::new("wallet-import");
        std::fs::write(dir.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
        let (first, _) = WalletCore::<SequencerClient>::new_init_storage(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").unwrap();
        first.store_persistent_data().unwrap();
        // A long process (a balance read, a move to private) loads first.
        let mut stale = wallet_at(&dir);
        // Another imports a key and saves.
        let mut importer = wallet_at(&dir);
        let key = lee::signature::PublicAccountSecret::new([0x5e; 32]);
        let id = lee::signature::public_account_id(&key);
        importer.storage_mut().key_chain_mut().add_imported_public_account(key);
        save_wallet(&mut importer).unwrap();
        // The stale one saves its older copy: the imported key is kept, with its key.
        save_wallet(&mut stale).unwrap();
        let after = wallet_at(&dir);
        assert!(after.get_account_initial_key(id).is_some(), "the imported key is still in the wallet");
        assert!(after.storage().key_chain().public_account_ids().any(|(found, at)| found == id && at.is_none()), "still as imported");
    }
}

#[cfg(test)]
mod job_ties_and_failed_reads {
    use super::*;
    use clap::Parser as _;

    /// register-public-never-lands-on-a-slow-prover: on the Mini a private commit's proof took
    /// 10.5 minutes, past the 10-minute window after its claimed time, so the chain dropped
    /// it every time. The claimed time now moves later by the last proof's time, less half a
    /// window, so a proof up to five minutes faster or slower than last time still lands.
    #[test]
    fn a_slow_prover_claims_a_later_time() {
        let window = TIME_WINDOW_MS;
        assert_eq!(proving_lead(None), 0, "nothing measured yet: the chain's time");
        assert_eq!(proving_lead(Some(60_000)), 0, "a fast proof needs no lead");
        let mini = 630_000;
        let lead = proving_lead(Some(mini));
        assert_eq!(lead, mini - window / 2);
        // The proof arrives `mini` after the time was read: inside [lead, lead + window).
        assert!(lead <= mini && mini < lead + window);
        for proof in [mini - window / 2, mini + window / 2 - 1] {
            assert!(lead <= proof && proof < lead + window, "a proof of {proof} ms lands");
        }
        assert_eq!(proving_lead(Some(u64::MAX)), 60 * 60 * 1000, "the lead has a ceiling");
        let saved: Defaults = serde_json::from_str(r#"{"public":null,"private":null,"proof_ms":630000}"#).expect("parses");
        assert_eq!(saved.proof_ms, Some(mini));
        let old: Defaults = serde_json::from_str(r#"{"public":null,"private":null}"#).expect("an old file parses");
        assert_eq!(old.proof_ms, None);
    }

    /// then-public-survives-refused-register: a refused `names register vpubname --public`
    /// left vpubname queued to be made public, so a later plain `names register vpubname`
    /// would have been made public. The request now belongs to the registration that asks.
    #[test]
    fn a_request_to_make_a_name_public_goes_with_its_registration() {
        let mut defaults = Defaults::default();
        // Left queued by an older CLI's refused registration: a refusal clears it.
        defaults.then_public.push("vpubname".to_owned());
        defaults.registration_failed("vpubname");
        assert!(defaults.then_public.is_empty());
        // A plain registration is private, and clears any request left from before.
        defaults.then_public.push("vpubname".to_owned());
        defaults.public_failed.insert("vpubname".to_owned(), "stopped".to_owned());
        defaults.registered("vpubname", false);
        assert!(defaults.then_public.is_empty() && defaults.public_failed.is_empty());
        assert_eq!(defaults.names, ["vpubname"]);
        // Registered as asked to be public: kept until it is, for `names mine`; making it
        // public stopping after the registration keeps it for `names make-public`.
        defaults.registered("other", true);
        defaults.public_failed.insert("other".to_owned(), "stopped".to_owned());
        defaults.registration_failed("other");
        assert_eq!(defaults.then_public, ["other"]);
        assert!(defaults.public_failed.contains_key("other"));
        // public-request-lost-when-registration-fails-after-commit: a `--public` registration
        // that committed and then failed keeps its request with the commitment it resumes.
        defaults.then_public.push("vpubr".to_owned());
        defaults.pending.insert("vpubr".to_owned(), Pending { owner: String::new(), secret: String::new(), made: 0, public: false, failed: None });
        defaults.registration_failed("vpubr");
        assert!(defaults.then_public.contains(&"vpubr".to_owned()));
        // Once nothing is left to resume, a failure takes the request with it.
        defaults.pending.remove("vpubr");
        defaults.registration_failed("vpubr");
        assert!(!defaults.then_public.contains(&"vpubr".to_owned()));
    }

    /// The registration that finishes in the background makes the name public only when the
    /// one that started it asked, by its own argument, never by a queue in names.json.
    #[test]
    fn the_background_finish_carries_its_own_request() {
        let owner = AccountId::new([5; 32]);
        let plain = finisher_args("vpubname", owner, 1, false);
        assert_eq!(plain, ["register", "vpubname", "--owner", &owner.to_string(), "--term", "1y", "--wait"]);
        let public = finisher_args("vpubname", owner, 2, true);
        assert_eq!(public.last().map(String::as_str), Some("--public"));
        assert_eq!(public[5], "5y");
        // What the finisher is started with parses as the command it is.
        let parsed = Cli::try_parse_from(std::iter::once("names".to_owned()).chain(public)).expect("parses");
        assert!(matches!(parsed.command, Command::Register { public: true, wait: true, .. }));
    }

    /// 0.21.16: the module runs a registration as two short jobs (commit, then a resumed
    /// `--wait` once the commitment is old enough), so nothing holds the wallet in between.
    #[test]
    fn commit_only_parses_and_refuses_wait_with_it() {
        let owner = AccountId::new([5; 32]).to_string();
        let parsed = Cli::try_parse_from(["names", "register", "--owner", &owner, "--term=1y", "--commit-only", "--", "alice"]).expect("parses");
        assert!(matches!(parsed.command, Command::Register { commit_only: true, wait: false, .. }));
        assert!(Cli::try_parse_from(["names", "register", "--commit-only", "--wait", "--", "alice"]).is_err(), "one or the other");
    }

    /// setup-unreachable-says-holds-0: with the sequencer unreachable, `names setup` said
    /// "holds 0; send it at least …" of an account holding 86,000,000.
    #[test]
    fn setup_says_a_failed_read_failed_never_0() {
        let public = AccountId::new([5; 32]);
        let failed = setup_short(public, Some(Err("could not reach the sequencer")), 14_000_000).expect_err("a failed read");
        let failed = failed.to_string();
        assert!(failed.contains("could not be read (could not reach the sequencer)") && failed.contains("nothing was moved"), "{failed}");
        assert!(!failed.contains("holds 0"), "{failed}");
        let short = setup_short::<String>(public, Some(Ok(1_000)), 14_000_000).expect("read").expect("short");
        assert!(short.contains("holds 1,000; send it at least 14,000,000"), "{short}");
        assert_eq!(setup_short::<String>(public, Some(Ok(14_000_000)), 14_000_000).expect("read"), None);
        // Accounts only: nothing is read, nothing can fail.
        assert_eq!(setup_short::<String>(public, None, 0).expect("nothing read"), None);
    }
}

#[cfg(test)]
mod register_public_tests {
    use super::queue_public;

    /// then-public-stays-queued-after-a-refused-register-public (2026-11-09 verifier, defect 2):
    /// `register vpubname --public` was refused before its commitment and left vpubname
    /// queued, so the next plain `register vpubname` was planned, and would have finished, as
    /// a public one. Now only a commitment queues it, and a new plain one clears it.
    #[test]
    fn a_new_plain_commitment_clears_a_queue_left_by_a_refused_public_one() {
        // What an older names left behind after the refused --public.
        let mut queued = vec!["vpubname".to_owned(), "other".to_owned()];
        queue_public(&mut queued, "vpubname", false, true);
        assert_eq!(queued, ["other"]);
        // A fresh --public commitment queues it, once.
        queue_public(&mut queued, "vpubname", true, true);
        queue_public(&mut queued, "vpubname", true, true);
        assert_eq!(queued, ["other", "vpubname"]);
    }

    #[test]
    fn a_resumed_registration_keeps_what_its_commitment_asked() {
        // The background `names register <name> --wait` that finishes a --public registration
        // passes no --public: it must still make the name public after the reveal.
        let mut queued = vec!["pubname".to_owned()];
        queue_public(&mut queued, "pubname", false, false);
        assert_eq!(queued, ["pubname"]);
        // A plain one resumed stays plain; --public on resuming asks for it now.
        let mut queued = Vec::new();
        queue_public(&mut queued, "plain", false, false);
        assert!(queued.is_empty());
        queue_public(&mut queued, "plain", true, false);
        assert_eq!(queued, ["plain"]);
    }
}

#[cfg(test)]
mod address_tests {
    use super::*;

    /// Jef's rule (2026-11-21): a registered name is an address. A public holder's account is
    /// written into its profile when missing; a private holder's never is (it would unmask
    /// it); an account already there is kept.
    #[test]
    fn a_public_holders_account_is_written_and_a_private_one_never() {
        let holder = AccountId::new([0x61; 32]);
        let mut profile = Profile { name: "jef".to_owned(), ..Profile::default() };
        assert!(complete_account(&mut profile, holder, false));
        assert_eq!(profile.account, Some([0x61; 32]));
        assert!(!complete_account(&mut profile, AccountId::new([0x62; 32]), false), "an account already there stays");
        assert_eq!(profile.account, Some([0x61; 32]));
        let mut private = Profile { name: "anon".to_owned(), ..Profile::default() };
        assert!(!complete_account(&mut private, holder, true));
        assert_eq!(private.account, None, "a private holder is never published");
    }
}

#[cfg(test)]
mod registration_need_tests {
    use super::registration_need;

    fn quote(exec: u64, stor: u64) -> sequencer_service_rpc::FeeStateQuote {
        sequencer_service_rpc::FeeStateQuote {
            height: 7,
            base_fee_exec: exec,
            base_fee_stor: stor,
            next_base_fee_exec_floor: exec,
            next_base_fee_exec_ceiling: exec + 1,
            next_base_fee_stor_floor: stor,
            next_base_fee_stor_ceiling: stor + 1,
            max_gas_exec: fee_core::market::MAX_GAS_EXEC,
            max_gas_stor: fee_core::market::MAX_GAS_STOR,
        }
    }

    /// 24 Nov: an account of 2,195,104 committed to a name with a 1,000,000 deposit, and after
    /// the 15 minutes its reveal was refused: it held 2,427,426 for the fee. The check before
    /// the commit now asks for at least that much, and refuses such an account up front.
    #[test]
    fn a_public_registration_needs_the_deposit_and_both_fees_before_its_commit() {
        let need = registration_need(&quote(8, 8), 1_000_000, true);
        assert!(need > 1_000_000 + 2_427_426, "{need}");
        assert!(need < 6_000_000, "{need}");
        assert!(2_195_104 < need);
        // An admin's registration has no deposit, but still pays both fees.
        assert!(registration_need(&quote(8, 8), 0, true) > 2_427_426);
        // No proving tool: 1,000,000 + (23,214 + 1,512) × 8 + (945,000 + 1,512) × 9.
        assert_eq!(registration_need(&quote(8, 8), 1_000_000, false), 9_716_416);
    }
}

#[cfg(test)]
mod commit_public_tests {
    use super::*;

    #[test]
    fn pending_serde_defaults_missing_public_to_false_and_round_trips_true() {
        // Pending entries written before v0.4.0 omit `public` and must keep the 15-minute wait.
        let legacy: Pending = serde_json::from_str(
            r#"{"owner":"CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk","secret":"aa","made":1000}"#,
        )
        .expect("legacy Pending decodes");
        assert!(!legacy.public);
        assert_eq!(commit_wait_ms(legacy.public), MIN_COMMIT_AGE_MS);
        assert_eq!(commit_window_ms(legacy.public), TIME_WINDOW_MS);

        let public_pending = Pending {
            owner: legacy.owner.clone(),
            secret: legacy.secret.clone(),
            made: 2_000,
            public: true,
            failed: None,
        };
        let encoded = serde_json::to_string(&public_pending).expect("encodes");
        let decoded: Pending = serde_json::from_str(&encoded).expect("decodes");
        assert!(decoded.public);
        assert_eq!(commit_wait_ms(decoded.public), PUBLIC_MIN_COMMIT_AGE_MS);
        assert_eq!(commit_window_ms(decoded.public), PUBLIC_TIME_WINDOW_MS);
    }

    #[test]
    fn commit_public_wait_window_and_gas_accounting() {
        assert_eq!(commit_wait_ms(true), 5 * 60 * 1000);
        assert_eq!(commit_wait_ms(false), 15 * 60 * 1000);
        assert_eq!(commit_window_ms(true), 60 * 1000);
        assert_eq!(commit_window_ms(false), 10 * 60 * 1000);

        let public_commit = Instruction::CommitPublic { commitment: [0xC0; 32], now: 1_000 };
        let private_commit = Instruction::Commit { commitment: [0xC0; 32], now: 1_000 };
        assert_eq!(call_cycles(&public_commit), COMMIT_CYCLES);
        assert_eq!(call_cycles(&public_commit), call_cycles(&private_commit));

        let limit = gas_limit_for(call_cycles(&public_commit));
        assert_eq!(limit, 34_821);
        assert!(max_fee_for(limit) > 0);
    }
}

#[cfg(test)]
mod pay_address_against_lez {
    /// The initial key's account check is LEZ v0.4.1's own `AccountId::for_initial_key`: real
    /// LEZ initial keys (as `wallet account get --keys` prints them) give their IDs both ways.
    #[test]
    fn the_payment_address_hash_is_lez_s_for_initial_key() {
        for (key_hex, want) in [
            (
                "00c3b6b9fdc006ef7f069b42b876fdea0dd30acfbc5d004097bf8606bc05c25392",
                "7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo",
            ),
            (
                "0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2",
                "Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA",
            ),
        ] {
            let key: lee_core::signing_key::SigningKeyState = key_hex.parse().expect("an initial key");
            let lez = lee_core::account::AccountId::for_initial_key(&key).expect("an account");
            assert_eq!(lez.to_string(), want);
            let bytes: [u8; 33] = hex::decode(key_hex).unwrap().try_into().unwrap();
            assert_eq!(crate::pay_address::key_account(&bytes), *lez.value());
            let bare = crate::pay_address::parse_recipient(key_hex).expect("bare initial key parses");
            assert_eq!(bare.public_account_id().as_deref(), Some(want));
            assert!(matches!(bare, crate::pay_address::Recipient::InitialKey(_)));
            let address = crate::pay_address::encode_from_key_hex(key_hex, None).expect("an address");
            assert_eq!(address, format!("lezpay:{want}+{key_hex}"));
            let parsed = crate::pay_address::parse(&address).expect("parses back");
            assert_eq!(parsed.account, *lez.value());
            // One changed key digit no longer names the account: refused.
            let bad = format!("lezpay:{want}+{}1", &key_hex[..65]);
            assert!(crate::pay_address::parse(&bad).is_err());
        }
    }
}

#[cfg(test)]
mod transfer_args_tests {
    /// 0.19.5 (live-pay on the official testnet): `wallet auth-transfer send` refuses `--to` with
    /// `--to-initial-key`. An unseen account by its key alone, a seen one by `--to` alone.
    #[test]
    fn the_recipient_is_named_one_way_only() {
        let to: lee_core::account::AccountId = "7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo".parse().unwrap();
        let key = "00c3b6b9fdc006ef7f069b42b876fdea0dd30acfbc5d004097bf8606bc05c25392";
        let s = |v: &[&str]| v.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            super::transfer_args("Public/Payer", &to, Some(key), 100_000),
            s(&["auth-transfer", "send", "--from=Public/Payer", &format!("--to-initial-key={key}"), "--amount=100000"])
        );
        assert_eq!(
            super::transfer_args("Public/Payer", &to, None, 100_000),
            s(&["auth-transfer", "send", "--from=Public/Payer", "--to=Public/7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo", "--amount=100000"])
        );
        // `names wallet auth-transfer send --to lezpay:…` becomes the key alone, both flag forms.
        let address = format!("lezpay:7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo+{key}");
        let (inline, bare_inline) = super::prepare_wallet_transfer_args(s(&["auth-transfer", "send", "--from=Public/Payer", &format!("--to={address}"), "--amount=5"])).unwrap();
        assert_eq!(bare_inline, None);
        assert_eq!(inline, s(&["auth-transfer", "send", "--from=Public/Payer", &format!("--to-initial-key={key}"), "--amount=5"]));
        assert!(!inline.iter().any(|a| a == "--to" || a.starts_with("--to=")), "{inline:?}");
        let (spaced, bare_spaced) = super::prepare_wallet_transfer_args(s(&["auth-transfer", "send", "--from", "Public/Payer", "--to", &address, "--amount", "5"])).unwrap();
        assert_eq!(bare_spaced, None);
        assert_eq!(spaced, s(&["auth-transfer", "send", "--from", "Public/Payer", "--to-initial-key", key, "--amount", "5"]));
        assert!(!spaced.iter().any(|a| a == "--to" || a.starts_with("--to=")), "{spaced:?}");
        // Bare 66-hex initial key in `--to` also becomes `--to-initial-key` alone, both flag forms.
        let key2 = "0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2";
        let (bare_k_inline, bare_k_id) = super::prepare_wallet_transfer_args(s(&["auth-transfer", "send", "--from=Public/Payer", &format!("--to={key2}"), "--amount=5"])).unwrap();
        assert_eq!(bare_k_id, None);
        assert_eq!(bare_k_inline, s(&["auth-transfer", "send", "--from=Public/Payer", &format!("--to-initial-key={key2}"), "--amount=5"]));
        let (bare_k_spaced, _) = super::prepare_wallet_transfer_args(s(&["auth-transfer", "send", "--from", "Public/Payer", "--to", &key2.to_ascii_uppercase(), "--amount", "5"])).unwrap();
        assert_eq!(bare_k_spaced, s(&["auth-transfer", "send", "--from", "Public/Payer", "--to-initial-key", key2, "--amount", "5"]));
        // A bare Public/<id> keeps --to alone (never --to-initial-key) and reports the ID for seen-check.
        let (seen_args, bare_id) = super::prepare_wallet_transfer_args(s(&[
            "auth-transfer",
            "send",
            "--from=Public/Payer",
            "--to=Public/7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo",
            "--amount=5",
        ]))
        .unwrap();
        assert_eq!(bare_id.as_deref(), Some("7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo"));
        assert_eq!(
            seen_args,
            s(&["auth-transfer", "send", "--from=Public/Payer", "--to=Public/7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo", "--amount=5"])
        );
    }
}

#[cfg(test)]
mod bridge_plan_tests {
    /// 0.19.5 (#6): `names bridge` reads both integer and decimal-string note values and refuses
    /// deposits whose remaining notes cannot cover `max_fee` before `--yes`.
    #[test]
    fn bridge_notes_accept_string_and_number_values_and_check_fee_reserve() {
        let key = "ab".repeat(32);
        let wallet = serde_json::json!({
            "notes": {
                "11".repeat(32): 500_000,
                "22".repeat(32): "1000000",
                "33".repeat(32): "not-a-number"
            }
        });
        let notes = super::bridge_notes(&wallet).expect("notes object");
        assert_eq!(notes.len(), 2);
        let held: u128 = notes.iter().map(|(_, v)| *v).sum();
        assert_eq!(held, 1_500_000);
        // Depositing 1,500,000 leaves 0 < 100,000: refused with "Nothing was sent."
        let short = super::bridge_fee_shortfall(&key, held, 1_500_000, 100_000).expect("fee shortfall");
        assert!(short.contains("keeps 0 outside this deposit") && short.ends_with("Nothing was sent."), "{short}");
        // Depositing 1,000,000 leaves 500,000 >= 100,000: allowed.
        assert_eq!(super::bridge_fee_shortfall(&key, held, 1_000_000, 100_000), None);
    }
}


#[cfg(test)]
mod retry_tests {
    #[test]
    fn dropped_connections_are_asked_again_answers_are_not() {
        let reset = anyhow::anyhow!("Connection reset by peer (os error 54)").context("connection error").context("client error (SendRequest)");
        assert!(super::is_dropped_connection(&reset));
        assert!(!super::is_dropped_connection(&anyhow::anyhow!("chunktest is not registered")));
        assert!(!super::is_dropped_connection(&anyhow::anyhow!("the chain clock account is empty")));
    }
}

#[cfg(test)]
mod old_wallet_tests {
    #[test]
    fn old_wallet_storage_is_explained() {
        let error = anyhow::anyhow!("missing field `secret` at line 49 column 11")
            .context("Failed to parse storage file")
            .context("Failed to load storage from /h/.lee/wallet/storage.json");
        let shown = format!("{:#}", super::old_wallet_hint(error));
        assert!(shown.starts_with("The wallet in "), "{shown}");
        assert!(shown.contains("LEE_WALLET_HOME_DIR=~/.lee/wallet-041") && shown.contains("missing field `secret`"), "{shown}");
        let other = format!("{:#}", super::old_wallet_hint(anyhow::anyhow!("sequencer refused")));
        assert_eq!(other, "sequencer refused");
    }

    #[test]
    fn serve_page_rejects_control_characters_in_content_type() {
        assert_eq!(
            super::safe_content_type("text/html; charset=utf-8"),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            super::safe_content_type("text/html\r\n\r\n<script>"),
            "application/octet-stream"
        );
        assert_eq!(
            super::safe_content_type("text/plain\nX-Injected: 1"),
            "application/octet-stream"
        );
        assert_eq!(
            super::safe_content_type("text/plain\0"),
            "application/octet-stream"
        );
        assert_eq!(super::safe_content_type(""), "application/octet-stream");
    }
}
