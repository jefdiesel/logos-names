//! The Names app's Swap screen (Names 0.22, extended in 0.23): Logos's AMM, through the bundled
//! names tool's `names swap quote` and `names swap`. Offers the network profile's tokens plus any
//! token the person added with "Add a token" (`tokens-added.json`), each once: symbol, name and
//! decimals come from the profile when listed, else from the on-chain token definition (reusing
//! Assets' cache). Decimals are never guessed: when unknown (`None`), amounts are read and shown
//! in base units and said so. All amount maths is here, in u128: QML has no BigInt and 18-decimal
//! amounts pass 2^53.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::profile::{KnownToken, WrappedNative};
use crate::registry::{self, AccountId};

/// Sentinel identifier for native LEZ in Swap pairs (only paired with the profile's
/// `wrapped_native` token for 1:1 wrap/unwrap).
pub const NATIVE_LEZ: &str = "LEZ";

/// Direction of a 1:1 LEZ <-> wrapped_native operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapMode {
    Wrap,
    Unwrap,
}

/// Deterministic wLEZ PDAs derived from the wLEZ program ID (matching `wlez_core::Pdas::derive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WlezPdas {
    pub settings: AccountId,
    pub vault: AccountId,
    pub definition: AccountId,
    pub burn_holding: AccountId,
}

fn sha256_domain(domain: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.finalize().into()
}

pub fn wlez_settings_seed() -> [u8; 32] {
    sha256_domain(b"/wlez/v1/settings")
}

pub fn wlez_vault_seed() -> [u8; 32] {
    sha256_domain(b"/wlez/v1/vault")
}

pub fn wlez_definition_seed() -> [u8; 32] {
    sha256_domain(b"/wlez/v1/definition")
}

pub fn wlez_burn_holding_seed() -> [u8; 32] {
    sha256_domain(b"/wlez/v1/burn_holding")
}

/// Derives all four wLEZ PDAs for `program` (matching `wlez_core::Pdas::derive`).
pub fn wlez_pdas(program: &AccountId) -> WlezPdas {
    WlezPdas {
        settings: registry::pda(program, &wlez_settings_seed()),
        vault: registry::pda(program, &wlez_vault_seed()),
        definition: registry::pda(program, &wlez_definition_seed()),
        burn_holding: registry::pda(program, &wlez_burn_holding_seed()),
    }
}

/// Borsh encoding of `wlez_core::Instruction::Wrap { from, to_holding, amount }` (variant 1, 81 bytes).
pub fn wlez_wrap_message(from: &AccountId, to_holding: &AccountId, amount: u128) -> Vec<u8> {
    let mut out = Vec::with_capacity(81);
    out.push(1);
    out.extend_from_slice(from);
    out.extend_from_slice(to_holding);
    out.extend_from_slice(&amount.to_le_bytes());
    out
}

/// Borsh encoding of `wlez_core::Instruction::Unwrap { from_holding, to, amount }` (variant 2, 81 bytes).
pub fn wlez_unwrap_message(from_holding: &AccountId, to: &AccountId, amount: u128) -> Vec<u8> {
    let mut out = Vec::with_capacity(81);
    out.push(2);
    out.extend_from_slice(from_holding);
    out.extend_from_slice(to);
    out.extend_from_slice(&amount.to_le_bytes());
    out
}

fn canonical_account_text(text: &str) -> Option<String> {
    registry::parse_account(text.trim()).ok().map(|id| registry::account_text(&id))
}

/// Whether `(from, to)` is a 1:1 LEZ <-> `wrapped_native` pair. Matches ONLY the profile's exact
/// `wrapped_native.definition` address — never a look-alike token of the same name.
pub fn detect_wrap_mode(from: &str, to: &str, wrapped: Option<&WrappedNative>) -> Option<WrapMode> {
    let w = wrapped?;
    let want_def = canonical_account_text(&w.definition)?;
    let from_t = from.trim();
    let to_t = to.trim();
    if from_t.eq_ignore_ascii_case(NATIVE_LEZ) && canonical_account_text(to_t).as_deref() == Some(want_def.as_str()) {
        return Some(WrapMode::Wrap);
    }
    if to_t.eq_ignore_ascii_case(NATIVE_LEZ) && canonical_account_text(from_t).as_deref() == Some(want_def.as_str()) {
        return Some(WrapMode::Unwrap);
    }
    None
}

/// Exact 1:1 quote view for Wrap (LEZ -> wLEZ) or Unwrap (wLEZ -> LEZ): no pool, no pool fee,
/// no slippage, no minimum-out.
pub fn wrap_quote_view(mode: WrapMode, wrapped: &WrappedNative, base: u128) -> Value {
    let sym = crate::text::clean_text(&wrapped.symbol, 24);
    let sym = if sym.is_empty() { "wLEZ".to_owned() } else { sym };
    let amt = grouped_digits(&base.to_string());
    let (from, to, pay_shown, get_shown, headline, mode_str) = match mode {
        WrapMode::Wrap => (
            NATIVE_LEZ.to_owned(),
            wrapped.definition.clone(),
            format!("{amt} LEZ"),
            format!("{amt} {sym}"),
            format!("Wrap {amt} LEZ into {amt} {sym}"),
            "wrap",
        ),
        WrapMode::Unwrap => (
            wrapped.definition.clone(),
            NATIVE_LEZ.to_owned(),
            format!("{amt} {sym}"),
            format!("{amt} LEZ"),
            format!("Unwrap {amt} {sym} into {amt} LEZ"),
            "unwrap",
        ),
    };
    json!({
        "from": from,
        "to": to,
        "amount": base.to_string(),
        "amount_out": base.to_string(),
        "min_out": base.to_string(),
        "mode": mode_str,
        "headline": headline,
        "pay_shown": pay_shown,
        "get_shown": get_shown,
        "min_shown": get_shown,
        "fee_shown": "None (network fee only)",
        "impact_shown": "0.00%",
        "impact_high": false,
        "slippage_shown": "",
        "from_decimals": 0,
        "to_decimals": 0,
    })
}

/// Step 9 look-alike check: returns `"Not the <sym> in this network's list. Check its address."`
/// when `name` matches (case-insensitively) a profile token's symbol or name, or the profile's
/// `wrapped_native` symbol, while `definition` is a DIFFERENT address. Returns `None` when
/// `definition` IS that profile/wrapped_native token or when there is no name collision.
pub fn lookalike_warning(
    definition: &str,
    name: Option<&str>,
    profile_tokens: &[KnownToken],
    wrapped: Option<&WrappedNative>,
) -> Option<String> {
    let raw = name.map(|s| crate::text::clean_remote(s.trim(), 64)).unwrap_or_default();
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let def_norm = canonical_account_text(definition).unwrap_or_else(|| definition.trim().to_owned());
    if def_norm.is_empty() {
        return None;
    }
    // Never flag a token whose definition address actually matches the profile or wrapped_native.
    if let Some(w) = wrapped {
        if canonical_account_text(&w.definition).as_deref() == Some(def_norm.as_str()) {
            return None;
        }
    }
    if profile_tokens.iter().any(|t| canonical_account_text(&t.definition).as_deref() == Some(def_norm.as_str())) {
        return None;
    }
    if let Some(w) = wrapped {
        if !w.definition.trim().is_empty() && !w.symbol.trim().is_empty() && lower == w.symbol.trim().to_ascii_lowercase() {
            let sym = crate::text::clean_text(w.symbol.trim(), 24);
            return Some(format!("Not the {sym} in this network's list. Check its address."));
        }
    }
    for t in profile_tokens {
        let sym_l = t.symbol.trim().to_ascii_lowercase();
        let name_l = t.name.trim().to_ascii_lowercase();
        if (!sym_l.is_empty() && lower == sym_l) || (!name_l.is_empty() && lower == name_l) {
            let sym = crate::text::clean_text(t.symbol.trim(), 24);
            return Some(format!("Not the {sym} in this network's list. Check its address."));
        }
    }
    None
}

/// The slippage a quote's "at least" allows (1%), as the names tool's default.
pub const SLIPPAGE_BPS: u128 = 100;
const BPS: u128 = 10_000;

/// A token Swap can trade: either one listed by the network profile (known `decimals`) or one
/// the person added with "Add a token" (`decimals: None` when the chain stores no decimals).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapToken {
    pub symbol: String,
    pub name: String,
    pub definition: String,
    /// Decimal places when known (from the profile, or an explicit definition field); `None`
    /// means decimals can't be read, so amounts stay in base units.
    pub decimals: Option<u8>,
}

impl SwapToken {
    pub fn from_known(token: &KnownToken) -> Self {
        Self {
            symbol: token.symbol.clone(),
            name: token.name.clone(),
            definition: token.definition.clone(),
            decimals: Some(token.decimals),
        }
    }
}

/// A profile token, by its definition's account ID; refused for any other.
pub fn known<'a>(tokens: &'a [KnownToken], definition: &str) -> Result<&'a KnownToken, String> {
    let id = registry::parse_account(definition.trim()).map_err(|_| "choose a token from the list".to_owned())?;
    let text = registry::account_text(&id);
    tokens
        .iter()
        .find(|token| registry::parse_account(token.definition.trim()).ok().map(|known| registry::account_text(&known)) == Some(text.clone()))
        .ok_or_else(|| "Swap offers only the network's own tokens".to_owned())
}

/// Resolves a token for Swap from the network profile's tokens plus the tokens added with "Add a
/// token" (`tokens_added`, current token program only: `older != true`). Profile metadata wins
/// when listed (never duplicated); otherwise uses the added token's definition name (or Assets'
/// cached on-chain name via `cached_name`), with `decimals: None` when unknown.
pub fn resolve(
    profile: &[KnownToken],
    added: &[Value],
    definition: &str,
    cached_name: impl FnOnce(&registry::AccountId) -> Option<String>,
) -> Result<SwapToken, String> {
    resolve_with_wrapped(profile, None, added, definition, cached_name)
}

/// Like [`resolve`], also recognizing the profile's `wrapped_native` token (by exact definition
/// address, 0 decimals) so AMM swaps involving wLEZ work without duplicating it in `tokens`.
pub fn resolve_with_wrapped(
    profile: &[KnownToken],
    wrapped: Option<&WrappedNative>,
    added: &[Value],
    definition: &str,
    cached_name: impl FnOnce(&registry::AccountId) -> Option<String>,
) -> Result<SwapToken, String> {
    let id = registry::parse_account(definition.trim()).map_err(|_| "choose a token from the list".to_owned())?;
    let text = registry::account_text(&id);
    if let Some(token) = profile
        .iter()
        .find(|token| registry::parse_account(token.definition.trim()).ok().map(|known| registry::account_text(&known)) == Some(text.clone()))
    {
        return Ok(SwapToken {
            symbol: token.symbol.clone(),
            name: token.name.clone(),
            definition: text,
            decimals: Some(token.decimals),
        });
    }
    if let Some(w) = wrapped {
        if canonical_account_text(&w.definition).as_deref() == Some(text.as_str()) {
            let sym = crate::text::clean_text(&w.symbol, 24);
            let sym = if sym.is_empty() { "wLEZ".to_owned() } else { sym };
            return Ok(SwapToken {
                symbol: sym,
                name: "Wrapped LEZ".to_owned(),
                definition: text,
                decimals: Some(0),
            });
        }
    }
    if let Some(entry) = added.iter().find(|entry| {
        entry["older"] != true
            && entry["definition"]
                .as_str()
                .and_then(|d| registry::parse_account(d.trim()).ok())
                .map(|a| registry::account_text(&a))
                == Some(text.clone())
    }) {
        let from_entry = entry["name"].as_str().map(|s| crate::text::clean_remote(s.trim(), 24)).filter(|s| !s.is_empty());
        let from_cache = || cached_name(&id).map(|s| crate::text::clean_remote(s.trim(), 24)).filter(|s| !s.is_empty());
        let label = from_entry.or_else(from_cache).unwrap_or_else(|| format!("token {}", crate::provider::short(&text)));
        let decimals = entry["decimals"].as_u64().filter(|d| *d <= 38).map(|d| d as u8);
        return Ok(SwapToken { symbol: label.clone(), name: label, definition: text, decimals });
    }
    Err("Swap offers the network's tokens and tokens you added with Add a token".to_owned())
}

/// A typed whole amount ("1.5", "1,000", "0.25") in base units with `decimals`. Refuses signs,
/// exponents, more fraction digits than the token has, zero and anything past u128.
pub fn base_units(text: &str, decimals: u8) -> Result<u128, String> {
    let typed: String = text.trim().chars().filter(|c| *c != ',' && *c != '_' && *c != ' ').collect();
    if typed.is_empty() {
        return Err("type an amount".to_owned());
    }
    let (whole, fraction) = typed.split_once('.').unwrap_or((typed.as_str(), ""));
    if whole.is_empty() && fraction.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return Err("an amount is written in digits, like 1.5".to_owned());
    }
    if fraction.len() > usize::from(decimals) {
        return Err(format!("this token has {decimals} decimal places at most"));
    }
    let digits = format!("{whole}{fraction:0<width$}", width = usize::from(decimals));
    let digits = digits.trim_start_matches('0');
    let base = if digits.is_empty() { 0 } else { digits.parse::<u128>().map_err(|_| "that amount is too large".to_owned())? };
    if base == 0 {
        return Err("the amount must be more than 0".to_owned());
    }
    Ok(base)
}

/// A typed Swap amount when `decimals` may be unknown (`None`): uses [`base_units`] when decimals
/// are known, and accepts only whole-integer base units (refusing decimal points) when unknown.
pub fn base_units_opt(text: &str, decimals: Option<u8>) -> Result<u128, String> {
    match decimals {
        Some(places) => base_units(text, places),
        None => {
            let typed: String = text.trim().chars().filter(|c| *c != ',' && *c != '_' && *c != ' ').collect();
            if typed.is_empty() {
                return Err("type an amount in base units".to_owned());
            }
            if typed.contains('.') {
                return Err("enter a whole number of base units: this token's decimals aren't known".to_owned());
            }
            if !typed.bytes().all(|b| b.is_ascii_digit()) {
                return Err("enter a whole number of base units, like 1000".to_owned());
            }
            let digits = typed.trim_start_matches('0');
            let base = if digits.is_empty() { 0 } else { digits.parse::<u128>().map_err(|_| "that amount is too large".to_owned())? };
            if base == 0 {
                return Err("the amount must be more than 0".to_owned());
            }
            Ok(base)
        }
    }
}

fn grouped_digits(whole: &str) -> String {
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped
}

fn token_label(token: &SwapToken) -> String {
    let sym = crate::text::clean_text(&token.symbol, 24);
    if !sym.is_empty() {
        return sym;
    }
    let name = crate::text::clean_text(&token.name, 24);
    if !name.is_empty() {
        return name;
    }
    format!("token {}", crate::provider::short(&token.definition))
}

/// Base units as whole tokens: "1,234.5 TKNA" (integer part grouped, no trailing zeros).
pub fn shown(base: u128, token: &KnownToken) -> String {
    shown_token(base, &SwapToken::from_known(token))
}

/// Base units for a [`SwapToken`]: whole tokens ("1,234.5 TKNA") when `decimals` is known, or
/// grouped base units ("1,234 base units of Pepe") when decimals aren't known.
pub fn shown_token(base: u128, token: &SwapToken) -> String {
    let digits = base.to_string();
    let label = token_label(token);
    let Some(decimals) = token.decimals else {
        let grouped = grouped_digits(&digits);
        let unit = if base == 1 { "base unit" } else { "base units" };
        return format!("{grouped} {unit} of {label}");
    };
    let places = usize::from(decimals);
    let (whole, fraction) = if digits.len() > places {
        let (w, f) = digits.split_at(digits.len() - places);
        (w.to_owned(), f.to_owned())
    } else {
        ("0".to_owned(), format!("{digits:0>places$}"))
    };
    let grouped = grouped_digits(&whole);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() { format!("{grouped} {label}") } else { format!("{grouped}.{fraction} {label}") }
}

/// The least output a quote allows: `amount_out` less `bps`, floored, at least 1 (as the names
/// tool's `min_amount_out_for_slippage`, without overflow).
pub fn min_out(amount_out: u128, bps: u128) -> u128 {
    let keep = BPS - bps.min(BPS - 1);
    ((amount_out / BPS) * keep + (amount_out % BPS) * keep / BPS).max(1)
}

/// `names swap quote --json` for `base` units of `from` into `to`.
pub fn quote_args(from: &SwapToken, to: &SwapToken, base: u128) -> Result<Vec<String>, String> {
    let (from, to) = pair(from, to)?;
    Ok(vec!["swap".into(), "quote".into(), format!("--from={from}"), format!("--to={to}"), format!("--amount={base}"), "--json".into()])
}

/// `names swap --json` from the account holding `from` (`input`) into `output`, signing exactly the
/// `min` the person saw. An empty `input` pays from the tokens received at the main account's
/// receive address (its ATA): the names tool moves them to the token's own account first.
pub fn swap_args(from: &SwapToken, to: &SwapToken, base: u128, input: &str, output: &str, min: u128) -> Result<Vec<String>, String> {
    let (from_id, to_id) = pair(from, to)?;
    let account = |text: &str, what: &str| -> Result<String, String> {
        let text = text.trim();
        if text.starts_with("Private/") {
            return Err(format!("the {what} account is public: swaps run on public accounts"));
        }
        let id = registry::parse_account(text.strip_prefix("Public/").unwrap_or(text)).map_err(|_| format!("the {what} account is written Public/<id>"))?;
        Ok(registry::account_text(&id))
    };
    let input = if input.trim().is_empty() { String::new() } else { account(input, "paying")? };
    let mut args = vec!["swap".into(), format!("--from={from_id}"), format!("--to={to_id}"), format!("--amount={base}")];
    if !input.is_empty() {
        args.push(format!("--input-account={input}"));
    }
    if !output.trim().is_empty() {
        let output = account(output, "receiving")?;
        if output == input {
            return Err("the paying and receiving accounts must differ: an account holds only one token".to_owned());
        }
        args.push(format!("--output-account={output}"));
    }
    if min == 0 {
        return Err("get a quote first".to_owned());
    }
    args.extend([format!("--min-out={min}"), "--json".into()]);
    Ok(args)
}

fn pair(from: &SwapToken, to: &SwapToken) -> Result<(String, String), String> {
    let from_id = registry::parse_account(from.definition.trim()).map_err(|_| "that token has no valid ID".to_owned())?;
    let to_id = registry::parse_account(to.definition.trim()).map_err(|_| "that token has no valid ID".to_owned())?;
    if from_id == to_id {
        return Err("choose two different tokens".to_owned());
    }
    Ok((registry::account_text(&from_id), registry::account_text(&to_id)))
}

/// Names 0.23.3: a pool action's kind, as the app says it.
pub fn pool_kind(kind: &str) -> Result<&'static str, String> {
    match kind.trim() {
        "create" => Ok("pool"),
        "add" => Ok("add"),
        "remove" => Ok("remove"),
        _ => Err("choose create, add or remove".to_owned()),
    }
}

/// What a person agreed to on a checked pool plan (`agreed` in the names tool's dry run), in base
/// units and in the app's a/b order: sent back so the send can't move at a worse price.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolAgreed {
    pub max_a: Option<u128>,
    pub max_b: Option<u128>,
    pub min_lp: Option<u128>,
    pub lp: Option<u128>,
    pub min_a: Option<u128>,
    pub min_b: Option<u128>,
}

/// Splits the app's "account_a,account_b[,key=value…]" (either account may be empty: the token's
/// own account, topped up from the receive address; keys max_a, max_b, min_lp, lp, min_a, min_b
/// in base-unit digits) into checked `Public/<id>` texts and the agreed values.
pub fn pool_options(options: &str) -> Result<(String, String, PoolAgreed), String> {
    let mut parts = options.split(',');
    let (a, b) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut agreed = PoolAgreed::default();
    for part in parts.map(str::trim).filter(|p| !p.is_empty()) {
        let (key, value) = part.split_once('=').ok_or_else(|| "the checked plan's values are written key=value".to_owned())?;
        let value = value.trim();
        if value.is_empty() || value.len() > 39 || !value.bytes().all(|c| c.is_ascii_digit()) {
            return Err(format!("the checked plan's {key} isn't a whole number"));
        }
        let value = value.parse::<u128>().map_err(|_| format!("the checked plan's {key} is too large"))?;
        let slot = match key.trim() {
            "max_a" => &mut agreed.max_a,
            "max_b" => &mut agreed.max_b,
            "min_lp" => &mut agreed.min_lp,
            "lp" => &mut agreed.lp,
            "min_a" => &mut agreed.min_a,
            "min_b" => &mut agreed.min_b,
            _ => return Err("the checked plan has an unknown value".to_owned()),
        };
        *slot = Some(value);
    }
    let (a, b) = pool_accounts_pair(a, b)?;
    Ok((a, b, agreed))
}

fn pool_accounts_pair(a: &str, b: &str) -> Result<(String, String), String> {
    let one = |text: &str| -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(String::new());
        }
        if text.starts_with("Private/") {
            return Err("pools take tokens from public accounts".to_owned());
        }
        let id = registry::parse_account(text.strip_prefix("Public/").unwrap_or(text)).map_err(|_| "an account is written Public/<id>".to_owned())?;
        // The names tool takes `Public/<id>` (a bare id is refused there).
        Ok(format!("Public/{}", registry::account_text(&id)))
    };
    Ok((one(a)?, one(b)?))
}

/// `names swap pool|add|remove --json [--dry-run]` for the `a`/`b` pool. `base_a`/`base_b`:
/// the deposits (create: both; add: one or both, 0 = worked out at the pool's ratio); for
/// remove, `base_a` is the LP tokens to burn (0 = all).
#[allow(clippy::too_many_arguments)]
pub fn pool_args(kind: &str, a: &SwapToken, b: &SwapToken, base_a: u128, base_b: u128, account_a: &str, account_b: &str, agreed: PoolAgreed, dry_run: bool) -> Result<Vec<String>, String> {
    let command = pool_kind(kind)?;
    // A send of an add or a removal carries what the checked plan showed (never recomputed).
    if !dry_run && command == "add" && (agreed.max_a.is_none() || agreed.max_b.is_none() || agreed.min_lp.is_none()) {
        return Err("check it first".to_owned());
    }
    if !dry_run && command == "remove" && (agreed.lp.is_none() || agreed.min_a.is_none() || agreed.min_b.is_none()) {
        return Err("check it first".to_owned());
    }
    let (base_a, base_b) = match command {
        "add" if !dry_run => (agreed.max_a.unwrap_or(0), agreed.max_b.unwrap_or(0)),
        "remove" if !dry_run => (agreed.lp.unwrap_or(0), 0),
        _ => (base_a, base_b),
    };
    let (a_id, b_id) = pair(a, b)?;
    let mut args = vec!["swap".to_owned(), command.to_owned(), format!("--a={a_id}"), format!("--b={b_id}")];
    match command {
        "pool" => {
            if base_a == 0 || base_b == 0 {
                return Err("a new pool needs an amount of both tokens".to_owned());
            }
            args.extend([format!("--amount-a={base_a}"), format!("--amount-b={base_b}")]);
        }
        "add" => {
            if base_a == 0 && base_b == 0 {
                return Err("give an amount of one of the two tokens".to_owned());
            }
            if base_a > 0 {
                args.push(format!("--amount-a={base_a}"));
            }
            if base_b > 0 {
                args.push(format!("--amount-b={base_b}"));
            }
        }
        _ => {
            if base_a > 0 {
                args.push(format!("--lp-amount={base_a}"));
            }
        }
    }
    if !dry_run {
        if let (Some(min), "add") = (agreed.min_lp, command) {
            args.push(format!("--min-lp={min}"));
        }
        if command == "remove" {
            args.extend([format!("--min-a={}", agreed.min_a.unwrap_or(0)), format!("--min-b={}", agreed.min_b.unwrap_or(0))]);
        }
    }
    if command != "remove" {
        if !account_a.is_empty() {
            args.push(format!("--account-a={account_a}"));
        }
        if !account_b.is_empty() {
            args.push(format!("--account-b={account_b}"));
        }
        if !account_a.is_empty() && account_a == account_b {
            return Err("the two tokens come from two different accounts: an account holds only one token".to_owned());
        }
    }
    if dry_run {
        args.push("--dry-run".to_owned());
    }
    args.push("--json".to_owned());
    Ok(args)
}

/// `names swap pools --json` over the space- or comma-separated token `definitions` (at most 24).
pub fn pools_args(definitions: &str) -> Result<Vec<String>, String> {
    let mut args = vec!["swap".to_owned(), "pools".to_owned()];
    let mut seen = Vec::new();
    for text in definitions.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()) {
        let id = registry::parse_account(text).map_err(|_| "a token has no valid ID".to_owned())?;
        let id = registry::account_text(&id);
        if !seen.contains(&id) {
            seen.push(id);
        }
    }
    if seen.len() < 2 {
        return Ok(Vec::new());
    }
    if seen.len() > 24 {
        return Err("at most 24 tokens at a time".to_owned());
    }
    for id in seen {
        args.push(format!("--token={id}"));
    }
    args.push("--json".to_owned());
    Ok(args)
}

/// Plain message when no AMM pool exists for `from` and `to`.
pub fn no_pool_message(from: &SwapToken, to: &SwapToken) -> String {
    format!("There's no pool for {} and {} yet.", token_label(from), token_label(to))
}

/// Maps a `names swap quote` failure: strips raw CLI error wrappers, turns missing-pool
/// answers into `"There's no pool for <A> and <B> yet."`, and rewrites legacy raw-base-unit
/// too-small errors into whole tokens.
pub fn quote_error(err: String, from: &SwapToken, to: &SwapToken, base: u128) -> String {
    let cleaned = err
        .trim()
        .trim_start_matches("The names CLI failed:")
        .trim()
        .trim_start_matches("Error:")
        .trim()
        .to_owned();
    let lower = cleaned.to_ascii_lowercase();
    if lower.contains("no amm pool exists") || lower.contains("there's no pool for ") || lower.contains("no pool for ") || lower.contains("pool does not exist") {
        return no_pool_message(from, to);
    }
    if lower.contains("too small to produce any output") {
        return format!(
            "{} is too small for this pool: it would get less than {}.",
            shown_token(base, from),
            shown_token(1, to)
        );
    }
    cleaned
}

fn digits(value: &Value) -> Option<u128> {
    value.as_str().filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).and_then(|text| text.parse().ok())
}

fn named_from_answer(token: &SwapToken, answer_name: &Value) -> SwapToken {
    if !token.symbol.starts_with("token ") {
        return token.clone();
    }
    let Some(raw) = answer_name.as_str().map(|s| crate::text::clean_remote(s.trim(), 24)).filter(|s| !s.is_empty()) else {
        return token.clone();
    };
    SwapToken { symbol: raw.clone(), name: raw, ..token.clone() }
}

/// What the Swap screen shows from the names tool's quote: base strings to send back and display
/// strings to show; `min` is what the swap will sign.
pub fn quote_view(answer: &Value, from: &SwapToken, to: &SwapToken, base: u128) -> Result<Value, String> {
    let out = digits(&answer["amount_out"]).filter(|out| *out > 0).ok_or("the quote gives no output amount")?;
    let fee = digits(&answer["fee"]).unwrap_or(0);
    let min = min_out(out, SLIPPAGE_BPS);
    let impact = answer["price_impact_bps"].as_u64().unwrap_or(0);
    let from = named_from_answer(from, &answer["token_in_name"]);
    let to = named_from_answer(to, &answer["token_out_name"]);
    let mut view = json!({
        "from": from.definition, "to": to.definition,
        "amount": base.to_string(), "amount_out": out.to_string(), "min_out": min.to_string(),
        "pay_shown": shown_token(base, &from), "get_shown": shown_token(out, &to), "min_shown": shown_token(min, &to),
        "fee_shown": shown_token(fee, &from),
        "impact_shown": format!("{}.{:02}%", impact / 100, impact % 100),
        "impact_high": impact >= 500,
        "slippage_shown": "1%",
        "from_decimals": from.decimals,
        "to_decimals": to.decimals,
    });
    if let Some(about) = digits(&answer["network_fee_about"]) {
        view["network_fee_about"] = json!(about.to_string());
    }
    if let Some(at_most) = digits(&answer["network_fee_at_most"]) {
        view["network_fee_at_most"] = json!(at_most.to_string());
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(symbol: &str, byte: u8, decimals: u8) -> KnownToken {
        KnownToken { symbol: symbol.into(), name: symbol.into(), definition: registry::account_text(&[byte; 32]), decimals }
    }

    fn swap_tok(symbol: &str, byte: u8, decimals: Option<u8>) -> SwapToken {
        SwapToken { symbol: symbol.into(), name: symbol.into(), definition: registry::account_text(&[byte; 32]), decimals }
    }

    #[test]
    fn whole_amounts_become_base_units_and_back() {
        assert_eq!(base_units("1.5", 18), Ok(1_500_000_000_000_000_000));
        assert_eq!(base_units("1,000", 2), Ok(100_000));
        assert_eq!(base_units(".25", 2), Ok(25));
        assert_eq!(base_units("7", 0), Ok(7));
        for bad in ["", "0", "0.0", "-1", "1e3", "1.2.3", "abc", "1.234"] {
            assert!(base_units(bad, 2).is_err(), "{bad}");
        }
        assert!(base_units("999999999999999999999999", 18).is_err(), "past u128");
        let t = token("TKNA", 1, 18);
        assert_eq!(shown(1_500_000_000_000_000_000, &t), "1.5 TKNA");
        assert_eq!(shown(1_234_000_000_000_000_000_000, &t), "1,234 TKNA");
        assert_eq!(shown(1, &t), "0.000000000000000001 TKNA");
        assert_eq!(shown(5, &token("X", 2, 0)), "5 X");
    }

    #[test]
    fn unknown_decimals_stay_in_base_units_and_never_guess() {
        assert_eq!(base_units_opt("1,500", None), Ok(1_500));
        assert_eq!(base_units_opt("42", None), Ok(42));
        assert!(base_units_opt("1.5", None).unwrap_err().contains("base units"));
        assert!(base_units_opt("0", None).is_err());
        assert!(base_units_opt("", None).is_err());
        assert!(base_units_opt("-5", None).is_err());
        let added = swap_tok("Acorn", 9, None);
        assert_eq!(shown_token(1_500, &added), "1,500 base units of Acorn");
        assert_eq!(shown_token(1, &added), "1 base unit of Acorn");
    }

    #[test]
    fn resolve_merges_profile_and_added_without_duplicates_or_legacy() {
        let a = token("TKNA", 1, 18);
        let added_def = registry::account_text(&[3; 32]);
        let legacy_def = registry::account_text(&[4; 32]);
        let unnamed_def = registry::account_text(&[5; 32]);
        let added = vec![
            json!({ "definition": a.definition, "name": "Ignored", "account": "Public/A", "older": false }),
            json!({ "definition": added_def, "name": "Acorn", "account": "Public/B", "older": false }),
            json!({ "definition": legacy_def, "name": "OldTok", "account": "Public/C", "older": true }),
            json!({ "definition": unnamed_def, "name": null, "account": "Public/D", "older": false }),
        ];
        // Profile wins over added when both list the same definition.
        let r_prof = resolve(&[a.clone()], &added, &a.definition, |_| None).unwrap();
        assert_eq!((r_prof.symbol.as_str(), r_prof.decimals), ("TKNA", Some(18)));
        // Added token resolves with its definition name and unknown decimals (None).
        let r_added = resolve(&[a.clone()], &added, &added_def, |_| None).unwrap();
        assert_eq!((r_added.symbol.as_str(), r_added.decimals), ("Acorn", None));
        // Added token with null name reuses Assets' cached on-chain name.
        let r_cached = resolve(&[a.clone()], &added, &unnamed_def, |_| Some("Mint".into())).unwrap();
        assert_eq!((r_cached.symbol.as_str(), r_cached.decimals), ("Mint", None));
        // Legacy token program entries and unlisted tokens are refused.
        assert!(resolve(&[a.clone()], &added, &legacy_def, |_| None).is_err());
        assert!(resolve(&[a], &added, &registry::account_text(&[6; 32]), |_| None).is_err());
    }

    #[test]
    fn the_minimum_matches_the_tool_and_never_overflows() {
        assert_eq!(min_out(10_000, 100), 9_900);
        assert_eq!(min_out(1, 100), 1);
        assert_eq!(min_out(u128::MAX, 100), u128::MAX / 10_000 * 9_900 + (u128::MAX % 10_000) * 9_900 / 10_000);
    }

    #[test]
    fn the_tool_is_asked_exactly_what_the_person_saw() {
        let (a, b) = (swap_tok("TKNA", 1, Some(18)), swap_tok("TKNB", 2, Some(18)));
        let q = quote_args(&a, &b, 5).unwrap();
        assert_eq!(q[..2], ["swap".to_owned(), "quote".to_owned()]);
        assert!(quote_args(&a, &a, 5).is_err());
        let input = format!("Public/{}", registry::account_text(&[7; 32]));
        let output = format!("Public/{}", registry::account_text(&[8; 32]));
        let args = swap_args(&a, &b, 5, &input, &output, 4).unwrap();
        assert!(args.contains(&"--min-out=4".to_owned()) && args.contains(&"--json".to_owned()));
        assert!(args.iter().any(|arg| arg.starts_with("--output-account=")));
        assert!(swap_args(&a, &b, 5, &input, "", 4).unwrap().iter().all(|arg| !arg.starts_with("--output-account=")));
        assert!(swap_args(&a, &b, 5, &input, &input, 4).is_err());
        assert!(swap_args(&a, &b, 5, "Private/abc", "", 4).unwrap_err().contains("public"));
        assert!(swap_args(&a, &b, 5, &input, "", 0).is_err());
        let from_ata = swap_args(&a, &b, 5, "", &output, 4).unwrap();
        assert!(from_ata.iter().all(|arg| !arg.starts_with("--input-account=")), "the receive address: no input account");
    }

    #[test]
    fn a_pool_send_carries_the_checked_plan_and_never_recomputes_it() {
        let (a, b) = (token("TKNA", 1, 0), token("TKNB", 2, 0));
        let (sa, sb) = (SwapToken::from_known(&a), SwapToken::from_known(&b));
        let (acct_a, acct_b, agreed) = pool_options(",,max_a=100,max_b=400,min_lp=190").unwrap();
        assert_eq!((acct_a.as_str(), acct_b.as_str()), ("", ""));
        assert_eq!(agreed, PoolAgreed { max_a: Some(100), max_b: Some(400), min_lp: Some(190), ..PoolAgreed::default() });
        // A send of an add uses the plan's maxima and minimum, not the typed amount.
        let args = pool_args("add", &sa, &sb, 100, 0, "", "", agreed, false).unwrap();
        for want in ["--amount-a=100", "--amount-b=400", "--min-lp=190"] {
            assert!(args.contains(&want.to_owned()), "{want} in {args:?}");
        }
        // Without a checked plan the send is refused; a dry run needs none.
        assert_eq!(pool_args("add", &sa, &sb, 100, 0, "", "", PoolAgreed::default(), false).unwrap_err(), "check it first");
        assert!(pool_args("add", &sa, &sb, 100, 0, "", "", PoolAgreed::default(), true).unwrap().contains(&"--dry-run".to_owned()));
        let (_, _, removal) = pool_options(",,lp=50,min_a=9,min_b=30").unwrap();
        let args = pool_args("remove", &sa, &sb, 50, 0, "", "", removal, false).unwrap();
        for want in ["--lp-amount=50", "--min-a=9", "--min-b=30"] {
            assert!(args.contains(&want.to_owned()), "{want} in {args:?}");
        }
        assert!(pool_args("remove", &sa, &sb, 50, 0, "", "", PoolAgreed { lp: Some(50), ..PoolAgreed::default() }, false).is_err());
        // Hostile plan values are refused.
        for bad in [",,max_a=-1", ",,max_a=1e9", ",,evil=1", ",,max_a", ",,max_a=999999999999999999999999999999999999999999"] {
            assert!(pool_options(bad).is_err(), "{bad}");
        }
        let id = registry::account_text(&[7; 32]);
        assert_eq!(pool_options(&format!("Public/{id},")).unwrap().0, format!("Public/{id}"));
        assert_eq!(pool_options(&format!("{id},")).unwrap().0, format!("Public/{id}"), "a bare id gets its Public/ prefix");
        let args = pool_args("create", &sa, &sb, 5, 5, &format!("Public/{id}"), "", PoolAgreed::default(), true).unwrap();
        assert!(args.contains(&format!("--account-a=Public/{id}")), "{args:?}");
    }

    #[test]
    fn a_quote_is_shown_in_whole_tokens_or_base_units_and_missing_pool_is_plain() {
        let (a, b) = (token("TKNA", 1, 18), token("TKNB", 2, 18));
        let (sa, sb) = (SwapToken::from_known(&a), SwapToken::from_known(&b));
        let answer = json!({ "amount_out": "2000000000000000000", "fee": "3000000000000000", "price_impact_bps": 12 });
        let view = quote_view(&answer, &sa, &sb, 1_000_000_000_000_000_000).unwrap();
        assert_eq!(view["pay_shown"], "1 TKNA");
        assert_eq!(view["get_shown"], "2 TKNB");
        assert_eq!(view["min_shown"], "1.98 TKNB");
        assert_eq!(view["min_out"], "1980000000000000000");
        assert_eq!(view["fee_shown"], "0.003 TKNA");
        assert_eq!(view["impact_shown"], "0.12%");
        assert_eq!(view["from_decimals"], 18);
        assert_eq!(view["to_decimals"], 18);
        assert!(quote_view(&json!({ "amount_out": "0" }), &sa, &sb, 1).is_err());
        assert!(known(&[a.clone()], &b.definition).is_err());
        assert_eq!(known(&[a.clone()], &a.definition).unwrap().symbol, "TKNA");

        // Added tokens with unknown decimals show base units explicitly.
        let (c, d) = (swap_tok("Acorn", 9, None), swap_tok("Mint", 10, None));
        let added_answer = json!({ "amount_out": "2000", "fee": "3", "price_impact_bps": 25 });
        let added_view = quote_view(&added_answer, &c, &d, 1_000).unwrap();
        assert_eq!(added_view["pay_shown"], "1,000 base units of Acorn");
        assert_eq!(added_view["get_shown"], "2,000 base units of Mint");
        assert_eq!(added_view["min_shown"], "1,980 base units of Mint");
        assert_eq!(added_view["fee_shown"], "3 base units of Acorn");
        assert!(added_view["from_decimals"].is_null() && added_view["to_decimals"].is_null());

        // Missing pool translates cleanly to the plain message, and raw too-small CLI errors show
        // whole tokens instead of base units.
        assert_eq!(
            quote_error("no AMM pool exists for X / Y under config Z (pool P)".into(), &c, &sa, 1),
            "There's no pool for Acorn and TKNA yet."
        );
        assert_eq!(
            quote_error("The names CLI failed: Error: pool 9xQ has zero liquidity".into(), &c, &sa, 1),
            "pool 9xQ has zero liquidity"
        );
        let names = swap_tok("NAMES", 3, Some(6));
        let wlez = swap_tok("wLEZ", 4, Some(0));
        assert_eq!(
            quote_error(
                "The names CLI failed: Error: input amount 10000000 is too small to produce any output".into(),
                &names,
                &wlez,
                10_000_000,
            ),
            "10 NAMES is too small for this pool: it would get less than 1 wLEZ."
        );
        let fee_answer = json!({
            "amount_out": "2000000000000000000",
            "fee": "3000000000000000",
            "price_impact_bps": 12,
            "network_fee_about": "4810000",
            "network_fee_at_most": "16210000",
        });
        let fee_view = quote_view(&fee_answer, &sa, &sb, 1_000_000_000_000_000_000).unwrap();
        assert_eq!(fee_view["network_fee_about"], "4810000");
        assert_eq!(fee_view["network_fee_at_most"], "16210000");
    }

    #[test]
    fn wlez_pdas_and_instructions_match_reference_vectors() {
        let program = [0x11; 32];
        let alice = [0x44; 32];
        let bob = [0x55; 32];
        let pdas = wlez_pdas(&program);
        assert_eq!(registry::hex(&pdas.settings), "b7627f2e0b5a09eb2274c7754dfe55c76d6949f8373cb348adb1fbaeb41a9f4f");
        assert_eq!(registry::hex(&pdas.vault), "b128c05337c79f3f08c22a95767c5df84ac113711fa5c08bfd5545e10435f49b");
        assert_eq!(registry::hex(&pdas.definition), "e817fa671800265c4f16143012ac1d4acd4a6be0ca68b00d1897cf2a5a6bc906");
        assert_eq!(registry::hex(&pdas.burn_holding), "8ab5178f34ddfd75473eb6d70ea9feca42f4012c76b6e682ca87680bc1d7fed0");

        let wrap = wlez_wrap_message(&alice, &bob, 5);
        assert_eq!(wrap.len(), 81);
        assert_eq!(
            registry::hex(&wrap),
            "014444444444444444444444444444444444444444444444444444444444444444555555555555555555555555555555555555555555555555555555555555555505000000000000000000000000000000"
        );
        let unwrap = wlez_unwrap_message(&alice, &bob, 5);
        assert_eq!(unwrap.len(), 81);
        assert_eq!(
            registry::hex(&unwrap),
            "024444444444444444444444444444444444444444444444444444444444444444555555555555555555555555555555555555555555555555555555555555555505000000000000000000000000000000"
        );
    }

    #[test]
    fn wrap_mode_and_1_to_1_quote_only_use_profile_wrapped_native() {
        let program = registry::account_text(&[0x11; 32]);
        let def = registry::account_text(&wlez_pdas(&[0x11; 32]).definition);
        let fake_def = registry::account_text(&[0x99; 32]);
        let wrapped = WrappedNative { program, definition: def.clone(), symbol: "wLEZ".into() };

        assert_eq!(detect_wrap_mode("LEZ", &def, None), None);
        assert_eq!(detect_wrap_mode("LEZ", &def, Some(&wrapped)), Some(WrapMode::Wrap));
        assert_eq!(detect_wrap_mode(&def, "LEZ", Some(&wrapped)), Some(WrapMode::Unwrap));
        // Look-alike definition never matches Wrap or Unwrap.
        assert_eq!(detect_wrap_mode("LEZ", &fake_def, Some(&wrapped)), None);
        assert_eq!(detect_wrap_mode(&fake_def, "LEZ", Some(&wrapped)), None);

        let wq = wrap_quote_view(WrapMode::Wrap, &wrapped, 5);
        assert_eq!(wq["headline"], "Wrap 5 LEZ into 5 wLEZ");
        assert_eq!(wq["pay_shown"], "5 LEZ");
        assert_eq!(wq["get_shown"], "5 wLEZ");
        assert_eq!(wq["amount"], "5");
        assert_eq!(wq["amount_out"], "5");
        assert_eq!(wq["mode"], "wrap");

        let uq = wrap_quote_view(WrapMode::Unwrap, &wrapped, 5);
        assert_eq!(uq["headline"], "Unwrap 5 wLEZ into 5 LEZ");
        assert_eq!(uq["pay_shown"], "5 wLEZ");
        assert_eq!(uq["get_shown"], "5 LEZ");
        assert_eq!(uq["mode"], "unwrap");
    }

    #[test]
    fn lookalike_warning_flags_name_collisions_with_different_definitions() {
        let tkna = KnownToken {
            symbol: "TKNA".into(),
            name: "Token A".into(),
            definition: registry::account_text(&[1; 32]),
            decimals: 18,
        };
        let w_def = registry::account_text(&[2; 32]);
        let wrapped = WrappedNative {
            program: registry::account_text(&[0x11; 32]),
            definition: w_def.clone(),
            symbol: "wLEZ".into(),
        };
        let fake = registry::account_text(&[9; 32]);

        // Real profile / wrapped_native definitions are never flagged.
        assert_eq!(lookalike_warning(&tkna.definition, Some("TKNA"), &[tkna.clone()], Some(&wrapped)), None);
        assert_eq!(lookalike_warning(&w_def, Some("wLEZ"), &[tkna.clone()], Some(&wrapped)), None);

        // Case-insensitive collisions with different definitions are flagged.
        assert_eq!(
            lookalike_warning(&fake, Some("wlez"), &[tkna.clone()], Some(&wrapped)).as_deref(),
            Some("Not the wLEZ in this network's list. Check its address.")
        );
        assert_eq!(
            lookalike_warning(&fake, Some("WLEZ"), &[tkna.clone()], Some(&wrapped)).as_deref(),
            Some("Not the wLEZ in this network's list. Check its address.")
        );
        assert_eq!(
            lookalike_warning(&fake, Some("tkna"), &[tkna.clone()], Some(&wrapped)).as_deref(),
            Some("Not the TKNA in this network's list. Check its address.")
        );
        assert_eq!(
            lookalike_warning(&fake, Some("token a"), &[tkna.clone()], Some(&wrapped)).as_deref(),
            Some("Not the TKNA in this network's list. Check its address.")
        );

        // Unrelated name is clean.
        assert_eq!(lookalike_warning(&fake, Some("Acorn"), &[tkna], Some(&wrapped)), None);
    }
}
