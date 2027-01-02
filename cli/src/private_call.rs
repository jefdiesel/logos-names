//! `names module private-call plan|send`: a mini-app's privacy-preserving call, from one of
//! this wallet's private accounts across several programs (Wallet Provider SDK,
//! `propose_private_call`; docs/wallet/BRIDGE-SDK.md).
//!
//! The wallet never trusts what the app says a call does. `plan` works it out:
//!
//! 1. **The wallet's own dry run** (`send_tx_with_pre_check` with the wallet in dry-run mode):
//!    the exact transaction the wallet would prove, simulated as the circuit runs it, public
//!    and private parts. A call it refuses is refused here. It also gives the public cycles,
//!    the fee at the chain's head, the reserve the proof holds and the fee payer.
//! 2. **An open replay for the effects**: the same root call run by LEE's own public executor
//!    (`ValidatedStateDiff::from_fee_settlement_invocation`, which takes an authorization set
//!    instead of signatures) on a scratch state holding the programs, the public accounts as the
//!    chain has them now, and the private account as this wallet holds it, with the credits
//!    waiting for it added. Programs can't tell a private actor from a public one (they see the
//!    same pre-state, message, sender and authorization), so what the replay does to each
//!    account is what the proof will do. Asynchronous messages to the account or its declared
//!    one-time addresses stay as publications here; in the proof the wallet receives them
//!    (`select` in the wallet's `send_proven`), so their credits are added to the account.
//!    Anything the replay can't run, or a message to the account it can't read, is refused.
//!
//! The report (one `{"report": …}` line) lists the account's balances before and after (LEZ
//! and tokens of the programs it is told are token programs), the data it keeps for other
//! programs, every public account's change, the one-time addresses that receive, whether the
//! account's ID shows in the public state or events left behind, the fee, and a digest of the
//! effects. `send` plans again, refuses unless the digest is the one the person approved,
//! checks that the proof starts from the states it simulated, then proves and sends.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context as _, Result, anyhow, bail};
use lee::{
    Account, Authority, GenesisBuilder, ValidatedStateDiff,
    privacy_preserving_transaction::circuit::ProgramCatalog,
    program::Program,
};
use lee_core::{
    EncryptedNote, RecoveryBinding,
    account::{AccountId, Actor},
    native_token::{self, decode_balance},
    program::{PdaSeed, Publication},
};
use sha2::{Digest as _, Sha256};
use wallet::{
    AccountIdentity, AccountMention, AsyncDelivery, DryRunReport, ExecutionFailureKind, FeeParams,
    account::AccountIdWithPrivacy,
};

use crate::{Client, parse_account};
use sequencer_service_rpc::RpcClient as _;

/// What the module sends: the call as `provider_private::cli_input` writes it.
#[derive(serde::Deserialize)]
pub struct CallInput {
    account: String,
    /// Optional `Public/<id>` of this wallet that signs the root call and pays the fee
    /// (for example a Vest claim into a private account).
    #[serde(default)]
    signer: Option<String>,
    programs: Vec<String>,
    #[serde(default)]
    accounts: Vec<serde_json::Value>,
    message: String,
    #[serde(default)]
    openings: Vec<String>,
    #[serde(default)]
    fee_payer: Option<String>,
    #[serde(default)]
    expect_digest: Option<String>,
    /// The fee's "at most" the person approved (the plan report's `fee.at_most`, which the
    /// Basecamp module passes back on send). The send refuses before proving when the fee at
    /// the chain's head is above it (rfp-022 docs/privacy-m5/repeat-claimers.md, review 4).
    #[serde(default)]
    approved_at_most: Option<String>,
    /// Programs whose actor states are read as the wallet's token program's (same messages and
    /// state as `wallet-tokens/`, which the RFP-022 bridge's token program shares).
    #[serde(default)]
    token_programs: Vec<String>,
    /// Token definitions named in the request's `declared` credits/debits (base58), used to
    /// recognize token holdings even when their token program isn't registered as a token source.
    #[serde(default)]
    declared_tokens: Vec<String>,
}

/// One declared actor mention in a checked private call.
struct Mentioned {
    actor: Actor,
    mention: AccountMention,
    own: bool,
    authorizes: bool,
    with_openings: bool,
}

/// How the transaction's fee is paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeePayerMode {
    /// The private account itself pays.
    Account(AccountId),
    /// Any private account of the wallet pays (`None` to `send_tx_with_pre_check`).
    Wallet,
    /// The public `signer` account pays via `FeeParams::payer = Some(Public(signer))`.
    Signer(AccountId),
}

/// A checked call.
struct Call {
    account: AccountId,
    signer: Option<AccountId>,
    programs: Vec<AccountId>,
    /// Declared mentions, the root first.
    mentions: Vec<Mentioned>,
    message: Vec<u8>,
    openings: Vec<[u8; 32]>,
    fee_payer: FeePayerMode,
    token_programs: Vec<AccountId>,
    declared_tokens: BTreeSet<AccountId>,
}

/// What `plan` found.
pub struct Plan {
    pub report: serde_json::Value,
    pub digest: String,
    /// The private account's actor states the replay started from, by program.
    own_pre: BTreeMap<AccountId, Vec<u8>>,
}

fn hex32(text: &str, what: &str) -> Result<[u8; 32]> {
    let bytes = hex::decode(text.trim().trim_start_matches("0x")).with_context(|| format!("{what} is not hex"))?;
    bytes.try_into().map_err(|_| anyhow!("{what} is 32 bytes"))
}

fn native_program() -> AccountId {
    native_token::NATIVE_TOKEN_PROGRAM_ID
}

/// Blocks of base-fee climb a private call's fee reserve is priced for: none, so every private
/// call reserves the fee at the chain's head. An account that holds no LEZ before the call (a
/// first bridge claim, paid from the claim's own sponsor credit) can't reserve more: the LEZ rc3
/// wallet caps the reserve at what the payer holds before the call (`lez/wallet/src/lib.rs:1808`).
/// With the wallet's default 5 blocks an account that already held LEZ reserved 13/8 of it, and
/// the reserve is published, so a repeat claim was told from a first one (rfp-022
/// `docs/privacy-m5/repeat-claimers.md`). The cost is a first claim's: a base fee that rises
/// before inclusion makes the wallet price and prove again (up to twice), or the call is dropped.
pub const PRIVATE_CALL_FEE_HEADROOM_BLOCKS: u64 = 0;

/// The "at most" a private call's sheet shows and the send holds to: the fee after the wallet's
/// configured headroom of full blocks (`fees::private_running`, the wallet's own climb), never
/// below what is reserved or the fee at the head.
pub fn approved_ceiling(quote: &sequencer_service_rpc::FeeStateQuote, configured_blocks: u64, cycles: u64, reserve: u128, about: u128) -> u128 {
    crate::fees::private_running(quote, configured_blocks, cycles).at_most.max(reserve).max(about)
}

/// Before proving: the fee at the chain's head now must still be within what the person
/// approved. A plain refusal otherwise; nothing is proven, sent or spent, and no claim is used up.
pub fn within_approved(approved: Option<&str>, head_now: u128) -> Result<(), String> {
    let Some(text) = approved.map(str::trim).filter(|t| !t.is_empty()) else { return Ok(()) };
    let cap: u128 = text.parse().map_err(|_| "refused: the approved fee is not a number; nothing was proven or sent. Ask again.".to_owned())?;
    if head_now > cap {
        return Err(format!(
            "refused: the chain's fee rose to {head_now} since you approved at most {cap}; nothing was proven or sent, nothing was spent, and the claim or burn can be asked again."
        ));
    }
    Ok(())
}

/// After the send: a plain line when the wallet reserved more than was approved (it priced again
/// while the proof was made, because the chain's fee rose). The fee charged is the fee at
/// inclusion; the rest of the reserve comes back.
pub fn declared_fee_line(approved: Option<&str>, reserve: u128) -> Option<String> {
    let cap: u128 = approved?.trim().parse().ok()?;
    (reserve > cap).then(|| format!(
        "note: the chain's fee rose while the proof was made, so the wallet proved it again and reserved {reserve}, more than the {cap} you approved; what isn't charged comes back"
    ))
}

/// What a private call's confirm step ends with when the wait for its block ends without it.
/// It may still land (deal-room spike S6: it landed 3 minutes after 0.21.19 said "the
/// transaction was not applied ... Nothing was spent ... ask again"), so this is
/// [`crate::NotSeenYet`] with a word on why a private call can take long, never "not applied"
/// or "ask again" (0.21.20). A revert keeps its own words: its fee was charged.
pub fn private_confirm_error(error: anyhow::Error) -> anyhow::Error {
    if crate::may_still_land(&error) {
        error.context(format!("{}: the private call was sent; a private call can take 15 minutes or more to land, and it must not be sent again while it may", crate::NOT_SEEN_YET))
    } else {
        error
    }
}

/// Puts the wallet's headroom back to its configured value after a private call. Only the
/// headroom is touched, so a fee payer or refund target set on this wallet (`set_private_fee_payer`)
/// stays as it was.
fn restore_fee_headroom<C: wallet::WalletSequencerClient>(wallet: &mut wallet::WalletCore<C>) {
    let configured = wallet.config().fee_headroom_blocks;
    wallet.set_fee_headroom_blocks(configured);
}

/// The fee settings a private call is priced with, as `FeeParams`. When `signer` is `Some`,
/// pins the public signer as fee payer alongside the 0-block headroom; otherwise touches only
/// the headroom.
pub fn private_call_fee_params_for(signer: Option<AccountId>) -> FeeParams {
    FeeParams {
        payer: signer.map(AccountIdWithPrivacy::Public),
        headroom_blocks: Some(PRIVATE_CALL_FEE_HEADROOM_BLOCKS),
        ..FeeParams::default()
    }
}

/// Applies the fee settings for `fee_payer` before a dry run or send.
fn apply_fee_params<C: wallet::WalletSequencerClient>(wallet: &mut wallet::WalletCore<C>, fee_payer: FeePayerMode) {
    match fee_payer {
        FeePayerMode::Signer(signer) => wallet.set_fee_params(private_call_fee_params_for(Some(signer))),
        FeePayerMode::Account(_) | FeePayerMode::Wallet => wallet.set_fee_headroom_blocks(PRIVATE_CALL_FEE_HEADROOM_BLOCKS),
    }
}

/// Restores the wallet's fee settings after a dry run or send.
fn restore_fee_params<C: wallet::WalletSequencerClient>(wallet: &mut wallet::WalletCore<C>, fee_payer: FeePayerMode) {
    match fee_payer {
        FeePayerMode::Signer(_) => {
            let configured = wallet.config().fee_headroom_blocks;
            wallet.set_fee_params(FeeParams { headroom_blocks: Some(configured), ..FeeParams::default() });
        }
        FeePayerMode::Account(_) | FeePayerMode::Wallet => restore_fee_headroom(wallet),
    }
}

/// The fee settings a private call is priced with, as `FeeParams` (the test below checks that only
/// the headroom differs from the defaults; the calls above set just the headroom).
#[cfg(test)]
fn private_call_fee_params() -> FeeParams {
    private_call_fee_params_for(None)
}

/// `native` (or `LEZ`) or a program ID.
fn program_of(text: &str) -> Result<AccountId> {
    match text.trim() {
        "native" | "LEZ" => Ok(native_program()),
        other => parse_account(other.strip_prefix("Public/").unwrap_or(other)).map_err(|error| anyhow!(error)),
    }
}

/// What a dry run reported, read directly from `ExecutionFailureKind::DryRun(report)`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DryRunSummary {
    cycles: u128,
    about: u128,
    reserve: u128,
    payer: AccountId,
    payer_public: bool,
    revert_reason: Option<String>,
}

trait OptU128 {
    fn as_opt_u128(self) -> Option<u128>;
}
impl OptU128 for u128 {
    fn as_opt_u128(self) -> Option<u128> {
        Some(self)
    }
}
impl OptU128 for Option<u128> {
    fn as_opt_u128(self) -> Option<u128> {
        self
    }
}

trait FeePayerId {
    fn payer_account(&self) -> Option<AccountId>;
}
impl FeePayerId for lee::FeeDeclaration {
    fn payer_account(&self) -> Option<AccountId> {
        Some(self.payer)
    }
}
impl FeePayerId for Option<lee::FeeDeclaration> {
    fn payer_account(&self) -> Option<AccountId> {
        self.as_ref().map(|fee| fee.payer)
    }
}

/// Extracts cycles, head fee, reserve, payer and revert reason from the wallet's `DryRunReport`.
fn read_dry_run_report(report: &DryRunReport, fallback_signer: Option<AccountId>) -> Result<DryRunSummary> {
    match report {
        DryRunReport::Public { fee, cycles, fee_at_head, reserve_at_head, revert_reason, .. } => {
            let text = report.to_string();
            let payer = fee
                .payer_account()
                .or_else(|| dry_text(&text, "fee payer").and_then(|t| parse_account(t.strip_prefix("Public/").unwrap_or(t)).ok()))
                .or(fallback_signer)
                .ok_or_else(|| anyhow!("the wallet's dry run named no fee payer"))?;
            let about = (*fee_at_head)
                .as_opt_u128()
                .or_else(|| dry_number(&text, "fee at head"))
                .ok_or_else(|| anyhow!("the wallet's dry run gave no fee"))?;
            let reserve = (*reserve_at_head)
                .as_opt_u128()
                .or_else(|| dry_number(&text, "reserve"))
                .unwrap_or(about);
            Ok(DryRunSummary {
                cycles: u128::from(*cycles),
                about,
                reserve,
                payer,
                payer_public: true,
                revert_reason: revert_reason.as_ref().map(ToString::to_string),
            })
        }
        DryRunReport::Private { .. } => {
            let text = report.to_string();
            let cycles = dry_number(&text, "public cycles").ok_or_else(|| anyhow!("the wallet's dry run gave no cycles"))?;
            let about = dry_number(&text, "fee at head").ok_or_else(|| anyhow!("the wallet's dry run gave no fee"))?;
            let reserve = dry_number(&text, "reserve").ok_or_else(|| anyhow!("the wallet's dry run gave no reserve"))?;
            let payer = dry_text(&text, "fee payer")
                .and_then(|t| parse_account(t.strip_prefix("Private/").unwrap_or(t)).ok())
                .ok_or_else(|| anyhow!("the wallet's dry run named no fee payer"))?;
            Ok(DryRunSummary {
                cycles,
                about,
                reserve,
                payer,
                payer_public: false,
                revert_reason: None,
            })
        }
    }
}

/// What a row of the plan adds to the digest: its change (`after - before`, signed) or its amount,
/// read as u128 so a balance at or above 2^127 isn't dropped (deep review A5); else whether it
/// changed.
fn digest_delta(row: &serde_json::Value) -> serde_json::Value {
    let parse = |key: &str| row[key].as_str().and_then(|t| t.parse::<u128>().ok());
    match (parse("before"), parse("after"), parse("amount")) {
        (Some(b), Some(a), _) if a >= b => serde_json::json!((a - b).to_string()),
        (Some(b), Some(a), _) => serde_json::json!(format!("-{}", b - a)),
        (_, _, Some(amount)) => serde_json::json!(amount.to_string()),
        _ => row["changed"].clone(),
    }
}

/// A number after `label:` in the wallet's dry-run lines (`  fee at head:    5723160`).
fn dry_number(text: &str, label: &str) -> Option<u128> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(label)?.trim_start_matches(':').trim();
        rest.split_whitespace().next()?.parse().ok()
    })
}

fn dry_text<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    text.lines().find_map(|line| Some(line.trim().strip_prefix(label)?.trim_start_matches(':').trim()))
}

/// Whether `needle` occurs in `haystack`.
/// `sha256("<program>::<Event>")[..8]`, the LEZ event selector convention.
fn event_selector(name: &str) -> [u8; 8] {
    let digest = Sha256::digest(name.as_bytes());
    let mut selector = [0; 8];
    selector.copy_from_slice(&digest[..8]);
    selector
}

/// Whether an event with `selector` names, in data bytes 32..64 (after its definition), the
/// sender its program was sent from: the token and NFT programs' `Transferred { definition,
/// from, to, .. }` (lez-programs `programs/{token,nft}/core/src/event.rs`, `from` is the credit's
/// envelope sender).
fn names_its_sender(selector: &[u8; 8]) -> bool {
    *selector == event_selector("token::Transferred") || *selector == event_selector("nft::Transferred")
}

/// What `event` makes public of the private account `account`, for `account_public` (0.21.20,
/// deal-room spike S2). The replay runs the private account as a public one, so a program it
/// sends to sees the account itself as the sender; the proof presents a private sender under a
/// fresh alias instead (the wallet's presenter always blinds a private account), so the chain
/// never sees the account there. Only that sender field is taken out, and only in the events
/// known to carry it; anything else that names the account still counts, so a call that really
/// publishes the ID (in a message, in an account's data, in any other event) is still flagged.
fn public_event_bytes(event: &lee_core::program::TransactionEvent, account: &AccountId) -> Vec<u8> {
    let mut event = event.clone();
    if names_its_sender(&event.event.selector) && event.event.data.get(32..64) == Some(account.value().as_slice()) {
        event.event.data[32..64].fill(0);
    }
    borsh::to_vec(&event).unwrap_or_default()
}

/// What a clear publication to a public address makes public of `account`: as
/// [`public_event_bytes`], its sender is the proof's alias when the replay shows the account
/// there; its recipient and message count as they are.
fn public_publication_bytes(body: &lee_core::program::MessageBody, account: &AccountId) -> Vec<u8> {
    let mut body = body.clone();
    if body.from.account_id == *account {
        body.from = Actor::new(AccountId::new([0; 32]), body.from.program_account_id);
    }
    borsh::to_vec(&body).unwrap_or_default()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
}

fn token_holdings(data: &[u8]) -> Option<BTreeMap<AccountId, u128>> {
    if data.is_empty() {
        return Some(BTreeMap::new());
    }
    if let Some(decoded) = token_core::TokenState::decode(data) {
        return match decoded {
            token_core::TokenState::Holdings(holdings) => Some(holdings.into_iter().collect()),
            token_core::TokenState::Definition(_) => None,
        };
    }
    use crate::tokens::TokenCodec as _;
    if token_supply(data).is_some() {
        return None;
    }
    crate::tokens::BridgeCodec.holdings(data).ok()
}

/// Decodes token holdings from `data`. Falls back to single-holding / untagged-map layouts
/// ONLY when a decoded definition ID matches `declared_tokens`, avoiding false positives on
/// arbitrary program data while still recognizing non-registered token programs.
fn token_holdings_with_declared(data: &[u8], declared_tokens: &BTreeSet<AccountId>) -> Option<BTreeMap<AccountId, u128>> {
    if let Some(holdings) = token_holdings(data) {
        return Some(holdings);
    }
    if declared_tokens.is_empty() {
        return None;
    }
    if data.len() == 48 {
        if let (Ok(def), Ok(amt)) = (<[u8; 32]>::try_from(&data[..32]), <[u8; 16]>::try_from(&data[32..48])) {
            let def_id = AccountId::new(def);
            if declared_tokens.contains(&def_id) {
                let mut map = BTreeMap::new();
                map.insert(def_id, u128::from_le_bytes(amt));
                return Some(map);
            }
        }
    }
    if data.len() == 49 && (data[0] == 0 || data[0] == 1) {
        if let (Ok(def), Ok(amt)) = (<[u8; 32]>::try_from(&data[1..33]), <[u8; 16]>::try_from(&data[33..49])) {
            let def_id = AccountId::new(def);
            if declared_tokens.contains(&def_id) {
                let mut map = BTreeMap::new();
                map.insert(def_id, u128::from_le_bytes(amt));
                return Some(map);
            }
        }
    }
    if let Ok(map) = borsh::from_slice::<BTreeMap<AccountId, u128>>(data) {
        if !map.is_empty() && map.keys().any(|def| declared_tokens.contains(def)) {
            return Some(map);
        }
    }
    None
}

/// Whether an own-account actor under `program` should be decoded as token holdings rather
/// than opaque data: true if `program` is a known token program OR either non-empty pre/post
/// state decodes as token holdings.
fn own_program_is_token(
    program: &AccountId,
    before: &[u8],
    after: &[u8],
    token_programs: &BTreeSet<AccountId>,
    declared_tokens: &BTreeSet<AccountId>,
) -> bool {
    token_programs.contains(program)
        || (!before.is_empty() && token_holdings_with_declared(before, declared_tokens).is_some())
        || (!after.is_empty() && token_holdings_with_declared(after, declared_tokens).is_some())
}

/// A token definition's name and supply, in the prototype's layout, the bridge token program's
/// (whose typed authority is a byte longer), or any `TokenState::Definition(Fungible { name, total_supply, .. })`
/// layout whose trailing fields differ (e.g. LEZ v0.4.1 token programs).
fn token_supply(data: &[u8]) -> Option<(String, u128)> {
    use crate::tokens::TokenCodec as _;
    if let Some(found) = crate::tokens::PrototypeCodec
        .definition(data)
        .or_else(|| crate::tokens::BridgeCodec.definition(data))
    {
        return Some((found.name, found.supply));
    }
    // Generic borsh prefix for `TokenState::Definition(TokenDefinition::Fungible { name, total_supply, .. })`:
    // tag 1 (Definition), tag 0 (Fungible), u32 LE name length (1..=64), UTF-8 name, u128 LE total_supply.
    if data.len() < 2 + 4 + 16 || data[0] != 1 || data[1] != 0 {
        return None;
    }
    let len = u32::from_le_bytes(data[2..6].try_into().ok()?) as usize;
    if len == 0 || len > 64 || data.len() < 6 + len + 16 {
        return None;
    }
    let name = std::str::from_utf8(&data[6..6 + len]).ok()?;
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    if cleaned.trim().is_empty() {
        return None;
    }
    let supply = u128::from_le_bytes(data[6 + len..6 + len + 16].try_into().ok()?);
    Some((cleaned.trim().to_owned(), supply))
}

/// Decodes only the token definition's name (`TokenState::Definition(Fungible { name, .. })`).
fn token_definition_name(data: &[u8]) -> Option<String> {
    if let Some((name, _)) = token_supply(data) {
        return Some(name);
    }
    if data.len() < 2 + 4 || data[0] != 1 || data[1] != 0 {
        return None;
    }
    let len = u32::from_le_bytes(data[2..6].try_into().ok()?) as usize;
    if len == 0 || len > 64 || data.len() < 6 + len {
        return None;
    }
    let name = std::str::from_utf8(&data[6..6 + len]).ok()?;
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

impl Client {
    fn checked_call(&self, input: &CallInput) -> Result<Call> {
        let text = input.account.trim();
        let Some(bare) = text.strip_prefix("Private/") else { bail!("a private call is made from a private account (Private/<id>)") };
        let account = parse_account(bare).map_err(|error| anyhow!(error))?;
        if self.wallet.resolve_private_account(account).is_none() {
            bail!("this wallet has no private account {text}");
        }
        let signer = match input.signer.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(signer_text) => {
                let Some(signer_bare) = signer_text.strip_prefix("Public/") else {
                    bail!("signer must be a public account (Public/<id>)");
                };
                let id = parse_account(signer_bare).map_err(|error| anyhow!(error))?;
                if self.wallet.get_account_initial_key(id).is_none() {
                    bail!("this wallet has no public account {signer_text}");
                }
                Some(id)
            }
            None => None,
        };
        let programs: Vec<AccountId> = input.programs.iter().map(|p| program_of(p)).collect::<Result<_>>()?;
        if programs.is_empty() || programs.len() > 4 || programs.contains(&native_program()) {
            bail!("a private call runs 1 to 4 programs, not the native token");
        }
        let openings: Vec<[u8; 32]> = input.openings.iter().map(|o| hex32(o, "an opening")).collect::<Result<_>>()?;
        let own = |program: AccountId, with_openings: bool, authorizes: bool| {
            let mut mention = self.signer(account).select_program_actor_state(program);
            if !authorizes {
                mention = mention.without_authorization();
            }
            if with_openings {
                mention.address_openings.extend(openings.iter().copied());
            }
            Mentioned { actor: Actor::new(account, program), mention, own: true, authorizes, with_openings }
        };
        let root = match signer {
            Some(signer_id) => Mentioned {
                actor: Actor::new(signer_id, programs[0]),
                mention: self.signer(signer_id).select_program_actor_state(programs[0]),
                own: false,
                authorizes: true,
                with_openings: false,
            },
            None => own(programs[0], false, true),
        };
        let mut mentions = vec![root];
        for entry in &input.accounts {
            // As the module writes it, every entry names its program; one that doesn't is the root's.
            let program = match entry["program"].as_str() {
                Some(text) => program_of(text)?,
                None => programs[0],
            };
            if program != native_program() && !programs.contains(&program) {
                bail!("{program} is not one of the call's programs");
            }
            if entry["actor"] == "account" {
                let authorizes = match entry.get("authorizes") {
                    None | Some(serde_json::Value::Null) => true,
                    Some(serde_json::Value::Bool(flag)) => *flag,
                    Some(_) => bail!("authorizes must be true or false"),
                };
                mentions.push(own(program, entry["openings"] == true, authorizes));
                continue;
            }
            if entry["actor"] == "signer" {
                let Some(signer_id) = signer else {
                    bail!("{{\"actor\": \"signer\"}} is only allowed when \"signer\" is set");
                };
                if entry["openings"] == true {
                    bail!("signer mentions do not take openings");
                }
                mentions.push(Mentioned {
                    actor: Actor::new(signer_id, program),
                    mention: self.signer(signer_id).select_program_actor_state(program),
                    own: false,
                    authorizes: true,
                    with_openings: false,
                });
                continue;
            }
            let id = match (entry["seed"].as_str(), entry["account"].as_str()) {
                (Some(seed), _) => {
                    let of = program_of(entry["of"].as_str().ok_or_else(|| anyhow!("a PDA names its program"))?)?;
                    if !programs.contains(&of) {
                        bail!("a PDA belongs to one of the call's programs");
                    }
                    let id = AccountId::for_public_pda(&of, &PdaSeed::new(hex32(seed, "a seed")?));
                    if let Some(given) = entry["account"].as_str() {
                        if parse_account(given).map_err(|error| anyhow!(error))? != id {
                            bail!("{given} is not that seed's PDA");
                        }
                    }
                    id
                }
                (None, Some(text)) => {
                    if text.starts_with("Private/") {
                        bail!("a private call reaches only its own private account");
                    }
                    parse_account(text.strip_prefix("Public/").unwrap_or(text)).map_err(|error| anyhow!(error))?
                }
                (None, None) => bail!("each account entry has \"account\", \"seed\" or \"actor\""),
            };
            if id == account {
                bail!("the private account is written {{\"actor\": \"account\"}}, never by its ID");
            }
            if signer == Some(id) {
                bail!("the signer is written {{\"actor\": \"signer\"}}, never by its ID");
            }
            // Never signed: only the explicit `signer` signs publicly.
            mentions.push(Mentioned {
                actor: Actor::new(id, program),
                mention: AccountIdentity::PublicNoSign(id).select_program_actor_state(program),
                own: false,
                authorizes: false,
                with_openings: false,
            });
        }
        if mentions.len() > 17 {
            bail!("a private call reaches at most 16 accounts besides its root");
        }
        let message = hex::decode(input.message.trim()).context("the message is not hex")?;
        let fee_payer = match input.fee_payer.as_deref().unwrap_or(if signer.is_some() { "signer" } else { "account" }) {
            "account" => FeePayerMode::Account(account),
            "wallet" => FeePayerMode::Wallet,
            "signer" => match signer {
                Some(signer_id) => FeePayerMode::Signer(signer_id),
                None => bail!("fee_payer \"signer\" requires \"signer\""),
            },
            other => bail!("fee_payer is account, wallet or signer, not {other}"),
        };
        let token_programs = input.token_programs.iter().map(|p| program_of(p)).collect::<Result<_>>()?;
        let declared_tokens = input.declared_tokens.iter().filter_map(|t| parse_account(t.trim()).ok()).collect();
        Ok(Call { account, signer, programs, mentions, message, openings, fee_payer, token_programs, declared_tokens })
    }

    /// Each program's bytecode, read from the chain (and checked against its image ID).
    async fn call_catalog(&self, programs: &[AccountId]) -> Result<Vec<(AccountId, Program)>> {
        let mut loaded = Vec::new();
        for program in programs {
            loaded.push((*program, self.program_at(*program, "LOGOS_NAMES_CALL_ELF_UNUSED", "names-call", "a called program").await?));
        }
        Ok(loaded)
    }

    /// See the module docs.
    pub async fn plan_private_call(&mut self, input: &CallInput) -> Result<Plan> {
        println!("phase: plan");
        // A private call is proved: a build that can't prove says so before anything else.
        crate::prover::to_prove()?;
        crate::prover::to_run()?;
        let call = self.checked_call(input)?;
        let catalog = self.call_catalog(&call.programs).await?;
        self.catch_up().await.context("could not catch the wallet up with the chain")?;

        // 1. The wallet's own dry run of the transaction it would prove.
        println!("phase: simulate");
        let wallet_mentions: Vec<AccountMention> = call.mentions.iter().map(|m| m.mention.clone()).collect();
        let programs: ProgramCatalog = catalog.iter().cloned().collect();
        let tx_fee_payer = match call.fee_payer {
            FeePayerMode::Account(id) => Some(id),
            FeePayerMode::Wallet | FeePayerMode::Signer(_) => None,
        };
        self.wallet.set_dry_run(true);
        apply_fee_params(&mut self.wallet, call.fee_payer);
        let dry = self
            .wallet
            .send_tx_with_pre_check(
                wallet_mentions,
                0,
                call.message.clone(),
                &programs,
                None,
                AsyncDelivery::default(),
                tx_fee_payer,
                |_| Ok(()),
            )
            .await;
        self.wallet.set_dry_run(false);
        restore_fee_params(&mut self.wallet, call.fee_payer);
        let summary = match dry {
            Err(ExecutionFailureKind::DryRun(report)) => read_dry_run_report(&report, call.signer)?,
            Err(error) => bail!("refused: the wallet's own simulation of this call fails: {error} ({error:?})"),
            Ok(_) => bail!("the wallet sent a transaction during a dry run; stop and check the wallet"),
        };
        let DryRunSummary { cycles, about, reserve, payer, payer_public, revert_reason } = summary;
        // The reserve is priced with no headroom (so a first and a repeat claim reserve the
        // same), which makes the dry run's own "headroom" the fee at the head. The "at most" the
        // person approves is the climb over the wallet's configured headroom instead, from a
        // fresh fee quote: a ceiling the send checks again before it proves (`within_approved`).
        let quote = self.wallet.client().get_fee_state().await.context("could not read the chain's fee state")?;
        let headroom = approved_ceiling(&quote, self.wallet.config().fee_headroom_blocks, u64::try_from(cycles).unwrap_or(u64::MAX), reserve, about);
        let payer_balance = if payer_public {
            Some(self.wallet.get_account_balance(payer).await.with_context(|| format!("could not read what Public/{payer} holds"))?)
        } else {
            None
        };

        // 2. The open replay.
        let own_account = self.wallet.get_account_private(call.account).map(|found| found.data).unwrap_or_default();
        let pending = self.wallet.owned_pending_messages().await.context("could not read the payments waiting for this wallet")?;
        let waiting: u128 = crate::credits_to(&pending, call.account).into_iter().map(|(_, value)| value).sum();
        let mut own_data = own_account.clone();
        if waiting > 0 {
            let native = own_data.native_balance().unwrap_or(0).saturating_add(waiting);
            own_data.set_actor_state(native_program(), native_token::encode_balance(native));
        }
        let mut accounts: BTreeMap<AccountId, lee_core::account::AccountData> = BTreeMap::new();
        for m in &call.mentions {
            if m.own {
                continue;
            }
            let state = self.actor_state_of(m.actor.account_id, m.actor.program_account_id).await?;
            accounts.entry(m.actor.account_id).or_default().set_actor_state(m.actor.program_account_id, state.into());
        }
        // Make sure the public signer's native balance is loaded even if it wasn't explicitly listed.
        if let Some(signer_id) = call.signer {
            let bal = match payer_balance.filter(|_| payer == signer_id) {
                Some(balance) => balance,
                None => self.wallet.get_account_balance(signer_id).await.with_context(|| format!("could not read what Public/{signer_id} holds"))?,
            };
            accounts
                .entry(signer_id)
                .or_default()
                .set_actor_state(native_program(), native_token::encode_balance(bal));
        }
        let aliases: Vec<AccountId> = call.openings.iter().map(|opening| call.account.blinded(opening)).collect();
        let mut public_accounts: Vec<(AccountId, Account)> =
            accounts.iter().map(|(id, data)| (*id, Account { data: data.clone(), ..Account::default() })).collect();
        public_accounts.push((call.account, Account { data: own_data.clone(), ..Account::default() }));
        for alias in &aliases {
            if !accounts.contains_key(alias) && *alias != call.account {
                public_accounts.push((*alias, Account::default()));
            }
        }
        let mut state = GenesisBuilder::new()
            .with_public_accounts(public_accounts)
            .with_programs_at(catalog.iter().map(|(id, program)| (*id, program.clone(), false)))
            .build()
            .with_recovery_bindings(
                std::iter::once(call.account)
                    .chain(aliases.iter().copied())
                    .chain(accounts.keys().copied())
                    .map(|address| RecoveryBinding { address, note: EncryptedNote::default() }),
            );

        // Public actors with their LEZ v0.4.1 authority: `Authority::Signer` for the public signer
        // and authorizing own mentions, `Authority::None` for plain public accounts and non-authorizing mentions.
        let mut public_actors: BTreeMap<Actor, Authority> = BTreeMap::new();
        let mut insert_actor = |actor: Actor, auth: Authority| {
            public_actors
                .entry(actor)
                .and_modify(|existing| {
                    if matches!(auth, Authority::Signer) {
                        *existing = Authority::Signer;
                    }
                })
                .or_insert(auth);
        };
        for m in &call.mentions {
            let auth = if m.authorizes { Authority::Signer } else { Authority::None };
            insert_actor(m.actor, auth);
            if m.own && m.with_openings {
                for alias in &aliases {
                    insert_actor(Actor::new(*alias, m.actor.program_account_id), auth);
                }
            }
        }
        let mut authorized: HashSet<AccountId> = HashSet::new();
        if let Some(signer_id) = call.signer {
            authorized.insert(signer_id);
        }
        if call.mentions.iter().any(|m| m.own && m.authorizes) {
            authorized.insert(call.account);
        }
        if call.mentions.iter().any(|m| m.own && m.with_openings && m.authorizes) {
            authorized.extend(aliases.iter().copied());
        }
        let block = self.wallet.get_last_block_id().await.context("could not read the chain's height")?;
        let now = u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis()).unwrap_or(u64::MAX);
        let root = call.mentions[0].actor;

        let replay = ValidatedStateDiff::from_fee_settlement_invocation(root, &call.message, public_actors, &authorized, &state, block + 1, now)
            .and_then(|diff| state.apply_state_diff(diff));
        let events = match replay {
            Ok(events) => events,
            // If the dry run already saw a revert, keep going with an empty replay so the report
            // carries `revert_reason` and the wallet / app quote show the revert plainly.
            Err(_) if revert_reason.is_some() => Vec::new(),
            Err(error) => bail!("refused: the wallet can't explain this call: replaying it fails ({error})"),
        };

        // Programs treated as token programs: the wallet's known token programs plus any non-native
        // called program whose state or publications decode as token holdings/definitions/credits.
        let mut token_programs: BTreeSet<AccountId> = call.token_programs.iter().copied().collect();

        // What the account receives through publications: credits the proof takes in.
        let mut native_in: u128 = 0;
        let mut tokens_in: BTreeMap<(AccountId, AccountId), u128> = BTreeMap::new();
        let mut unread_to_own: BTreeSet<AccountId> = BTreeSet::new();
        let mut used_aliases: BTreeSet<AccountId> = BTreeSet::new();
        let mut public_bytes: Vec<u8> = Vec::new();
        let mut public_credits: Vec<serde_json::Value> = Vec::new();
        for (_, publication) in state.publications_from(0) {
            let Publication::Clear(body) = publication else { continue };
            let to = body.to.account_id;
            let program = body.to.program_account_id;
            if to == call.account || aliases.contains(&to) {
                if to != call.account {
                    used_aliases.insert(to);
                }
                if program == native_program() {
                    match borsh::from_slice::<native_token::Message>(&body.message) {
                        Ok(native_token::Message::Credit(amount)) => native_in = native_in.saturating_add(amount),
                        _ => {
                            unread_to_own.insert(program);
                        }
                    }
                } else if token_programs.contains(&program) {
                    match borsh::from_slice::<token_core::Message>(&body.message) {
                        Ok(token_core::Message::Credit { definition, amount }) => {
                            let slot = tokens_in.entry((program, definition)).or_default();
                            *slot = slot.saturating_add(amount);
                        }
                        _ => {
                            unread_to_own.insert(program);
                        }
                    }
                } else if let Ok(token_core::Message::Credit { definition, amount }) = borsh::from_slice::<token_core::Message>(&body.message) {
                    token_programs.insert(program);
                    let slot = tokens_in.entry((program, definition)).or_default();
                    *slot = slot.saturating_add(amount);
                } else {
                    unread_to_own.insert(program);
                }
            } else {
                // Sent to a public address, to be taken in later: shown as what it credits.
                if program == native_program() {
                    if let Ok(native_token::Message::Credit(amount)) = borsh::from_slice::<native_token::Message>(&body.message) {
                        public_credits.push(serde_json::json!({ "account": to.to_string(), "program": "native", "kind": "native_credit", "amount": amount.to_string() }));
                    }
                } else if token_programs.contains(&program) {
                    if let Ok(token_core::Message::Credit { definition, amount }) = borsh::from_slice::<token_core::Message>(&body.message) {
                        public_credits.push(serde_json::json!({ "account": to.to_string(), "program": program.to_string(), "kind": "token_credit",
                            "definition": definition.to_string(), "amount": amount.to_string() }));
                    }
                }
                public_bytes.extend_from_slice(&public_publication_bytes(&body, &call.account));
            }
        }

        // Synchronous credits directly into an alias actor (for example native `custody_transfer`
        // or a synchronous token transfer to the alias). Merge them into the private account's
        // post-state just like async credits.
        let mut alias_programs: BTreeSet<AccountId> = call.mentions.iter().filter(|m| m.own && m.with_openings).map(|m| m.actor.program_account_id).collect();
        alias_programs.insert(native_program());
        alias_programs.extend(call.programs.iter().copied());
        let mut alias_data_changed: BTreeSet<AccountId> = BTreeSet::new();
        for alias in &aliases {
            let alias_state = state.get_account_by_id(*alias).data;
            for program in &alias_programs {
                let bytes = alias_state.actor_state(*program).to_vec();
                if bytes.is_empty() {
                    continue;
                }
                used_aliases.insert(*alias);
                if *program == native_program() {
                    let credited = decode_balance(&bytes).unwrap_or(0);
                    native_in = native_in.saturating_add(credited);
                } else if let Some(holdings) = token_holdings_with_declared(&bytes, &call.declared_tokens) {
                    token_programs.insert(*program);
                    for (definition, amount) in holdings {
                        if amount > 0 {
                            let slot = tokens_in.entry((*program, definition)).or_default();
                            *slot = slot.saturating_add(amount);
                        }
                    }
                } else {
                    alias_data_changed.insert(*program);
                }
            }
        }

        // Cache decoded token definition names across own, public, and credit rows so each
        // `(program, definition)` is fetched at most once.
        let mut def_names: BTreeMap<(AccountId, AccountId), Option<String>> = BTreeMap::new();

        // The account: what it holds before and after, as the proof will leave it.
        let after_own = state.get_account_by_id(call.account).data;
        let mut own_rows = Vec::new();
        let mut own_programs: BTreeSet<AccountId> = call.mentions.iter().filter(|m| m.own).map(|m| m.actor.program_account_id).collect();
        own_programs.extend(tokens_in.keys().map(|(program, _)| *program));
        own_programs.extend(unread_to_own.iter().copied());
        own_programs.extend(alias_data_changed.iter().copied());
        if native_in > 0 {
            own_programs.insert(native_program());
        }
        let mut own_pre = BTreeMap::new();
        for program in &own_programs {
            let before = own_data.actor_state(*program).to_vec();
            let after = after_own.actor_state(*program).to_vec();
            own_pre.insert(*program, own_account.actor_state(*program).to_vec());
            if *program == native_program() {
                let before_n = decode_balance(&before).unwrap_or(0);
                let after_n = decode_balance(&after).unwrap_or(0).saturating_add(native_in);
                own_rows.push(serde_json::json!({ "asset": "LEZ", "before": before_n.to_string(), "after": after_n.to_string() }));
            } else if own_program_is_token(program, &before, &after, &token_programs, &call.declared_tokens) {
                token_programs.insert(*program);
                let (Some(pre), Some(mut post)) = (
                    token_holdings_with_declared(&before, &call.declared_tokens),
                    token_holdings_with_declared(&after, &call.declared_tokens),
                ) else {
                    own_rows.push(serde_json::json!({ "asset": "data", "program": program.to_string(), "before_empty": before.is_empty(), "changed": true }));
                    continue;
                };
                for ((credited_program, definition), amount) in &tokens_in {
                    if credited_program == program {
                        let slot = post.entry(*definition).or_default();
                        *slot = slot.saturating_add(*amount);
                    }
                }
                let definitions: BTreeSet<AccountId> = pre.keys().chain(post.keys()).copied().collect();
                for definition in definitions {
                    let (b, a) = (pre.get(&definition).copied().unwrap_or(0), post.get(&definition).copied().unwrap_or(0));
                    if b == a {
                        continue;
                    }
                    let name = self.resolve_token_name(&accounts, &mut def_names, *program, definition).await;
                    own_rows.push(serde_json::json!({
                        "asset": "token", "program": program.to_string(), "definition": definition.to_string(),
                        "before": b.to_string(), "after": a.to_string(), "name": name,
                    }));
                }
            } else {
                let changed = before != after || unread_to_own.contains(program) || alias_data_changed.contains(program);
                own_rows.push(serde_json::json!({ "asset": "data", "program": program.to_string(), "before_empty": before.is_empty(), "changed": changed }));
            }
        }

        // The public accounts: each one's change.
        let mut public_rows = Vec::new();
        let mut signer_native_emitted = false;
        for m in &call.mentions {
            if m.own {
                continue;
            }
            let (id, program) = (m.actor.account_id, m.actor.program_account_id);
            let before = accounts.get(&id).map(|data| data.actor_state(program).to_vec()).unwrap_or_default();
            let after = state.get_account_by_id(id).data.actor_state(program).to_vec();
            public_bytes.extend_from_slice(&after);
            let row = if program == native_program() {
                if call.signer == Some(id) {
                    signer_native_emitted = true;
                }
                serde_json::json!({ "account": id.to_string(), "program": "native", "kind": "native",
                    "before": decode_balance(&before).unwrap_or(0).to_string(), "after": decode_balance(&after).unwrap_or(0).to_string() })
            } else if token_programs.contains(&program)
                || (!before.is_empty() && (token_supply(&before).is_some() || token_holdings_with_declared(&before, &call.declared_tokens).is_some()))
                || (!after.is_empty() && (token_supply(&after).is_some() || token_holdings_with_declared(&after, &call.declared_tokens).is_some()))
            {
                token_programs.insert(program);
                match (
                    token_supply(&before),
                    token_supply(&after),
                    token_holdings_with_declared(&before, &call.declared_tokens),
                    token_holdings_with_declared(&after, &call.declared_tokens),
                ) {
                    (Some((name_before, b)), Some((name_after, a)), _, _) => {
                        let name = if !name_after.is_empty() { name_after } else { name_before };
                        def_names.insert((program, id), (!name.is_empty()).then_some(name.clone()));
                        serde_json::json!({ "account": id.to_string(), "program": program.to_string(), "kind": "token_definition",
                            "definition": id.to_string(), "before": b.to_string(), "after": a.to_string(), "name": (!name.is_empty()).then_some(name) })
                    }
                    (_, _, Some(pre), Some(post)) if pre != post => {
                        // One row per definition whose holding changed.
                        for definition in pre.keys().chain(post.keys()).copied().collect::<BTreeSet<_>>() {
                            let (b, a) = (pre.get(&definition).copied().unwrap_or(0), post.get(&definition).copied().unwrap_or(0));
                            if b != a {
                                let name = self.resolve_token_name(&accounts, &mut def_names, program, definition).await;
                                public_rows.push(serde_json::json!({ "account": id.to_string(), "program": program.to_string(), "kind": "token_holding",
                                    "definition": definition.to_string(), "before": b.to_string(), "after": a.to_string(), "name": name }));
                            }
                        }
                        continue;
                    }
                    _ => serde_json::json!({ "account": id.to_string(), "program": program.to_string(), "kind": "data", "before_empty": before.is_empty(), "changed": before != after }),
                }
            } else {
                serde_json::json!({ "account": id.to_string(), "program": program.to_string(), "kind": "data", "before_empty": before.is_empty(), "changed": before != after })
            };
            public_rows.push(row);
        }

        // A message to the account that isn't a credit the wallet reads (a transfer out of its
        // LEZ or tokens, say) is taken in by the proof too: never shown as nothing. Checked after
        // every program has been classified so a declared token program is refused too.
        if let Some(program) = unread_to_own
            .iter()
            .find(|program| **program == native_program() || token_programs.contains(program))
        {
            bail!(
                "refused: the wallet can't explain this call: it sends the account a message under {program} that isn't a credit"
            );
        }

        // Make sure the public signer's native row is always present in `public` so the wallet's
        // review checks any native delta on the signer.
        if let Some(signer_id) = call.signer {
            if !signer_native_emitted {
                let before = accounts.get(&signer_id).map(|data| data.actor_state(native_program()).to_vec()).unwrap_or_default();
                let after = state.get_account_by_id(signer_id).data.actor_state(native_program()).to_vec();
                public_rows.push(serde_json::json!({
                    "account": signer_id.to_string(),
                    "program": "native",
                    "kind": "native",
                    "before": decode_balance(&before).unwrap_or(0).to_string(),
                    "after": decode_balance(&after).unwrap_or(0).to_string(),
                }));
            }
        }
        for credit in &mut public_credits {
            if credit["kind"] == "token_credit" {
                if let (Some(prog_s), Some(def_s)) = (credit["program"].as_str(), credit["definition"].as_str()) {
                    if let (Ok(prog_id), Ok(def_id)) = (parse_account(prog_s), parse_account(def_s)) {
                        let name = self.resolve_token_name(&accounts, &mut def_names, prog_id, def_id).await;
                        credit["name"] = serde_json::json!(name);
                    }
                }
            }
        }
        public_rows.extend(public_credits);
        for event in &events {
            public_bytes.extend_from_slice(&public_event_bytes(event, &call.account));
        }
        let account_public = contains(&public_bytes, call.account.value());

        // The digest: what the person approves. Deltas, not absolute values, so another
        // transaction moving the same public balances in between doesn't void the approval;
        // anything else that changes what this call does does.
        let delta = |row: &serde_json::Value| -> serde_json::Value { digest_delta(row) };
        let mut hash = Sha256::new();
        let mut effect = serde_json::json!({
            "account": call.account.to_string(),
            "programs": call.programs.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "message": hex::encode(Sha256::digest(&call.message)),
            "mentions": input.accounts,
            "openings": input.openings,
            "own": own_rows.iter().map(|row| serde_json::json!([row["asset"], row["program"], row["definition"], delta(row)])).collect::<Vec<_>>(),
            "public": public_rows.iter().map(|row| serde_json::json!([row["account"], row["program"], row["kind"], row["definition"], delta(row)])).collect::<Vec<_>>(),
            "aliases": used_aliases.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "payer": payer.to_string(),
            // The sheet promises whether the account's ID becomes public: so does the digest
            // (deep review A5).
            "account_public": account_public,
        });
        if let Some(signer_id) = call.signer {
            effect["signer"] = serde_json::json!(format!("Public/{signer_id}"));
        }
        hash.update(effect.to_string().as_bytes());
        let digest = hex::encode(hash.finalize());

        let fee_json = if payer_public {
            let bal = payer_balance.unwrap_or(0);
            serde_json::json!({
                "about": about.to_string(),
                "at_most": headroom.to_string(),
                "headroom": headroom.to_string(),
                "reserve": reserve.to_string(),
                "payer": format!("Public/{payer}"),
                "payer_balance": bal.to_string(),
                "covered": bal >= reserve,
            })
        } else {
            serde_json::json!({
                "about": about.to_string(),
                "at_most": headroom.to_string(),
                "headroom": headroom.to_string(),
                "reserve": reserve.to_string(),
                "payer": format!("Private/{payer}"),
            })
        };

        let mut report = serde_json::json!({
            "account": format!("Private/{}", call.account),
            "digest": digest,
            "public_cycles": cycles,
            "fee": fee_json,
            "own": own_rows,
            "public": public_rows,
            "aliases": used_aliases.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "events": events.len(),
            "account_public": account_public,
            "waiting_credits": waiting.to_string(),
            "message_len": call.message.len(),
        });
        if let Some(signer_id) = call.signer {
            report["signer"] = serde_json::json!(format!("Public/{signer_id}"));
            report["revert_reason"] = revert_reason.map_or(serde_json::Value::Null, serde_json::Value::String);
        } else if let Some(reason) = revert_reason {
            report["revert_reason"] = serde_json::Value::String(reason);
        }
        Ok(Plan { report, digest, own_pre })
    }

    /// Looks up a token definition's name (`TokenState::Definition`) from already-fetched
    /// public account states or the sequencer, caching the result per `(program, definition)`.
    async fn resolve_token_name(
        &self,
        accounts: &BTreeMap<AccountId, lee_core::account::AccountData>,
        cache: &mut BTreeMap<(AccountId, AccountId), Option<String>>,
        program: AccountId,
        definition: AccountId,
    ) -> Option<String> {
        if let Some(cached) = cache.get(&(program, definition)) {
            return cached.clone();
        }
        let local = accounts
            .get(&definition)
            .map(|data| data.actor_state(program).to_vec())
            .filter(|bytes| !bytes.is_empty())
            .and_then(|bytes| token_definition_name(&bytes));
        let found = match local {
            Some(name) => Some(name),
            None => self
                .actor_state_of(definition, program)
                .await
                .ok()
                .and_then(|bytes| token_definition_name(&bytes)),
        };
        cache.insert((program, definition), found.clone());
        found
    }

    /// `names module private-call plan`: the report, as one JSON line.
    pub async fn private_call_plan(&mut self, input: &CallInput) -> Result<()> {
        let plan = self.plan_private_call(input).await?;
        println!("{}", serde_json::json!({ "report": plan.report }));
        Ok(())
    }

    /// `names module private-call send`: plans again, and proves and sends only what the
    /// person approved.
    pub async fn private_call_send(&mut self, input: &CallInput) -> Result<()> {
        let expected = input.expect_digest.as_deref().ok_or_else(|| anyhow!("a private call is sent only with the digest the person approved"))?;
        let plan = self.plan_private_call(input).await?;
        if let Some(reason) = plan.report["revert_reason"].as_str().filter(|s| !s.is_empty()) {
            bail!("refused: the wallet's dry run of this call reverts ({reason}); nothing was proven or sent");
        }
        if plan.report["fee"]["covered"] == false {
            bail!("refused: the public fee payer does not hold enough LEZ for the fee reserve; nothing was proven or sent");
        }
        if plan.digest != expected {
            bail!("refused: what this call does has changed since it was approved (the chain moved, or the call isn't the one shown); nothing was proven or sent. Ask again.");
        }
        let head_now = plan.report["fee"]["about"].as_str().and_then(|s| s.parse::<u128>().ok()).unwrap_or(0);
        let at_most_now = plan.report["fee"]["at_most"].as_str().and_then(|s| s.parse::<u128>().ok()).unwrap_or(head_now);
        within_approved(input.approved_at_most.as_deref(), head_now).map_err(|why| anyhow!(why))?;
        crate::prover::to_prove()?;
        let call = self.checked_call(input)?;
        let signer_before = match call.fee_payer {
            FeePayerMode::Signer(payer_id) => self.wallet.get_account_balance(payer_id).await.ok(),
            _ => None,
        };
        if head_now > 0 {
            let est = crate::fees::Estimate { about: head_now, at_most: at_most_now };
            println!("{}", crate::fees::estimate_line(&est, "private call"));
        }
        let catalog = self.call_catalog(&call.programs).await?;
        let programs: ProgramCatalog = catalog.into_iter().collect();
        let wallet_mentions: Vec<AccountMention> = call.mentions.iter().map(|m| m.mention.clone()).collect();
        let tx_fee_payer = match call.fee_payer {
            FeePayerMode::Account(id) => Some(id),
            FeePayerMode::Wallet | FeePayerMode::Signer(_) => None,
        };
        let account = call.account;
        let own_pre = plan.own_pre.clone();
        println!("phase: prove");
        println!("acting privately; proving it on this computer ({}), so the chain never learns your account", crate::proving_words());
        let started = std::time::Instant::now();
        apply_fee_params(&mut self.wallet, call.fee_payer);
        let sent = self
            .wallet
            .send_tx_with_pre_check(wallet_mentions, 0, call.message.clone(), &programs, None, AsyncDelivery::default(), tx_fee_payer, move |states| {
                // The proof must start from the states the person's summary was made from.
                // Its LEZ may grow by credits the wallet claims at the same time; nothing else may differ.
                for state in states.iter().filter(|state| state.selector.account_id == account && state.selector.program_account_id != native_program()) {
                    let planned = own_pre.get(&state.selector.program_account_id).map(Vec::as_slice).unwrap_or_default();
                    let now: &[u8] = std::borrow::Borrow::borrow(&state.data);
                    if now != planned {
                        return Err(ExecutionFailureKind::TransactionBuildError(lee::error::LeeError::InvalidInput(
                            "the private account changed since the call was planned; nothing was proven or sent".to_owned(),
                        )));
                    }
                }
                Ok(())
            })
            .await;
        restore_fee_params(&mut self.wallet, call.fee_payer);
        self.proved_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        let (hash, _) = sent.map_err(|error| crate::refused_or(error, "the sequencer did not accept the transaction"))?;
        println!("phase: submit");
        println!("submitted {hash}");
        if let Some(wallet::DeclaredFee::Private(fee)) = self.wallet.take_declared_fee() {
            if let Some(line) = declared_fee_line(input.approved_at_most.as_deref(), fee.reserve) {
                println!("{line}");
            }
        }
        println!("phase: confirm");
        let (block, block_fee) = self.finish_landed(hash).await.map_err(private_confirm_error)?;
        println!("applied in block {block}");
        if let Some(paid) = block_fee {
            println!("fee paid: {paid}");
        } else if let FeePayerMode::Signer(payer_id) = call.fee_payer {
            let after = self.wallet.get_account_balance(payer_id).await.ok();
            if let Some(line) = crate::fees::paid_line_of(signer_before, after, 0) {
                println!("{line}");
            }
        }
        Ok(())
    }

    /// `names module app-secret`: the values an app asks for (`app_secret.rs`). A phrase account's
    /// come from its own key; an imported account's from this wallet's root `R` and its id, so the
    /// recovery phrase alone makes them again. The answer names the scheme (`"scheme"`): the module
    /// refuses an imported account's values from a tool that doesn't say.
    pub fn app_secret(&self, request: &serde_json::Value) -> Result<()> {
        let field = |key: &str| request[key].as_str().ok_or_else(|| anyhow!("no {key}"));
        let context = hex::decode(field("context").unwrap_or_default()).context("the context is not hex")?;
        let number = |key: &str| request[key].as_u64().ok_or_else(|| anyhow!("{key} is a number"));
        let ask = crate::app_secret::Ask::new(field("app")?, field("scope")?, context, field("tag")?, number("first")?, number("count")?)
            .map_err(|error| anyhow!(error))?;
        let written = field("account")?;
        let (private, id) = if let Some(bare) = written.strip_prefix("Private/") {
            (true, parse_account(bare).map_err(|error| anyhow!(error))?)
        } else if let Some(bare) = written.strip_prefix("Public/") {
            (false, parse_account(bare).map_err(|error| anyhow!(error))?)
        } else {
            bail!("write the account as Public/<id> or Private/<id>");
        };
        // The scheme the wallet pinned for this account at its first grant, when there is one: a
        // later change in key-tree membership never changes an account's values.
        let pinned = request["scheme"].as_str();
        let make = |secret: &AccountSecret| -> Result<(Vec<[u8; 32]>, &'static str)> {
            Ok(match secret {
                AccountSecret::Phrase(secret) => (crate::app_secret::values(secret, id.value(), &ask), crate::app_secret::SCHEME_PHRASE),
                AccountSecret::Imported => {
                    let mut root = imported_root(&self.wallet).map_err(|why| anyhow!("{written}: {why}"))?;
                    let values = crate::app_secret::imported_values(&root, id.value(), &ask);
                    root.fill(0);
                    (values, crate::app_secret::SCHEME_IMPORTED)
                }
            })
        };
        let mut secret = account_secret_pinned(&self.wallet, private, id, pinned).map_err(|why| anyhow!("{written}: {why}"))?;
        let (values, scheme) = make(&secret)?;
        // `both` (a grant from before the scheme was pinned: which one made its values is unknown):
        // the other scheme's values too, for the app to match against what it stored.
        let other = if pinned == Some("both") {
            let other = match &secret {
                AccountSecret::Phrase(_) => AccountSecret::Imported,
                AccountSecret::Imported => account_secret_pinned(&self.wallet, private, id, Some(crate::app_secret::SCHEME_PHRASE)).map_err(|why| anyhow!("{written}: {why}"))?,
            };
            let made = make(&other)?;
            if let AccountSecret::Phrase(mut s) = other {
                s.fill(0);
            }
            Some(made)
        } else {
            None
        };
        if let AccountSecret::Phrase(s) = &mut secret {
            s.fill(0);
        }
        if let Some((other_values, other_scheme)) = other {
            println!("{}", serde_json::json!({ "account": written, "values": values.iter().map(hex::encode).collect::<Vec<_>>(), "scheme": scheme,
                "other_values": other_values.iter().map(hex::encode).collect::<Vec<_>>(), "other_scheme": other_scheme }));
            return Ok(());
        }
        println!("{}", serde_json::json!({ "account": written, "values": values.iter().map(hex::encode).collect::<Vec<_>>(), "scheme": scheme }));
        Ok(())
    }

    /// `names module account-scheme`: `{account, scheme}` for one of this wallet's accounts.
    pub fn account_scheme(&self, request: &serde_json::Value) -> Result<()> {
        let written = request["account"].as_str().ok_or_else(|| anyhow!("no account"))?;
        let (private, bare) = match (written.strip_prefix("Private/"), written.strip_prefix("Public/")) {
            (Some(bare), _) => (true, bare),
            (_, Some(bare)) => (false, bare),
            _ => bail!("write the account as Public/<id> or Private/<id>"),
        };
        let id = parse_account(bare).map_err(|error| anyhow!(error))?;
        let scheme = match account_secret(&self.wallet, private, id).map_err(|why| anyhow!("{written}: {why}"))? {
            AccountSecret::Phrase(mut secret) => {
                secret.fill(0);
                crate::app_secret::SCHEME_PHRASE
            }
            AccountSecret::Imported => crate::app_secret::SCHEME_IMPORTED,
        };
        println!("{}", serde_json::json!({ "account": written, "scheme": scheme }));
        Ok(())
    }
}

/// Where an account's app secrets come from. Its `Debug` never prints the secret.
#[derive(PartialEq, Eq)]
pub enum AccountSecret {
    /// An account of the recovery phrase's key trees: its own 32-byte secret (a public account's
    /// signing key, a private account's authorization secret key).
    Phrase([u8; 32]),
    /// An imported account (its key is held, no key tree has it): its values come from
    /// [`imported_root`] and its id.
    Imported,
}

impl std::fmt::Debug for AccountSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Phrase(_) => "Phrase(..)",
            Self::Imported => "Imported",
        })
    }
}

/// The classification shared with the bridge's CLI (byte-identical copies, shared vectors).
#[path = "scheme_classify.rs"]
pub mod scheme_classify;
pub use scheme_classify::LOOK_AHEAD;

/// [`account_secret_pinned`] with nothing pinned.
pub fn account_secret<C: wallet::WalletSequencerClient>(wallet: &wallet::WalletCore<C>, private: bool, id: AccountId) -> Result<AccountSecret, String> {
    account_secret_pinned(wallet, private, id, None)
}

/// Which scheme `id` follows. `pinned` (`phrase` or `imported`, what the module recorded at the
/// account's first values) always wins: `phrase` = values from the account's own key, wherever the
/// wallet holds it; `imported` = values from `R` and the id. With nothing pinned (or `both`, whose
/// first answer is this one): [`scheme_classify::classify`]. Another wallet's account, and shared
/// or group accounts, are refused.
pub fn account_secret_pinned<C: wallet::WalletSequencerClient>(wallet: &wallet::WalletCore<C>, private: bool, id: AccountId, pinned: Option<&str>) -> Result<AccountSecret, String> {
    let key_chain = wallet.storage().key_chain();
    let held = scheme_classify::held(key_chain, private, id).ok_or(if private { "this wallet has no such private account" } else { "this wallet has no such public account" })?;
    match pinned {
        Some(crate::app_secret::SCHEME_PHRASE) => return Ok(AccountSecret::Phrase(held.own)),
        Some(crate::app_secret::SCHEME_IMPORTED) => return Ok(AccountSecret::Imported),
        Some("both") | None => {}
        Some(other) => return Err(format!("{other:?} is not a scheme this tool knows")),
    }
    if held.in_tree || scheme_classify::phrase_gives(key_chain, private, id, held.kind.as_ref(), LOOK_AHEAD) {
        Ok(AccountSecret::Phrase(held.own))
    } else {
        Ok(AccountSecret::Imported)
    }
}

/// `R`: the private key tree root's secret spending key, which only the recovery phrase gives
/// (LEZ `ChildKeysPrivate::root`; the root node is in every storage file and every restore). Read
/// from the tree, never from an imported entry.
pub fn imported_root<C: wallet::WalletSequencerClient>(wallet: &wallet::WalletCore<C>) -> Result<[u8; 32], String> {
    let root = wallet.storage().key_chain().private_account_key_chain_by_index(&Default::default()).ok_or("this wallet's key tree has no root")?;
    Ok(root.secret_spending_key.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deep review A5: a balance at or above 2^127 still adds its change to the digest, signed,
    /// and in-range changes read as before.
    #[test]
    fn the_digest_reads_every_u128_change() {
        let row = |before: u128, after: u128| serde_json::json!({ "before": before.to_string(), "after": after.to_string() });
        assert_eq!(digest_delta(&row(u128::MAX - 5, u128::MAX)), serde_json::json!("5"));
        assert_eq!(digest_delta(&row(u128::MAX, 1)), serde_json::json!(format!("-{}", u128::MAX - 1)));
        assert_eq!(digest_delta(&row(10, 7)), serde_json::json!("-3"));
        assert_eq!(digest_delta(&serde_json::json!({ "amount": u128::MAX.to_string() })), serde_json::json!(u128::MAX.to_string()));
        assert_eq!(digest_delta(&serde_json::json!({ "changed": true })), serde_json::json!(true));
    }

    /// Deep review B13: a wrapped token's definition (the bridge token program's layout) is read
    /// for its supply, like the prototype's.
    #[test]
    fn a_wrapped_token_s_supply_is_read() {
        // wETH (v5) as the bridge test network held it on 2026-11-19 (tokens.rs V5_WETH_DEFINITION).
        let state = hex::decode("01001800000057726170706564205365706f6c696120455448202876352900007862a441a7100000000000000000000101b0e26e1628be4dd9d35319baf2075ffa260c13af3c43abd8ebd1b34d0a7dd3a9").unwrap();
        let (name, supply) = token_supply(&state).expect("a bridge token definition");
        assert_eq!(name, "Wrapped Sepolia ETH (v5)");
        assert_eq!(supply, u128::from_le_bytes(hex::decode("00007862a441a7100000000000000000").unwrap().try_into().unwrap()));
        assert_eq!(token_supply(&[]), None, "empty state is no definition");
    }

    /// Deep review A7: dry-run data never leaks to a shared temp file — LEZ v0.4.1 reads
    /// `ExecutionFailureKind::DryRun` directly in memory instead of capturing stdout to `/tmp`.
    #[test]
    fn the_dry_run_capture_is_private() {
        let source = include_str!("private_call.rs");
        let prod = &source[..source.find("mod tests {").unwrap()];
        assert!(prod.contains("ExecutionFailureKind::DryRun"));
        assert!(!prod.contains("names-dry-run-"));
        assert!(!prod.contains("temp_dir()"));
    }

    /// What `Storage::restore` promises (LEZ 0.4 `wallet/src/storage/mod.rs`: the key trees are
    /// rebuilt from the phrase, `keys_public.rs`/`keys_private.rs` derive each child with
    /// HMAC-SHA512 from its parent): accounts made again in the same order are the same
    /// accounts, so their app secrets come back. Another wallet's don't match.
    #[cfg(not(lez_signs_zone))] // rc3 key scheme (PrivateKey-derived ids); v0.4.1 vectors to follow
    #[test]
    fn a_wallet_restored_from_its_phrase_derives_the_same_values() {
        use sequencer_service_rpc::SequencerClient;
        use wallet::WalletCore;
        let root = crate::test_support::TempDir::new("app-secret");
        let open = |name: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
            WalletCore::<SequencerClient>::new_init_storage(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").unwrap()
        };
        let made = |wallet: &mut WalletCore<SequencerClient>| {
            let public = wallet.create_new_account_public(None).0;
            let first = wallet.create_new_account_private(None).0;
            let second = wallet.create_new_account_private(None).0;
            [(false, public), (true, first), (true, second)]
        };
        let (mut original, phrase) = open("original");
        let accounts = made(&mut original);
        let (mut restored, _) = open("restored");
        restored.restore_storage(&phrase);
        assert_eq!(made(&mut restored), accounts, "the same accounts, in the same order");
        let (mut other, _) = open("other");
        let others = made(&mut other);
        let ask = crate::app_secret::Ask::new("lez_bridge", "RFP022/deposit", vec![1, 2, 3], "RFP022/ck", 0, 3).unwrap();
        let secret = |wallet: &WalletCore<SequencerClient>, private: bool, id: AccountId| match account_secret(wallet, private, id).unwrap() {
            AccountSecret::Phrase(secret) => secret,
            AccountSecret::Imported => panic!("{id} is a phrase account"),
        };
        for ((private, id), (_, other_id)) in accounts.iter().zip(others.iter()) {
            let mine = crate::app_secret::values(&secret(&original, *private, *id), id.value(), &ask);
            let again = crate::app_secret::values(&secret(&restored, *private, *id), id.value(), &ask);
            assert_eq!(mine, again, "restoring gives the same values for {id}");
            let theirs = crate::app_secret::values(&secret(&other, *private, *other_id), other_id.value(), &ask);
            assert_ne!(mine, theirs);
            // The values are not the account's key, nor its key hashed with the tag alone.
            let key = secret(&original, *private, *id);
            assert!(mine.iter().all(|value| *value != key));
        }
        // Another wallet's account is refused here, not derived from.
        assert!(account_secret(&original, true, others[1].1).is_err());
        assert!(account_secret(&original, false, others[0].1).is_err());
        // An imported public account: its values come from this wallet's phrase and its id. The
        // same key imported into a wallet of another phrase gives OTHER values (the 15 Nov rule,
        // values from the imported key, gave the same: they are never this wallet's now).
        let key = lee::PrivateKey::try_new([7u8; 32]).unwrap();
        let imported = AccountId::from(&lee::PublicKey::new_from_private_key(&key));
        original.storage_mut().key_chain_mut().add_imported_public_account(key.clone());
        other.storage_mut().key_chain_mut().add_imported_public_account(key.clone());
        assert_eq!(account_secret(&original, false, imported), Ok(AccountSecret::Imported));
        let root_of = |wallet: &WalletCore<SequencerClient>| imported_root(wallet).unwrap();
        let here = crate::app_secret::imported_values(&root_of(&original), imported.value(), &ask);
        let there = crate::app_secret::imported_values(&root_of(&other), imported.value(), &ask);
        assert_ne!(here, there, "another phrase, other values");
        let old_rule = crate::app_secret::values(key.value(), imported.value(), &ask);
        assert!(here.iter().all(|v| !old_rule.contains(v)), "the imported key's own values are not this wallet's");
        // The restored wallet, WITHOUT the imported key, makes the same values from the phrase alone.
        assert_eq!(account_secret(&restored, false, imported).map(|_| ()), Err("this wallet has no such public account".to_owned()));
        assert_eq!(crate::app_secret::imported_values(&root_of(&restored), imported.value(), &ask), here);
        // ...and so does it after importing the key again.
        restored.storage_mut().key_chain_mut().add_imported_public_account(key);
        assert_eq!(account_secret(&restored, false, imported), Ok(AccountSecret::Imported));
        // A phrase account also imported (its own key added to the imported list) stays a phrase account.
        let (_, public) = accounts[0];
        let own = original.storage().key_chain().pub_account_signing_key(public).unwrap().clone();
        original.storage_mut().key_chain_mut().add_imported_public_account(own);
        assert_eq!(account_secret(&original, false, public).map(|s| matches!(s, AccountSecret::Phrase(_))), Ok(true));
        // An imported private account: imported, whatever chain index it carries from its wallet.
        let (_, other_private) = others[1];
        let found = other.storage().key_chain().private_account(other_private).unwrap();
        let (chain, index, account) = (found.key_chain.clone(), found.chain_index.clone(), found.account.clone());
        assert!(index.is_some(), "it carries its old wallet's index");
        original.storage_mut().key_chain_mut().add_imported_private_account(chain, index, account);
        assert_eq!(account_secret(&original, true, other_private), Ok(AccountSecret::Imported));
    }

    /// Review 2026-11-18 (imported-secrets): an account's values never change with key-tree
    /// membership. A key of this phrase imported into a restored wallet whose tree doesn't reach it
    /// yet is a phrase account (values from its own key, as in the wallet it came from), public and
    /// private; a pinned scheme holds whatever the tree does later.
    #[cfg(not(lez_signs_zone))] // rc3 key scheme (PrivateKey-derived ids); v0.4.1 vectors to follow
    #[test]
    fn a_same_phrase_key_stays_a_phrase_account_and_a_pinned_scheme_holds() {
        use sequencer_service_rpc::SequencerClient;
        use wallet::WalletCore;
        let root = crate::test_support::TempDir::new("pin");
        let open = |name: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
            WalletCore::<SequencerClient>::new_init_storage(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").unwrap()
        };
        let ask = crate::app_secret::Ask::new("lez_bridge", "RFP022/exit", vec![9, 9], "RFP022/ek", 0, 2).unwrap();
        let values_of = |w: &WalletCore<SequencerClient>, private: bool, id: AccountId, pinned: Option<&str>| match account_secret_pinned(w, private, id, pinned).unwrap() {
            AccountSecret::Phrase(secret) => (crate::app_secret::SCHEME_PHRASE, crate::app_secret::values(&secret, id.value(), &ask)),
            AccountSecret::Imported => (crate::app_secret::SCHEME_IMPORTED, crate::app_secret::imported_values(&imported_root(w).unwrap(), id.value(), &ask)),
        };
        let (mut original, phrase) = open("original");
        let publics: Vec<AccountId> = (0..4).map(|_| original.create_new_account_public(None).0).collect();
        let privates: Vec<AccountId> = (0..3).map(|_| original.create_new_account_private(None).0).collect();
        let (far_public, far_private) = (publics[3], privates[2]);
        let want_public = values_of(&original, false, far_public, None);
        let want_private = values_of(&original, true, far_private, None);
        assert_eq!(want_public.0, crate::app_secret::SCHEME_PHRASE);

        // A restore that regenerated fewer accounts, then the far ones brought back by import.
        let (mut restored, _) = open("restored");
        restored.restore_storage(&phrase);
        restored.create_new_account_public(None);
        let key = original.storage().key_chain().pub_account_signing_key(far_public).unwrap().clone();
        restored.storage_mut().key_chain_mut().add_imported_public_account(key);
        let found = original.storage().key_chain().private_account(far_private).unwrap();
        let (chain, index, account) = (found.key_chain.clone(), found.chain_index.clone(), found.account.clone());
        restored.storage_mut().key_chain_mut().add_imported_private_account(chain, index, account);
        assert_eq!(values_of(&restored, false, far_public, None), want_public, "a same-phrase public key imported: still its phrase values");
        assert_eq!(values_of(&restored, true, far_private, None), want_private, "a same-phrase private key imported: still its phrase values");

        // A foreign key pinned `imported` keeps its values after `New account` reaches any index,
        // and a pin of `phrase` gives the own-key values.
        let foreign = lee::PrivateKey::try_new([5u8; 32]).unwrap();
        let foreign_id = AccountId::from(&lee::PublicKey::new_from_private_key(&foreign));
        restored.storage_mut().key_chain_mut().add_imported_public_account(foreign.clone());
        let pinned = values_of(&restored, false, foreign_id, Some(crate::app_secret::SCHEME_IMPORTED));
        assert_eq!(pinned, values_of(&restored, false, foreign_id, None));
        for _ in 0..6 {
            restored.create_new_account_public(None);
        }
        assert_eq!(values_of(&restored, false, far_public, Some(crate::app_secret::SCHEME_PHRASE)), want_public);
        assert_eq!(values_of(&restored, false, foreign_id, Some(crate::app_secret::SCHEME_IMPORTED)), pinned);
        assert_eq!(values_of(&restored, false, foreign_id, Some(crate::app_secret::SCHEME_PHRASE)).1, crate::app_secret::values(foreign.value(), foreign_id.value(), &ask));
        assert!(account_secret_pinned(&restored, false, foreign_id, Some("other")).is_err());
    }

    /// The shared classification (`scheme_classify.rs`, byte-identical in the bridge's CLI) against
    /// the shared vectors `basecamp-module/rust-lib/testdata/scheme-classify-v1.json` (copied to the
    /// bridge as `lez-bridge/client/tests/vectors/scheme-classify-v1.json`). With
    /// `NAMES_WRITE_CLASSIFY_VECTORS=1` the test writes the file instead (the ids LEZ gives).
    #[cfg(not(lez_signs_zone))] // rc3 key scheme (PrivateKey-derived ids); v0.4.1 vectors to follow
    #[test]
    fn the_shared_classification_matches_its_vectors() {
        use sequencer_service_rpc::SequencerClient;
        use wallet::WalletCore;
        const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../basecamp-module/rust-lib/testdata/scheme-classify-v1.json");
        let dir = crate::test_support::TempDir::new("classify");
        std::fs::write(dir.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
        let (mut w, _) = WalletCore::<SequencerClient>::new_init_storage(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").unwrap();
        w.restore_storage(&PHRASE.parse().unwrap());
        // The ids the trees give, in order, from a fresh restore.
        let mut copy = w.storage().key_chain().clone();
        let public: Vec<String> = (0..30).map(|_| copy.generate_new_public_transaction_private_key(None).0.to_string()).collect();
        let private: Vec<String> = (0..30).map(|_| copy.generate_new_privacy_preserving_transaction_key_chain(None).0.to_string()).collect();
        // Cases: `made` accounts of the kind created, then the key of generation `nth` (1-based,
        // from the restore) imported; or a foreign key.
        let case = |private_kind: bool, made: usize, nth: usize| -> String {
            let (mut w2, _) = {
                let d = dir.join(format!("case-{private_kind}-{made}-{nth}"));
                std::fs::create_dir_all(&d).unwrap();
                std::fs::write(d.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
                WalletCore::<SequencerClient>::new_init_storage(d.join("wallet_config.json"), d.join("storage.json"), None, "").unwrap()
            };
            w2.restore_storage(&PHRASE.parse().unwrap());
            let mut trees = w2.storage().key_chain().clone();
            let id = if private_kind {
                let mut last = None;
                for _ in 0..nth {
                    last = Some(trees.generate_new_privacy_preserving_transaction_key_chain(None).0);
                }
                let id = last.unwrap();
                let found = trees.private_account(id).unwrap();
                let (chain, account) = (found.key_chain.clone(), found.account.clone());
                for _ in 0..made {
                    w2.create_new_account_private(None);
                }
                w2.storage_mut().key_chain_mut().add_imported_private_account(chain, None, account);
                id
            } else {
                let mut last = None;
                for _ in 0..nth {
                    last = Some(trees.generate_new_public_transaction_private_key(None).0);
                }
                let id = last.unwrap();
                let key = trees.pub_account_signing_key(id).unwrap().clone();
                for _ in 0..made {
                    w2.create_new_account_public(None);
                }
                w2.storage_mut().key_chain_mut().add_imported_public_account(key);
                id
            };
            scheme_classify::classify(w2.storage().key_chain(), private_kind, id).unwrap().0.to_owned()
        };
        let cases: Vec<serde_json::Value> = [(false, 2, 7), (false, 2, 30), (false, 9, 7), (true, 1, 4), (true, 1, 25), (true, 3, 3)]
            .iter()
            .map(|&(p, made, nth)| serde_json::json!({ "private": p, "made": made, "nth": nth, "scheme": case(p, made, nth) }))
            .collect();
        // A key no tree of this phrase gives.
        let foreign = lee::PrivateKey::try_new([5u8; 32]).unwrap();
        let foreign_id = AccountId::from(&lee::PublicKey::new_from_private_key(&foreign));
        w.storage_mut().key_chain_mut().add_imported_public_account(foreign);
        let foreign_scheme = scheme_classify::classify(w.storage().key_chain(), false, foreign_id).unwrap().0;
        let doc = serde_json::json!({
            "spec": "cli/src/scheme_classify.rs (names) = lez-bridge/cli/src/scheme_classify.rs (bridge); look-ahead 20",
            "phrase": PHRASE, "look_ahead": scheme_classify::LOOK_AHEAD, "public": public, "private": private, "cases": cases,
            "foreign_public_key_7": { "secret": "0x05 x 32", "scheme": foreign_scheme },
            // Both copies of the shared file hash to this (each repository's test checks its own).
            "classify_sha256": hex::encode(Sha256::digest(include_str!("scheme_classify.rs").as_bytes())),
        });
        if std::env::var_os("NAMES_WRITE_CLASSIFY_VECTORS").is_some() {
            std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
        }
        let want: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc, want, "the shared classification or LEZ's ids changed");
        // What the cases mean.
        let scheme_of = |i: usize| want["cases"][i]["scheme"].as_str().unwrap().to_owned();
        assert_eq!((scheme_of(0), scheme_of(1), scheme_of(2)), ("phrase".into(), "imported".into(), "phrase".into()));
        assert_eq!((scheme_of(3), scheme_of(4), scheme_of(5)), ("phrase".into(), "imported".into(), "phrase".into()));
        assert_eq!(foreign_scheme, "imported");
    }

    /// `R` from a wallet restored from the public BIP-39 test phrase is the Python generator's
    /// (rfp-022 `gen_names_imported_vectors.py`): the values really come from the phrase.
    #[test]
    fn the_imported_root_is_the_phrase_s() {
        use sequencer_service_rpc::SequencerClient;
        use wallet::WalletCore;
        let doc: serde_json::Value = serde_json::from_str(include_str!("../../basecamp-module/rust-lib/testdata/app-secret-imported-v1.json")).unwrap();
        let root = crate::test_support::TempDir::new("imported-root");
        for case in doc["roots"].as_array().unwrap() {
            let dir = root.join(case["name"].as_str().unwrap().replace(' ', "-"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("wallet_config.json"), serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
            let (mut w, _) = WalletCore::<SequencerClient>::new_init_storage(dir.join("wallet_config.json"), dir.join("storage.json"), None, "").unwrap();
            w.restore_storage(&case["phrase"].as_str().unwrap().parse().unwrap());
            assert_eq!(format!("0x{}", hex::encode(imported_root(&w).unwrap())), case["root"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn the_wallets_dry_run_lines_are_read() {
        // As the LEZ 0.4 wallet prints them (rfp-022 run/sepolia2/attested/out-private-preflight.log).
        let printed = "Dry run: nothing proven or sent\n  public cycles:  81568\n  base fees:      exec 8 / stor 8 (height 4952)\n  fee at head:    5723160\n  headroom:       5 blocks, up to exec 13 / stor 13 (9300135)\n  reserve:        5723160 (surplus refunded)\n  fee payer:      2if1EJVcZwFT3oXxF4uewB2mk2XDXpmCWwTtBwUQ6HUC\n";
        assert_eq!(dry_number(printed, "public cycles"), Some(81568));
        assert_eq!(dry_number(printed, "fee at head"), Some(5_723_160));
        assert_eq!(dry_number(printed, "reserve"), Some(5_723_160));
        assert_eq!(dry_text(printed, "fee payer"), Some("2if1EJVcZwFT3oXxF4uewB2mk2XDXpmCWwTtBwUQ6HUC"));
        let headroom = dry_text(printed, "headroom").and_then(|t| t.rsplit_once('(').and_then(|(_, n)| n.trim_end_matches(')').trim().parse::<u128>().ok()));
        assert_eq!(headroom, Some(9_300_135));
        assert!(contains(b"xxabcxx", b"abc") && !contains(b"xxabxx", b"abc") && !contains(b"x", b""));
    }

    fn fee_quote(exec: u64, stor: u64) -> sequencer_service_rpc::FeeStateQuote {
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

    /// Review 4, finding 1: with the reserve priced at no headroom, the "at most" the person
    /// approves is still a ceiling above the fee at the head (the configured 5 blocks' climb),
    /// and the send refuses before proving once the head fee is past it.
    #[test]
    fn the_approved_at_most_is_a_ceiling_above_the_head_fee_and_the_send_holds_to_it() {
        let q = fee_quote(8, 8);
        let cycles = 81_568;
        let about = crate::fees::private_running(&q, 0, cycles).about;
        let reserve = about; // headroom 0: the reserve is the fee at the head
        let ceiling = approved_ceiling(&q, 5, cycles, reserve, about);
        assert!(ceiling > about, "the ceiling is above the head fee: {ceiling} vs {about}");
        assert_eq!(ceiling, crate::fees::private_running(&q, 5, cycles).at_most);
        // The send: within the ceiling passes; a head fee above it is refused before proving.
        assert!(within_approved(Some(&ceiling.to_string()), about).is_ok());
        assert!(within_approved(Some(&ceiling.to_string()), ceiling).is_ok());
        let refused = within_approved(Some(&ceiling.to_string()), ceiling + 1).unwrap_err();
        assert!(refused.starts_with("refused:") && refused.contains("nothing was spent"), "{refused}");
        assert!(within_approved(None, u128::MAX).is_ok(), "no approved value: as before");
        assert!(within_approved(Some("x"), 1).is_err());
        // After the send: a reserve above the approved value is said plainly, never silent.
        assert_eq!(declared_fee_line(Some(&ceiling.to_string()), ceiling), None);
        assert!(declared_fee_line(Some(&ceiling.to_string()), ceiling + 1).unwrap().contains("more than the"));
    }

    /// 0.21.20 (deal-room spike S2): a private sender's deposit into a vault emits the token's
    /// `Transferred { from: <sender> }` at the vault. On chain the sender is the proof's one-time
    /// alias, so the replay's own account there is not "account_public"; the account named
    /// anywhere else in an event, or as the recipient, still is.
    #[test]
    fn a_private_sender_in_a_transfer_event_is_its_alias_not_its_id() {
        use lee_core::program::{ProgramEvent, TransactionEvent};
        let p2 = AccountId::new([0x93; 32]);
        let (definition, vault, token) = (AccountId::new([0x11; 32]), AccountId::new([0xdf; 32]), AccountId::new([0xf7; 32]));
        let transferred = |from: AccountId, to: AccountId| {
            let mut data = Vec::new();
            data.extend_from_slice(definition.value());
            data.extend_from_slice(from.value());
            data.extend_from_slice(to.value());
            data.extend_from_slice(&1_000_000_000_000_000_000u128.to_le_bytes());
            TransactionEvent { account_id: token, event: ProgramEvent { selector: event_selector("token::Transferred"), data } }
        };
        // S2: P2 -> vault A. The sender field is the alias on chain.
        let deposit = public_event_bytes(&transferred(p2, vault), &p2);
        assert!(!contains(&deposit, p2.value()), "the sender as presented is an alias");
        assert!(contains(&deposit, vault.value()) && contains(&deposit, definition.value()), "the rest is kept");
        // The account as the recipient of a public transfer is public.
        assert!(contains(&public_event_bytes(&transferred(vault, p2), &p2), p2.value()));
        // Another event that carries the ID (an app writing it into its own event) is public.
        let mut written = transferred(p2, vault);
        written.event.selector = event_selector("deal::Recorded");
        assert!(contains(&public_event_bytes(&written, &p2), p2.value()));
        // An NFT transfer's sender is presented the same way.
        let mut nft = transferred(p2, vault);
        nft.event.selector = event_selector("nft::Transferred");
        assert!(!contains(&public_event_bytes(&nft, &p2), p2.value()));
        // The selector is the token program's own (sha256("token::Transferred")[..8]).
        assert_eq!(hex::encode(event_selector("token::Transferred")), hex::encode(&Sha256::digest(b"token::Transferred")[..8]));
    }

    /// A clear publication's sender is the alias too; its recipient and message are kept.
    #[test]
    fn a_publications_private_sender_is_its_alias() {
        let p2 = AccountId::new([0x93; 32]);
        let (program, vault) = (AccountId::new([0xf7; 32]), AccountId::new([0xdf; 32]));
        let body = lee_core::program::MessageBody { from: Actor::new(p2, program), to: Actor::new(vault, program), message: vec![1, 2, 3] };
        assert!(!contains(&public_publication_bytes(&body, &p2), p2.value()));
        let mut naming = body.clone();
        naming.message = p2.value().to_vec();
        assert!(contains(&public_publication_bytes(&naming, &p2), p2.value()), "a message that names the account is public");
        let to_p2 = lee_core::program::MessageBody { from: Actor::new(vault, program), to: Actor::new(p2, program), message: vec![] };
        assert!(contains(&public_publication_bytes(&to_p2, &p2), p2.value()));
    }

    /// 0.21.20 (deal-room spike S6): a private call not in a block when the wait ends is "not seen
    /// yet, still checking", never "not applied ... ask again"; a revert says its fee was charged.
    #[test]
    fn a_private_call_not_seen_yet_is_never_called_not_applied() {
        let hash = common::HashType([0x0c; 32]);
        let late = private_confirm_error(crate::NotSeenYet { hash, waited: Some(130), last_error: None }.into());
        let text = format!("{late:#}");
        assert!(text.starts_with(crate::NOT_SEEN_YET), "{text}");
        assert!(!text.contains("not applied") && !text.contains("ask again") && !text.contains("Nothing was spent"), "{text}");
        assert!(text.contains("don't send it again") && text.contains("names receipt"), "{text}");
        let reverted = private_confirm_error(anyhow!(crate::reverted_text(hash, Some(13843), Some(5_291_656))));
        assert!(format!("{reverted:#}").contains("but reverted") && format!("{reverted:#}").contains("its fee of 5291656 was charged"));
    }

    /// rfp-022 `docs/privacy-m5/repeat-claimers.md`: a private call reserves the fee at the head,
    /// whatever the account holds, and changes no other fee setting.
    #[test]
    fn a_private_call_prices_no_headroom_and_sets_nothing_else() {
        assert_eq!(PRIVATE_CALL_FEE_HEADROOM_BLOCKS, 0);
        let params = private_call_fee_params();
        assert_eq!(params.headroom_blocks, Some(0));
        assert_eq!(wallet::FeeParams { headroom_blocks: None, ..params }, wallet::FeeParams::default());
        // The rc3 wallet's reserve (`lez/wallet/src/lib.rs:1808`) with no headroom: the headroom
        // reserve is the fee at the head, so an empty and a funded payer reserve the same.
        let rc3_reserve = |headroom: u128, balance: u128, at_head: u128| headroom.min(balance).max(at_head);
        let at_head = 5_723_160;
        assert_eq!(rc3_reserve(at_head, 0, at_head), rc3_reserve(at_head, 40_000_000, at_head));
        // With the default 5 blocks they differ (the dry-run sample above: 9,300_135 at the ceiling).
        assert_ne!(rc3_reserve(9_300_135, 0, at_head), rc3_reserve(9_300_135, 40_000_000, at_head));
        // Public signer variant pins only payer and headroom_blocks, leaving every other field default.
        let signer = AccountId::new([7u8; 32]);
        let signer_params = private_call_fee_params_for(Some(signer));
        assert_eq!(signer_params.headroom_blocks, Some(0));
        assert_eq!(signer_params.payer, Some(AccountIdWithPrivacy::Public(signer)));
        assert_eq!(FeeParams { headroom_blocks: None, payer: None, ..signer_params }, FeeParams::default());
    }

    #[test]
    fn checked_call_accepts_public_signer_and_authorizes_false_and_token_programs() {
        let dir = crate::test_support::TempDir::new("privcall");
        let cfg = dir.join("wallet_config.json");
        let storage = dir.join("storage.json");
        std::fs::write(&cfg, serde_json::to_vec(&wallet::config::WalletConfig::default()).unwrap()).unwrap();
        let rpc = crate::rpc::Rpc::new("http://127.0.0.1:1", None).unwrap();
        let (mut w, _) = wallet::WalletCore::new_init_storage_with_client(cfg, storage, None, "", rpc).unwrap();
        let (priv_id, _) = w.create_new_account_private(None);
        let (pub_id, _) = w.create_new_account_public(None);
        let (other_priv, _) = w.create_new_account_private(None);
        let vest_prog = AccountId::new([0x11; 32]);
        let tok_prog = AccountId::new([0x22; 32]);
        let escrow_acct = AccountId::new([0x33; 32]);
        let client = Client { wallet: w, program: vest_prog, proved_ms: None, sending: None, catching_up: None };

        let input = CallInput {
            account: format!("Private/{priv_id}"),
            signer: Some(format!("Public/{pub_id}")),
            programs: vec![vest_prog.to_string(), tok_prog.to_string()],
            accounts: vec![
                serde_json::json!({ "actor": "signer", "program": "native" }),
                serde_json::json!({ "account": format!("Public/{escrow_acct}"), "program": tok_prog.to_string() }),
                serde_json::json!({ "actor": "account", "program": "native", "openings": true, "authorizes": false }),
                serde_json::json!({ "actor": "account", "program": tok_prog.to_string(), "openings": true, "authorizes": false }),
            ],
            message: "010203".to_owned(),
            openings: vec!["aa".repeat(32)],
            fee_payer: Some("signer".to_owned()),
            expect_digest: None,
            approved_at_most: None,
            token_programs: vec![tok_prog.to_string()],
            declared_tokens: Vec::new(),
        };
        let call = client.checked_call(&input).expect("valid signer private call");
        assert_eq!(call.account, priv_id);
        assert_eq!(call.signer, Some(pub_id));
        assert_eq!(call.fee_payer, FeePayerMode::Signer(pub_id));
        assert_eq!(call.mentions[0].actor, Actor::new(pub_id, vest_prog));
        assert!(!call.mentions[0].own && call.mentions[0].authorizes);
        assert_eq!(call.mentions[1].actor, Actor::new(pub_id, native_program()));
        assert!(!call.mentions[1].own && call.mentions[1].authorizes);
        assert_eq!(call.mentions[2].actor, Actor::new(escrow_acct, tok_prog));
        assert!(!call.mentions[2].own && !call.mentions[2].authorizes);
        assert_eq!(call.mentions[3].actor, Actor::new(priv_id, native_program()));
        assert!(call.mentions[3].own && !call.mentions[3].authorizes && call.mentions[3].with_openings);
        assert_eq!(call.mentions[4].actor, Actor::new(priv_id, tok_prog));
        assert!(call.mentions[4].own && !call.mentions[4].authorizes && call.mentions[4].with_openings);

        // Refuses Private/ entry (second private account).
        let bad_priv = CallInput {
            accounts: vec![serde_json::json!({ "account": format!("Private/{other_priv}"), "program": "native" })],
            ..CallInput {
                account: input.account.clone(),
                signer: input.signer.clone(),
                programs: input.programs.clone(),
                accounts: Vec::new(),
                message: input.message.clone(),
                openings: input.openings.clone(),
                fee_payer: input.fee_payer.clone(),
                expect_digest: None,
                approved_at_most: None,
                token_programs: Vec::new(),
                declared_tokens: Vec::new(),
            }
        };
        assert!(client.checked_call(&bad_priv).is_err());

        // Refuses fee_payer "signer" without signer.
        let no_signer = CallInput {
            account: input.account.clone(),
            signer: None,
            programs: vec![vest_prog.to_string()],
            accounts: Vec::new(),
            message: "01".to_owned(),
            openings: Vec::new(),
            fee_payer: Some("signer".to_owned()),
            expect_digest: None,
            approved_at_most: None,
            token_programs: Vec::new(),
            declared_tokens: Vec::new(),
        };
        assert!(client.checked_call(&no_signer).is_err());

        // Refuses {"actor": "signer"} without signer.
        let bad_actor = CallInput {
            accounts: vec![serde_json::json!({ "actor": "signer", "program": "native" })],
            fee_payer: Some("account".to_owned()),
            ..no_signer
        };
        assert!(client.checked_call(&bad_actor).is_err());
    }

    #[test]
    fn dry_run_helpers_accept_u128_and_option_shapes() {
        let payer = AccountId::new([9u8; 32]);
        assert_eq!(42u128.as_opt_u128(), Some(42));
        assert_eq!(Some(42u128).as_opt_u128(), Some(42));
        assert_eq!(None::<u128>.as_opt_u128(), None);
        let fee = lee::FeeDeclaration::new(payer, 100_000, 0, 1_000_000);
        assert_eq!(fee.payer_account(), Some(payer));
        assert_eq!(Some(fee).payer_account(), Some(payer));
        assert_eq!(None::<lee::FeeDeclaration>.payer_account(), None);
    }

    #[test]
    fn unregistered_token_program_holdings_decode_from_empty_before_state() {
        let tok_prog = AccountId::new([0x55; 32]);
        let def = AccountId::new([0x77; 32]);
        let empty: &[u8] = &[];
        assert_eq!(token_holdings(empty), Some(BTreeMap::new()));

        let mut map = BTreeMap::new();
        map.insert(def, 606_001_u128);
        let encoded = borsh::to_vec(&token_core::TokenState::Holdings(map.clone())).unwrap();

        // Program is NOT in known_token_programs, yet before=[] and after=Holdings must still
        // classify as token holdings (P5) rather than opaque "data".
        let known_programs = BTreeSet::new();
        let no_declared = BTreeSet::new();
        assert!(own_program_is_token(&tok_prog, empty, &encoded, &known_programs, &no_declared));
        assert_eq!(token_holdings_with_declared(empty, &no_declared), Some(BTreeMap::new()));
        assert_eq!(token_holdings_with_declared(&encoded, &no_declared), Some(map.clone()));

        // Tagged single-holding layout (49 bytes) decodes ONLY when the definition is declared.
        let mut tagged = Vec::with_capacity(49);
        tagged.push(1u8);
        tagged.extend_from_slice(&[0x77; 32]);
        tagged.extend_from_slice(&606_001_u128.to_le_bytes());
        assert_eq!(token_holdings_with_declared(&tagged, &no_declared), None);
        let mut declared = BTreeSet::new();
        declared.insert(def);
        assert!(own_program_is_token(&tok_prog, empty, &tagged, &known_programs, &declared));
        assert_eq!(token_holdings_with_declared(&tagged, &declared), Some(map));

        // Arbitrary non-token data does not classify as token holdings.
        assert!(!own_program_is_token(&tok_prog, empty, b"opaque-schedule-bytes", &known_programs, &declared));
    }

    #[test]
    fn token_definition_name_and_supply_decode_with_extra_trailing_fields() {
        // TokenState::Definition (1) + TokenDefinition::Fungible (0) + borsh string "VESTTEST"
        // + u128 total_supply + arbitrary extra trailing metadata/authority bytes.
        let mut raw = Vec::new();
        raw.push(1u8);
        raw.push(0u8);
        raw.extend_from_slice(&(8u32.to_le_bytes()));
        raw.extend_from_slice(b"VESTTEST");
        raw.extend_from_slice(&(100_000_000_u128.to_le_bytes()));
        raw.extend_from_slice(&[0u8, 2u8, 9u8, 8u8, 7u8]);

        assert_eq!(token_supply(&raw), Some(("VESTTEST".to_owned(), 100_000_000)));
        assert_eq!(token_definition_name(&raw), Some("VESTTEST".to_owned()));

        // Holdings bytes (tag 0) must not decode as a definition name.
        let mut map = BTreeMap::new();
        map.insert(AccountId::new([0x77; 32]), 500_u128);
        let holdings = borsh::to_vec(&token_core::TokenState::Holdings(map)).unwrap();
        assert_eq!(token_supply(&holdings), None);
        assert_eq!(token_definition_name(&holdings), None);
    }
}
