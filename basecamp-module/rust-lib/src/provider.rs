//! The Wallet Provider SDK's request queue (LP-0021): what other apps ask the
//! person's wallet to do, kept until the person decides in the Names app.
//!
//! Any app may ask; only the Names app (and the host) may decide. An app is
//! identified by the name Basecamp gives its credential (`current_caller()`),
//! never by anything the app passes. A request is checked when it is made, so
//! an app learns at once that it asked for something impossible, and again
//! when it is approved.
//!
//! Requests and grants are kept in one JSON file, 0600 and written atomically
//! (`cli::write_private`), so a grant survives a restart and a half-written
//! file is never read. Everything is bounded: requests per app and in all,
//! requests per app per hour, text lengths, instruction size, accounts per
//! call, apps with access and accounts per app.
//!
//! Accounts are written as the LEZ wallet writes them: `Public/<base58>` or
//! `Private/<base58>`.

use crate::registry::{self, AccountId};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

/// The native asset a transfer moves: LEZ. A transfer can also move a token
/// of the wallet's token program, named by its definition's account ID
/// (`asset_kind` `token`).
pub const ASSET: &str = "LEZ";
/// What a transfer's asset is.
pub const NATIVE: &str = "native";
pub const TOKEN: &str = "token";
/// Requests one app may have waiting at once, and all apps together.
pub const MAX_PENDING_PER_APP: usize = 4;
pub const MAX_PENDING: usize = 32;
/// Requests one app may make in an hour, decided or not, so an app can't
/// bury the person in prompts by asking again after each refusal.
pub const MAX_PER_HOUR: usize = 30;
/// Requests remembered in all; the oldest decided ones go first.
pub const MAX_KEPT: usize = 64;
/// How long a request waits for the person before it expires.
pub const PENDING_FOR_MS: u64 = 10 * 60 * 1000;
/// How long a request stays readable by the app that made it once it has ended.
pub const KEEP_DECIDED_MS: u64 = 24 * 60 * 60 * 1000;
/// Apps with access, and accounts one app may be given.
pub const MAX_APPS: usize = 64;
pub const MAX_GRANTED: usize = 8;
/// Why a request still waiting when its app's access was taken back ended (`Store::revoke`).
pub const ACCESS_TAKEN_BACK: &str = "this app's access was taken back before it was approved; it can ask again";
/// A program call's accounts and instruction.
pub const MAX_CALL_ACCOUNTS: usize = 16;
pub const MAX_INSTRUCTION: usize = 2048;
/// A reason or summary an app writes, in characters.
pub const MAX_TEXT: usize = 280;
/// An app's name as Basecamp gives it.
pub const MAX_APP_NAME: usize = 64;
/// The placeholder for the account the person chooses, in a call's accounts.
pub const SIGNER: &str = "signer";

/// What a request can be.
pub const CONNECT: &str = "connect";
pub const TRANSFER: &str = "transfer";
pub const CALL: &str = "call";
/// Ordered batch of public program calls, approved in one sheet (provider_batch.rs).
pub use crate::provider_batch::CALLS;
/// Generic LNS text record update (optionally registering a free name first).
pub const SET_TEXT: &str = "set_text";
/// Plain answer returned when an older ChunkTech app invokes the removed `store_file`,
/// `store_folder`, or `point_name` methods on Names 0.23+.
pub const REMOVED_CHUNK_KIND_MSG: &str =
    "ChunkTech needs updating: this Names version signs ChunkTech uploads through the ChunkTech app.";
/// A testimonial inscribed on the Logos Blockchain (LP-0022, provider_inscribe.rs).
pub const INSCRIBE: &str = "inscribe";
/// A private call, a secret grant and a token source (provider_private.rs).
pub use crate::provider_private::{PRIVATE_CALL, SECRET, TOKEN_SOURCE};
use crate::provider_private::grouped;

/// Limits for generic `set_text` requests.
pub const MAX_TEXT_KEY: usize = 64;
pub const MAX_TEXT_VALUE: usize = 512;
pub const MAX_CLEAR_KEYS: usize = 4;
pub const SET_TEXT_FEE_ESTIMATE: u128 = 600_000;
pub const REGISTER_FEE_ESTIMATE: u128 = 1_500_000;

/// How long after a registration commitment its reveal is due if the CLI log didn't say.
#[cfg(not(test))]
pub const REVEAL_DUE_FALLBACK_MS: u64 = 6 * 60 * 1000;
#[cfg(test)]
pub const REVEAL_DUE_FALLBACK_MS: u64 = 0;

/// Parsed options for `propose_set_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTextOptions {
    pub clear_keys: Vec<String>,
    pub register_if_free: bool,
    pub term: String,
}

/// Validates an LNS text record key (1..=64 printable ASCII, no whitespace or `=`).
pub fn validate_text_key(raw: &str) -> Result<String, String> {
    let key = raw.trim();
    if key.is_empty() || key.len() > MAX_TEXT_KEY {
        return Err(format!("text record key must be 1 to {MAX_TEXT_KEY} characters"));
    }
    if !key.bytes().all(|b| b.is_ascii_graphic() && b != b'=') {
        return Err("text record key must be printable ASCII without spaces or '='".to_owned());
    }
    Ok(key.to_owned())
}

/// Validates an LNS text record value (up to 512 bytes, no control chars; empty clears the key).
pub fn validate_text_value(raw: &str) -> Result<String, String> {
    let val = raw.trim();
    if val.len() > MAX_TEXT_VALUE {
        return Err(format!("text record value is at most {MAX_TEXT_VALUE} bytes"));
    }
    if val.chars().any(char::is_control) {
        return Err("text record value must not contain control characters".to_owned());
    }
    Ok(val.to_owned())
}

/// Parses `propose_set_text`'s `options_json`: `{}` or
/// `{"clear_keys": [...], "register_if_free": bool, "term": "30d"|"1y"|"5y"|"permanent"}`.
pub fn parse_set_text_options(options_json: &str) -> Result<SetTextOptions, String> {
    let text = if options_json.trim().is_empty() { "{}" } else { options_json.trim() };
    let val: Value = serde_json::from_str(text).map_err(|_| "options_json must be a JSON object".to_owned())?;
    let fields = val.as_object().ok_or("options_json must be a JSON object")?;
    for key in fields.keys() {
        if !matches!(key.as_str(), "clear_keys" | "register_if_free" | "term") {
            return Err(format!("unknown option {key}: propose_set_text accepts clear_keys, register_if_free, term"));
        }
    }
    let mut clear_keys = Vec::new();
    if let Some(raw) = fields.get("clear_keys").filter(|v| !v.is_null()) {
        let arr = raw.as_array().ok_or("clear_keys must be a JSON array of strings")?;
        if arr.len() > MAX_CLEAR_KEYS {
            return Err(format!("clear_keys has at most {MAX_CLEAR_KEYS} entries"));
        }
        for entry in arr {
            let s = entry.as_str().ok_or("each clear_keys entry must be a string")?;
            let k = validate_text_key(s)?;
            if !clear_keys.contains(&k) {
                clear_keys.push(k);
            }
        }
    }
    let register_if_free = match fields.get("register_if_free") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("register_if_free must be a boolean".to_owned()),
    };
    let term = match fields.get("term") {
        None | Some(Value::Null) => "1y".to_owned(),
        Some(Value::String(t)) if matches!(t.trim(), "30d" | "1y" | "5y" | "permanent") => t.trim().to_owned(),
        Some(_) => return Err("term must be \"30d\", \"1y\", \"5y\", or \"permanent\"".to_owned()),
    };
    Ok(SetTextOptions { clear_keys, register_if_free, term })
}

/// Builds a pending generic `set_text` request for `name`.
#[allow(clippy::too_many_arguments)]
pub fn set_text_request(
    app: &str,
    name: &str,
    key: &str,
    value: &str,
    summary: &str,
    clear_keys: &[String],
    paying: &str,
    register_first: bool,
    term: &str,
    reg_price: u128,
    reg_mode: &str,
    now: u64,
) -> Result<Value, String> {
    let key = validate_text_key(key)?;
    let value = validate_text_value(value)?;
    let display = format!("{name}{}", registry::NAME_SUFFIX);
    let action = if register_first { "register_and_set" } else { "set_text" };
    let fee_est = if register_first {
        reg_price.saturating_add(REGISTER_FEE_ESTIMATE).saturating_add(SET_TEXT_FEE_ESTIMATE)
    } else {
        SET_TEXT_FEE_ESTIMATE
    };
    let fee_note = if register_first && reg_price > 0 {
        format!("about {} LEZ ({} LEZ {} + network fees)", grouped(fee_est), grouped(reg_price), reg_mode)
    } else {
        format!("about {} LEZ (network fee)", grouped(fee_est))
    };
    let mut request = base(app, SET_TEXT, now)?;
    request.insert("name".into(), json!(name));
    request.insert("display".into(), json!(display));
    request.insert("key".into(), json!(key));
    request.insert("value".into(), json!(value));
    request.insert("clear_keys".into(), json!(clear_keys));
    request.insert("action".into(), json!(action));
    request.insert("term".into(), json!(term));
    request.insert("registry_price".into(), json!(reg_price.to_string()));
    request.insert("registry_mode".into(), json!(reg_mode));
    request.insert("account".into(), json!(paying));
    request.insert("fee_estimate".into(), json!(fee_est.to_string()));
    request.insert("fee_note".into(), json!(fee_note));
    request.insert("steps_total".into(), json!(if register_first { 2 } else { 1 }));
    request.insert("step".into(), json!(1));
    request.insert("app_summary".into(), json!(clean_text(summary, MAX_TEXT)));
    Ok(Value::Object(request))
}

/// Approximate network fee reserved in the proof for setting a text record on a name a private
/// account holds (independent review, 0.21.21).
pub const PRIVATE_SET_TEXT_FEE_ESTIMATE: u128 = 5_400_000;

/// A `set_text` sheet whose name a private account of the wallet holds: the fee shown is the
/// private transaction's (independent review, 0.21.21; was `point_name`'s).
pub fn apply_private_set_text_fee(request: &mut Value) {
    let fee = PRIVATE_SET_TEXT_FEE_ESTIMATE;
    request["fee_estimate"] = json!(fee.to_string());
    request["fee_note"] = json!(format!("about {} LEZ (network fee, private transaction)", grouped(fee)));
}

/// CLI arguments for setting `key` = `value` on `name` (and clearing `clear_keys`, or clearing
/// `key` itself when `value` is empty).
pub fn set_text_cli_args(name: &str, key: &str, value: &str, clear_keys: &[String]) -> Vec<String> {
    if value.is_empty() || !clear_keys.is_empty() {
        let mut args = vec!["profile".to_owned()];
        if value.is_empty() {
            args.push(format!("--clear={key}"));
        } else {
            args.push(format!("--set={key}={value}"));
        }
        for k in clear_keys {
            if k != key {
                args.push(format!("--clear={k}"));
            }
        }
        args.push("--".to_owned());
        args.push(name.to_owned());
        args
    } else {
        vec![
            "set-text".to_owned(),
            "--".to_owned(),
            name.to_owned(),
            key.to_owned(),
            value.to_owned(),
        ]
    }
}

/// CLI arguments for committing to a public registration (`register --owner <id> --term=<term> --commit-only`).
pub fn register_commit_cli_args(owner_bare: &str, name: &str, term: &str) -> Vec<String> {
    vec![
        "register".to_owned(),
        format!("--owner={owner_bare}"),
        format!("--term={term}"),
        "--commit-only".to_owned(),
        "--".to_owned(),
        name.to_owned(),
    ]
}

/// CLI arguments for revealing/completing a public registration (`register --owner <id> --term=<term> --wait`).
pub fn register_reveal_cli_args(owner_bare: &str, name: &str, term: &str) -> Vec<String> {
    vec![
        "register".to_owned(),
        format!("--owner={owner_bare}"),
        format!("--term={term}"),
        "--wait".to_owned(),
        "--".to_owned(),
        name.to_owned(),
    ]
}

/// Parses `reveal-ready-at <ms>` from a `register --commit-only` log.
pub fn parse_reveal_ready_at(log: &str) -> Option<u64> {
    log.lines().rev().find_map(|line| line.trim().strip_prefix("reveal-ready-at ")?.trim().parse().ok())
}

/// Version of the frozen Wallet Provider interface (`WALLET-API.md`).
/// From v1 on, only optional fields and new request kinds are added.
pub const API_VERSION: u64 = 1;

/// What request kinds and optional fields this wallet build implements (`NamesModule::capabilities`).
/// Apps check this at runtime instead of requiring a matching Names Wallet release.
pub fn capabilities() -> Value {
    json!({
        "api": API_VERSION,
        // A batch of calls may name the one set_text it leads to (`then`): approved with the calls,
        // no second sheet; `intent_status` reads an intent's request (Names 0.24.1).
        "follow_ups": [SET_TEXT],
        "intent_status": true,
        "tx_landed": true,
        // `propose_set_text` of a plain entry needs no access first, and an empty name means the
        // person's main name, told to the app only once approved (Names 0.26.2).
        "set_text_without_access": true,
        "set_text_main_name": true,
        "kinds": [
            CONNECT,
            TRANSFER,
            CALL,
            CALLS,
            SET_TEXT,
            PRIVATE_CALL,
            crate::provider_public::RELAYED_CALL,
            crate::provider_public::PROGRAMS,
            SECRET,
            TOKEN_SOURCE,
            INSCRIBE,
            "nft_list",
            "nft_transfers",
            "nft_transfer",
            "membership_proof",
        ],
        "fields": {
            CONNECT: ["reason", "account_hint"],
            TRANSFER: ["asset", "amount", "destination", "token_program_prefix"],
            CALL: ["program_id", "accounts", "instruction_hex", "summary", "prefer", "reads_clock", "reaches_tokens", "holding_setup"],
            CALLS: ["calls", "summary", "prefer", "label", "tx_refs", "then"],
            SET_TEXT: ["name", "key", "value", "summary", "clear_keys", "register_if_free", "term"],
            PRIVATE_CALL: ["account", "programs", "accounts", "message", "openings", "fee_payer", "declared", "reveal_account", "signer", "authorizes", "summary"],
            crate::provider_public::RELAYED_CALL: ["account", "program", "message", "accounts", "fee", "privacy", "summary", "resign"],
            crate::provider_public::PROGRAMS: ["programs", "reason"],
            SECRET: ["account", "scope", "context_hex", "tag", "first", "count"],
            TOKEN_SOURCE: ["token_program", "definitions"],
            INSCRIBE: ["text"],
            "nft_list": ["reason"],
            "nft_transfers": ["reason"],
            "nft_transfer": ["program_id", "from", "destination", "summary"],
            "membership_proof": ["program", "collection", "purpose", "nonce", "ttl"],
        },
    })
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// An app name fit to show and to key a grant by: what Basecamp names a
/// module, letters, digits, `_`, `-` and `.`.
pub fn app_name(name: &str) -> Result<String, String> {
    if name.is_empty()
        || name.len() > MAX_APP_NAME
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err("this app's name can't be shown safely, so it can't ask the wallet for anything".to_owned());
    }
    Ok(name.to_owned())
}

pub use crate::text::clean_text;

/// An account written `Public/<id>` or `Private/<id>`: whether it is private,
/// and its ID. A bare ID is refused, so public and private are never confused.
pub fn account_ref(text: &str) -> Result<(bool, AccountId), String> {
    let text = text.trim();
    let (private, id) = if let Some(id) = text.strip_prefix("Public/") {
        (false, id)
    } else if let Some(id) = text.strip_prefix("Private/") {
        (true, id)
    } else {
        return Err(format!("an account is written Public/<id> or Private/<id>, not {}", clean_text(text, 60)));
    };
    if id.contains('/') {
        return Err("not an account ID".to_owned());
    }
    Ok((private, registry::parse_account(id)?))
}

/// The canonical spelling of an account reference.
pub fn account_written(private: bool, id: &AccountId) -> String {
    format!("{}/{}", if private { "Private" } else { "Public" }, registry::account_text(id))
}

/// The asset a transfer names: LEZ, however the app wrote it, or a token of
/// the wallet's token program, by its definition's account ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asset {
    Native,
    Token(AccountId),
}

pub fn asset(text: &str) -> Result<Asset, String> {
    let trimmed = text.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "" | "lez" | "native" => return Ok(Asset::Native),
        _ => {}
    }
    match registry::parse_account(trimmed) {
        Ok(id) if id == registry::NATIVE_TOKEN => Ok(Asset::Native),
        Ok(id) => Ok(Asset::Token(id)),
        Err(_) => Err(format!(
            "the asset is LEZ (the native token) or a token's definition ID (base58); {} is neither",
            clean_text(text, 40)
        )),
    }
}

/// Splits an optional `<token_program>/<definition>` asset spelling (Names 0.22: lets a transfer
/// name which token program holds the balance, such as one of the profile's older token programs).
/// Plain assets without `/` return `(None, text)` unchanged.
pub fn transfer_asset_program(text: &str) -> Result<(Option<AccountId>, &str), String> {
    let trimmed = text.trim();
    let Some((program, rest)) = trimmed.split_once('/') else {
        return Ok((None, text));
    };
    // `Public/<definition>` and `Private/<definition>` are a definition written with its
    // privacy prefix, as before (Names 0.22 review): not a token program.
    if program.trim().eq_ignore_ascii_case("public") || program.trim().eq_ignore_ascii_case("private") {
        return Ok((None, text));
    }
    let program = registry::parse_account(program.trim())
        .map_err(|_| format!("the token program is a program ID (base58); {} is not", clean_text(program, 40)))?;
    Ok((Some(program), rest.trim()))
}

/// A new request's common fields.
pub fn base(app: &str, kind: &str, now: u64) -> Result<Map<String, Value>, String> {
    let id = registry::hex(&registry::fresh_bytes::<16>()?);
    let mut request = Map::new();
    request.insert("id".into(), json!(id));
    request.insert("app".into(), json!(app));
    request.insert("kind".into(), json!(kind));
    request.insert("state".into(), json!("pending"));
    request.insert("created".into(), json!(now));
    request.insert("expires".into(), json!(now + PENDING_FOR_MS));
    Ok(request)
}

/// A request to see some of the person's accounts.
pub fn connect_request(app: &str, reason: &str, now: u64) -> Result<Value, String> {
    let mut request = base(app, CONNECT, now)?;
    request.insert("reason".into(), json!(clean_text(reason, MAX_TEXT)));
    Ok(Value::Object(request))
}

/// A request to send `amount` of an asset (LEZ, or a token by its
/// definition's ID) to `destination`, a name or `Public/<id>`. Checked the
/// way the payment itself will check it. A token's name and program are
/// added by [`add_token`] once the wallet has read them.
pub fn transfer_request(app: &str, asset_text: &str, amount: &str, destination: &str, now: u64) -> Result<Value, String> {
    let asset = asset(asset_text)?;
    // The one way every amount is read (cli::amount), for LEZ and tokens alike.
    let amount = crate::cli::amount_text(amount)?;
    let (to, to_kind) = match crate::cli::pay_to(destination)? {
        crate::cli::PayTo::Name(name) => (name, "name"),
        crate::cli::PayTo::Account(id) => (format!("Public/{id}"), "account"),
        crate::cli::PayTo::InitialKey { account, key } => {
            let dest = match asset {
                Asset::Native => key,
                Asset::Token(_) => format!("Public/{account}"),
            };
            (dest, "account")
        }
        crate::cli::PayTo::PayAddress { account, key } => {
            let dest = match asset {
                Asset::Native => format!("{}{account}+{key}", crate::pay_address::PREFIX),
                Asset::Token(_) => format!("Public/{account}"),
            };
            (dest, "account")
        }
    };
    let mut request = base(app, TRANSFER, now)?;
    match asset {
        Asset::Native => {
            request.insert("asset".into(), json!(ASSET));
            request.insert("asset_kind".into(), json!(NATIVE));
        }
        Asset::Token(id) => {
            request.insert("asset".into(), json!(registry::account_text(&id)));
            request.insert("asset_kind".into(), json!(TOKEN));
        }
    }
    request.insert("amount".into(), json!(amount));
    request.insert("destination".into(), json!(to));
    request.insert("destination_kind".into(), json!(to_kind));
    Ok(Value::Object(request))
}

/// The token a transfer request moves, if it moves one.
pub fn token_of(request: &Value) -> Option<AccountId> {
    if request["asset_kind"] != TOKEN {
        return None;
    }
    registry::parse_account(request["asset"].as_str()?).ok()
}

/// Adds to a token transfer what its prompt shows besides the amount and
/// destination: the token's name as its definition gives it (`token_name`),
/// the token program that moves it and what the Program Registry says about
/// that program (`token_program`, `program_label`), and the warnings that
/// follow. The name is the token maker's own text, so it is cleaned, and the
/// definition's ID is always shown with it.
pub fn add_token(request: &mut Value, name: Option<&str>, program: &AccountId, label: Option<&Value>) {
    add_token_with_profile(request, name, program, label, crate::profile::tokens(), crate::profile::wrapped_native());
}

/// Like [`add_token`], checking look-alike names against `profile_tokens` and `wrapped_native`.
pub fn add_token_with_profile(
    request: &mut Value,
    name: Option<&str>,
    program: &AccountId,
    label: Option<&Value>,
    profile_tokens: &[crate::profile::KnownToken],
    wrapped: Option<&crate::profile::WrappedNative>,
) {
    // The network's own token program, named by its profile (`profile_token_label`), is kept as is.
    let label = match label {
        Some(label) if label["profile"] == true => label.clone(),
        other => label_fields(other),
    };
    let mut warnings = label_warnings(&label, "token program");
    if name.is_none_or(|name| name.trim().is_empty()) {
        warnings.push("The token's definition gives it no name; check its ID.".to_owned());
    }
    if let Some(def) = request["asset"].as_str() {
        if let Some(warn) = crate::swap::lookalike_warning(def, name, profile_tokens, wrapped) {
            warnings.push(warn);
        }
    }
    request["token_name"] = name.map_or(Value::Null, |name| json!(clean_text(name, 64)));
    request["token_program"] = json!(registry::account_text(program));
    request["program_label"] = label;
    request["warnings"] = json!(warnings);
}

/// The label of the network's wrapped native token program (e.g. wLEZ), named by its network
/// profile when the Program Registry has nothing to say (Names 0.23 Step 9).
pub fn profile_wrapped_native_label(program: &AccountId, wrapped: Option<&crate::profile::WrappedNative>) -> Option<Value> {
    let w = wrapped?;
    let expected = registry::parse_account(w.program.trim()).ok()?;
    if expected != *program {
        return None;
    }
    let sym = clean_text(w.symbol.trim(), 24);
    let sym = if sym.is_empty() { "wLEZ".to_owned() } else { sym };
    Some(json!({
        "registry": false,
        "profile": true,
        "text": format!("{sym} wrapper"),
        "kind": "wrapped_native",
        "verified": null,
        "stale": null,
        "upgradeable": null,
    }))
}

/// The label of the network's own token program, named by its network profile when the Program
/// Registry has nothing to say (Names 0.22: a token sheet said "Unknown: the Program Registry
/// isn't installed" for Logos's FWX7CE). `current` is the profile's token program on the chain
/// in use; an older one of the profile (`legacy_tokens`) is named as such. None for any other.
pub fn profile_token_label(program: &AccountId, current: Option<&AccountId>) -> Option<Value> {
    let reachable = reachable_token_programs(current);
    let text = match reachable.iter().position(|id| id == program)? {
        0 => "the network's token program",
        _ => "an older token program of the network",
    };
    Some(json!({ "registry": false, "profile": true, "text": text, "kind": null, "verified": null, "stale": null, "upgradeable": null }))
}

/// What a prompt warns about a program, from what the Program Registry said
/// (`label_fields`). `what` is how the prompt names the program. The network's own token program,
/// named by its profile (`profile_token_label`), has no Program Registry warning.
pub fn label_warnings(label: &Value, what: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    if label["profile"] == true {
        return warnings;
    }
    if label["registry"] != true {
        warnings.push(format!("The Program Registry isn't installed, so who wrote this {what} and whether its source is verified is unknown."));
    } else if label["stale"] == true {
        warnings.push(format!("The {what} now runs different code than its registered source."));
    } else if label["verified"] != true {
        warnings.push(if label["kind"] == "unregistered" {
            format!("This {what} isn't in the Program Registry: its source is unknown.")
        } else {
            format!("This {what}'s source hasn't been verified on this computer.")
        });
    }
    if label["upgradeable"] == true {
        warnings.push(format!("This {what} can be upgraded, so its code may change later."));
    }
    warnings
}

/// What the `program_registry` module said about a program, kept to the
/// fields a prompt shows. None when the module isn't installed or failed.
pub fn label_fields(label: Option<&Value>) -> Value {
    let Some(label) = label.filter(|label| label.is_object()) else {
        return json!({ "registry": false, "text": null, "kind": null, "verified": null, "stale": null, "upgradeable": null });
    };
    let flag = |key: &str| label[key].as_bool();
    json!({
        "registry": true,
        "text": label["text"].as_str().map(|text| clean_text(text, 120)),
        "kind": label["kind"].as_str().map(|kind| clean_text(kind, 20)),
        "verified": flag("verified").unwrap_or(false),
        "stale": flag("stale").unwrap_or(false),
        "upgradeable": flag("upgradeable"),
    })
}

/// The network clock's account (LEZ 0.4 `clock_core::CLOCK_PROGRAM_ACCOUNT_ID`): the one
/// account of another program a call may read (Names 0.18). The chain refuses every user
/// transaction that writes it, so a call can only read it.
pub const CLOCK_ACCOUNT: AccountId = *b"/LEZ/ClockProgramAccount/0000000";
/// The clock program on LEZ v0.4.1: the system program named `clock`
/// (`AccountId::from_system_program_name("clock")`, 7timEoFD…oki2). 0.19.5: this was rc3's
/// builtin clock (2hwaRW8s…), so every mini-app call reading the clock was refused.
pub fn clock_program() -> AccountId {
    crate::deposit::system_program(b"clock")
}

/// The network's canonical token program, as Names' network profile names it (`programs.token`):
/// the one program besides the clock whose accounts a program call may reach (Names 0.21,
/// `call_reaches_tokens`). None when the profile names none. The module offers it only on the
/// profile's own chain, in its home zone (`call_token_program` in `lib.rs`).
pub fn profile_token_program() -> Option<AccountId> {
    let text = crate::profile::token().trim();
    if text.is_empty() {
        return None;
    }
    registry::parse_account(text).ok().filter(|id| *id != registry::NATIVE_TOKEN && *id != clock_program())
}

/// The network's older token programs (`programs.legacy_tokens`, Names 0.22), never the current
/// one, the native token or the clock. A call may still reach their accounts (Vest's old
/// deployment claims and cancels in them), but nothing new is made in them and none is ever a
/// call's root.
pub fn profile_legacy_token_programs() -> Vec<AccountId> {
    let current = profile_token_program();
    let mut out: Vec<AccountId> = Vec::new();
    for id in crate::profile::legacy_tokens().iter().filter_map(|text| registry::parse_account(text.trim()).ok()) {
        if Some(id) != current && id != registry::NATIVE_TOKEN && id != clock_program() && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The token programs whose accounts a program call may reach (Names 0.22): `token_program`, the
/// network's current one where the wallet offers it (None off the profile's chain or home zone),
/// and then the profile's older ones. None at all where `token_program` is None.
pub fn reachable_token_programs(token_program: Option<&AccountId>) -> Vec<AccountId> {
    let Some(token) = token_program else { return Vec::new() };
    let mut out = vec![*token];
    out.extend(profile_legacy_token_programs().into_iter().filter(|id| id != token));
    out
}

/// `token_core::Message::InitializeHolding`'s Borsh tag in the canonical token program (variant 1
/// of its append-only `Message`).
pub const INITIALIZE_HOLDING: u8 = 1;

/// What the app is told when it sends the network's token program anything but a holding set-up.
pub const TOKEN_ROOT_REFUSED: &str = "a program call has the network's token program as its root only to set up the empty holding of a token on the account you choose (InitializeHolding); anything else sent to it could move the tokens that account holds. Send tokens with propose_transfer";

/// The definition a holding set-up names, when `instruction` is exactly
/// `borsh(Message::InitializeHolding { definition })`: the tag, then the 32-byte definition.
pub fn holding_setup_of(instruction: &[u8]) -> Option<AccountId> {
    if instruction.len() != 33 || instruction[0] != INITIALIZE_HOLDING {
        return None;
    }
    <[u8; 32]>::try_from(&instruction[1..]).ok()
}

/// One account a call reaches besides the signer's own actor: who it is (an
/// ID, or `signer` for the account the person chooses), the seed when it is
/// one of the program's own accounts, whether it is used for its LEZ
/// balance rather than for the program's data, whether it is another
/// program's account the call only reads (`reads`: the network clock, the
/// clock program's data on its account; never signed, never its LEZ), and
/// whether it is an account of the network's token program (`token`, Names 0.21: the signer's
/// own holding, the calling program's own holding from a seed, or any other public account's
/// holding or a token's definition).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub account: String,
    pub seed: Option<[u8; 32]>,
    pub balance: bool,
    pub reads: bool,
    pub token: Option<AccountId>,
}

impl Reached {
    /// The program whose state on `account` the call reaches: the native token's for a balance,
    /// the clock's for a read of the clock, the token program's for a token account, else the
    /// call's own program.
    pub fn program(&self, call_program: &AccountId) -> AccountId {
        if self.reads {
            clock_program()
        } else if let Some(token) = self.token {
            token
        } else if self.balance {
            registry::NATIVE_TOKEN
        } else {
            *call_program
        }
    }
}

/// An entry's `seed`: none, or 32 bytes of hex.
fn seed_of(fields: &Map<String, Value>) -> Result<Option<[u8; 32]>, String> {
    match fields.get("seed") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => registry::unhex(text)
            .ok()
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
            .map(Some)
            .ok_or_else(|| "a seed is 32 bytes of hex".to_owned()),
        Some(_) => Err("a seed is 32 bytes of hex".to_owned()),
    }
}

/// `{"account": "signer" | <id>, "program": <token program>, "seed"?}`: an account of the
/// network's token program (Names 0.21). `signer` is the chosen account's own holding: it signs, so
/// the call may move what it holds, which the trial run shows before approval. A seed names one
/// of the calling program's own accounts (its holding, made if new); a bare ID is any other
/// public account's state (a holding, or a token's definition), never signed.
fn token_account(fields: &Map<String, Value>, token: &AccountId, call_program: &AccountId) -> Result<Reached, String> {
    if fields.get("balance").and_then(Value::as_bool) == Some(true) {
        return Err("a token account is reached for its tokens: give it as {\"account\", \"program\"}, with no balance; for its LEZ, write {\"account\": <id>, \"balance\": true}".to_owned());
    }
    let seed = seed_of(fields)?;
    let account = fields.get("account").and_then(Value::as_str).map(str::trim);
    let entry = |account: String, seed: Option<[u8; 32]>| Reached { account, seed, balance: false, reads: false, token: Some(*token) };
    match (account, seed) {
        (Some(SIGNER), None) => Ok(entry(SIGNER.to_owned(), None)),
        (Some(SIGNER), Some(_)) => Err("\"signer\" is the account you choose; a seed names one of the calling program's own accounts".to_owned()),
        (Some(text), seed) => {
            let bare = text.strip_prefix("Public/").unwrap_or(text);
            if bare.starts_with("Private/") {
                return Err("a program call reaches public accounts only".to_owned());
            }
            let id = registry::parse_account(bare)?;
            if seed.is_some_and(|seed| registry::pda(call_program, &seed) != id) {
                return Err(format!("{bare} is not the calling program's account for that seed"));
            }
            Ok(entry(registry::account_text(&id), seed))
        }
        (None, Some(seed)) => Ok(entry(registry::account_text(&registry::pda(call_program, &seed)), Some(seed))),
        (None, None) => Err("a token account needs \"account\" or \"seed\"".to_owned()),
    }
}

/// `{"account": <id>, "program": <id>}`: another program's account. Taken are the network clock,
/// only read (no seed, no balance, not the signer), and, when `token_program` is given (the
/// network's canonical token program, Names 0.21), that program's accounts (`token_account`).
/// Every other program is refused.
fn foreign(fields: &Map<String, Value>, program: &AccountId, call_program: &AccountId, token_programs: &[AccountId]) -> Result<Reached, String> {
    if program == call_program {
        return Err("\"program\" names another program; for this program's data on an account, give the account's ID alone".to_owned());
    }
    if *program == registry::NATIVE_TOKEN {
        return Err("for an account's LEZ, write {\"account\": <id>, \"balance\": true}".to_owned());
    }
    if token_programs.contains(program) {
        return token_account(fields, program, call_program);
    }
    if fields.get("seed").is_some() || fields.get("balance").and_then(Value::as_bool) == Some(true) {
        return Err("another program's account is only read: give it as {\"account\", \"program\"}, with no seed or balance".to_owned());
    }
    let account = fields.get("account").and_then(Value::as_str).map(str::trim).ok_or("another program's account needs its \"account\"")?;
    let bare = account.strip_prefix("Public/").unwrap_or(account);
    let id = if bare == SIGNER { None } else { registry::parse_account(bare).ok() };
    if *program != clock_program() || id != Some(CLOCK_ACCOUNT) {
        return Err(format!(
            "a call reads only one account of another program: the network clock, {{\"account\": \"{}\", \"program\": \"{}\"}}",
            registry::account_text(&CLOCK_ACCOUNT),
            registry::account_text(&clock_program())
        ));
    }
    Ok(Reached { account: registry::account_text(&CLOCK_ACCOUNT), seed: None, balance: false, reads: true, token: None })
}

/// One entry of a call's `accounts_json`: an ID (the program's data on that
/// account), `{"account", "seed", "balance"}`, or `{"account", "program"}`
/// (another program's account: the network clock, read; or, Names 0.21, an account of the
/// network's token program, `{"account": "signer" | <id>, "program", "seed"?}`). The account the
/// person chooses is written `signer`, for its balance or its token holding: its data for the
/// program is always the call's first actor.
fn reached(entry: &Value, program: &AccountId, token_programs: &[AccountId]) -> Result<Reached, String> {
    if let Value::Object(fields) = entry {
        if let Some(other) = fields.get("program") {
            let text = other.as_str().map(str::trim).ok_or("\"program\" is a program ID")?;
            let other = registry::parse_account(text.strip_prefix("Public/").unwrap_or(text))?;
            return foreign(fields, &other, program, token_programs);
        }
    }
    let (account, seed, balance) = match entry {
        Value::String(text) => (Some(text.as_str()), None, false),
        Value::Object(fields) => (
            fields.get("account").and_then(Value::as_str),
            fields.get("seed").and_then(Value::as_str),
            fields.get("balance").and_then(Value::as_bool).unwrap_or(false),
        ),
        _ => return Err("each account is an ID, {\"account\", \"seed\", \"balance\"} or {\"account\", \"program\"}".to_owned()),
    };
    let seed = match seed {
        Some(hex) => Some(
            registry::unhex(hex).ok().and_then(|bytes| <[u8; 32]>::try_from(bytes).ok()).ok_or("a seed is 32 bytes of hex")?,
        ),
        None => None,
    };
    let account = match (account.map(str::trim), seed) {
        (Some(SIGNER), None) if balance => SIGNER.to_owned(),
        (Some(SIGNER), _) => {
            return Err("\"signer\" is listed only for its LEZ balance ({\"account\": \"signer\", \"balance\": true}); its data for the program is always reached".to_owned())
        }
        (Some(text), seed) => {
            let bare = text.strip_prefix("Public/").unwrap_or(text);
            if bare.starts_with("Private/") {
                return Err("a program call reaches public accounts only".to_owned());
            }
            let id = registry::parse_account(bare)?;
            if seed.is_some_and(|seed| registry::pda(program, &seed) != id) {
                return Err(format!("{bare} is not the program's account for that seed"));
            }
            registry::account_text(&id)
        }
        (None, Some(seed)) => registry::account_text(&registry::pda(program, &seed)),
        (None, None) => return Err("each account object needs \"account\" or \"seed\"".to_owned()),
    };
    Ok(Reached { account, seed, balance, reads: false, token: None })
}

/// A call's message, checked: hexadecimal, not empty, at most `max_bytes` bytes.
fn checked_instruction_limit(instruction_hex: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    if instruction_hex.len() > max_bytes * 2 + 2 {
        return Err(format!("the message is at most {max_bytes} bytes"));
    }
    let instruction = registry::unhex(instruction_hex).map_err(|_| "the message is hexadecimal bytes".to_owned())?;
    if instruction.is_empty() {
        return Err("the message is empty".to_owned());
    }
    if instruction.len() > max_bytes {
        return Err(format!("the message is at most {max_bytes} bytes"));
    }
    Ok(instruction)
}

/// A call's message, checked: hexadecimal, not empty, at most `MAX_INSTRUCTION` bytes.
fn checked_instruction(instruction_hex: &str) -> Result<Vec<u8>, String> {
    checked_instruction_limit(instruction_hex, MAX_INSTRUCTION)
}

/// A request to run `program` with the message `instruction_hex`, without the network's token
/// program (as before Names 0.21): see [`call_request_with`].
#[allow(clippy::too_many_arguments)]
pub fn call_request(
    app: &str,
    program_id: &str,
    accounts_json: &str,
    instruction_hex: &str,
    summary: &str,
    label: Option<&Value>,
    names_registry: Option<&AccountId>,
    now: u64,
) -> Result<Value, String> {
    call_request_with(app, program_id, accounts_json, instruction_hex, summary, label, names_registry, None, now)
}

/// A request to run `program` with the message `instruction_hex` (the bytes
/// the program's transaction carries: on LEZ 0.4, `borsh(Message::Instruction(..))`),
/// signed by the account the person chooses. Its own actor of the program
/// comes first, then the accounts in `accounts_json`. `label` is what the
/// program registry said (None without it) and `names_registry` the Names
/// registry, so a call to it can be called out. `token_program` is the network's canonical token
/// program when the wallet is on the profile's chain (Names 0.21): its accounts may be reached,
/// and it may be the root only to set up a holding ([`holding_setup_request`]). The effects are
/// written here from what the call reaches, not from what the app says it does:
/// `app_summary` is kept apart and shown as the app's own words. What a call that reaches token
/// accounts moves is shown from the wallet's trial run ([`token_trial`]).
#[allow(clippy::too_many_arguments)]
pub fn call_request_with(
    app: &str,
    program_id: &str,
    accounts_json: &str,
    instruction_hex: &str,
    summary: &str,
    label: Option<&Value>,
    names_registry: Option<&AccountId>,
    token_program: Option<&AccountId>,
    now: u64,
) -> Result<Value, String> {
    call_request_with_limit(app, program_id, accounts_json, instruction_hex, summary, label, names_registry, token_program, MAX_INSTRUCTION, now)
}

/// Like [`call_request_with`], with an explicit maximum instruction byte length (used by
/// `provider_batch` for `calls` batches, which may carry LEZ block-sized payloads up to 512 KiB).
#[allow(clippy::too_many_arguments)]
pub fn call_request_with_limit(
    app: &str,
    program_id: &str,
    accounts_json: &str,
    instruction_hex: &str,
    summary: &str,
    label: Option<&Value>,
    names_registry: Option<&AccountId>,
    token_program: Option<&AccountId>,
    max_instruction: usize,
    now: u64,
) -> Result<Value, String> {
    let program = registry::parse_account(program_id.trim().strip_prefix("Public/").unwrap_or(program_id.trim()))?;
    if program == registry::NATIVE_TOKEN {
        return Err("that is the native token; send LEZ with propose_transfer".to_owned());
    }
    if accounts_json.len() > MAX_CALL_ACCOUNTS * 160 {
        return Err("the accounts list is too long".to_owned());
    }
    let text = if accounts_json.trim().is_empty() { "[]" } else { accounts_json.trim() };
    let listed: Value = serde_json::from_str(text).map_err(|error| format!("the accounts are not JSON: {error}"))?;
    let listed = listed.as_array().ok_or("the accounts are a JSON array")?;
    if listed.len() > MAX_CALL_ACCOUNTS {
        return Err(format!("a call reaches at most {MAX_CALL_ACCOUNTS} accounts besides the signer's own"));
    }
    if token_program == Some(&program) {
        return holding_setup_request(app, &program, listed, instruction_hex, summary, label, now);
    }
    let token_programs = reachable_token_programs(token_program);
    // An older token program is never a root, not even for a holding set-up: nothing new is
    // made in it (Names 0.22).
    if token_programs.contains(&program) {
        return Err(format!("{} is one of the network's older token programs; a program call can't have it as its root, since it could move the tokens the account holds. Send tokens with propose_transfer", registry::account_text(&program)));
    }
    let accounts: Vec<Reached> = listed.iter().map(|entry| reached(entry, &program, &token_programs)).collect::<Result<_, _>>()?;
    // A call reaches the accounts of one token program at most, so its trial run and its sheet
    // name one (Names 0.22: the current one, or an older one for Vest's old deployment).
    let mut reached_tokens: Vec<AccountId> = Vec::new();
    for token in accounts.iter().filter_map(|reached| reached.token) {
        if !reached_tokens.contains(&token) {
            reached_tokens.push(token);
        }
    }
    if reached_tokens.len() > 1 {
        return Err("a call reaches the accounts of one token program at most; this one lists two".to_owned());
    }
    let instruction = checked_instruction_limit(instruction_hex, max_instruction)?;
    let prefer = preferred_signer(listed)?;

    let label = match label {
        Some(label) if label["profile"] == true => label.clone(),
        other => label_fields(other),
    };
    let program_text = registry::account_text(&program);
    let named = label["text"].as_str().map_or_else(|| short(&program_text), str::to_owned);
    let reaches_tokens = accounts.iter().any(|reached| reached.token.is_some());
    let mut effects = vec![format!("The account you choose signs. {named} may change the data it keeps for {named} on that account.")];
    effects.push(if accounts.iter().any(|reached| reached.account == SIGNER && reached.token.is_none()) {
        format!("{named} can change the LEZ in the account you choose: it may pay into it (a claim or refund does) or take from it, up to all it holds. This call isn't tried first, so check the app's own words below.")
    } else {
        "It can't move the LEZ in the account you choose; only the fee is paid from it.".to_owned()
    });
    for reached in &accounts {
        if reached.token.is_some() {
            effects.push(if reached.account == SIGNER {
                format!("{named} may move the tokens the account you choose holds in the network's token program, up to all of them. What this call moves is shown below, from the wallet's trial run.")
            } else if reached.seed.is_some() {
                format!("Reaches {named}'s own token holding Public/{} (made if it is new).", reached.account)
            } else {
                format!("Reaches the token program's state on Public/{} (a token holding, or a token's definition).", reached.account)
            });
            continue;
        }
        if reached.account == SIGNER {
            continue;
        }
        if reached.reads {
            effects.push("Reads the network clock (the time of the last block). It can't change the clock.".to_owned());
            continue;
        }
        effects.push(match (reached.seed.is_some(), reached.balance) {
            (true, true) => format!("Uses the LEZ balance of {named}'s own account Public/{}.", reached.account),
            (true, false) => format!("Reads or writes {named}'s own account Public/{} (made if it is new).", reached.account),
            (false, true) => format!("Uses the LEZ balance of Public/{}.", reached.account),
            (false, false) => format!("Reads or writes {named}'s data on Public/{}.", reached.account),
        });
    }
    let mut warnings = Vec::new();
    if names_registry == Some(&program) {
        warnings.push("This is the Names registry: a call can change, give away or release the names this account holds.".to_owned());
    }
    warnings.extend(label_warnings(&label, "program"));

    let mut request = base(app, CALL, now)?;
    request.insert("program".into(), json!(program_text));
    request.insert("program_label".into(), label);
    request.insert(
        "accounts".into(),
        Value::from(
            accounts
                .iter()
                .map(|reached| {
                    let mut entry = json!({ "account": reached.account, "seed": reached.seed.map(|seed| registry::hex(&seed)), "balance": reached.balance });
                    if reached.reads {
                        entry["program"] = json!(registry::account_text(&clock_program()));
                    }
                    if let Some(token) = reached.token {
                        entry["program"] = json!(registry::account_text(&token));
                    }
                    entry
                })
                .collect::<Vec<_>>(),
        ),
    );
    request.insert("instruction".into(), json!(registry::hex(&instruction)));
    request.insert("instruction_len".into(), json!(instruction.len()));
    request.insert("app_summary".into(), json!(clean_text(summary, MAX_TEXT)));
    request.insert("effects".into(), json!(effects));
    request.insert("warnings".into(), json!(warnings));
    if reaches_tokens {
        if let Some(token) = reached_tokens.first() {
            request.insert("token_program".into(), json!(registry::account_text(token)));
        }
        request.insert("reaches_tokens".into(), json!(true));
    }
    // The account the app would like to sign (Names 0.22, `prefer`): ticked on the sheet when the
    // app was given it; the person still chooses.
    if let Some(prefer) = prefer {
        request.insert("account_hint".into(), json!(prefer));
    }
    // The wallet tries the call and sizes its gas only as it sends it.
    request.insert("gas".into(), Value::Null);
    Ok(Value::Object(request))
}

/// The signer an app would like (Names 0.22): `"prefer": "Public/<id>"` on a `"signer"` entry,
/// such as `{"account": "signer", "program": <token program>, "prefer": "Public/<id>"}` for the
/// account that holds the token the call spends. Only a hint: the sheet ticks that account when
/// the app was given it, and the person chooses. A wallet before 0.22 ignores the key. Every
/// `prefer` of a call names the same public account.
fn preferred_signer(listed: &[Value]) -> Result<Option<String>, String> {
    let mut found: Option<String> = None;
    for fields in listed.iter().filter_map(Value::as_object) {
        let Some(prefer) = fields.get("prefer") else { continue };
        if fields.get("account").and_then(Value::as_str).map(str::trim) != Some(SIGNER) {
            return Err("\"prefer\" goes on the \"signer\" entry: {\"account\": \"signer\", \"prefer\": \"Public/<id>\"}".to_owned());
        }
        let text = prefer.as_str().map(str::trim).ok_or("\"prefer\" is a public account, Public/<id>")?;
        if text.starts_with("Private/") {
            return Err("\"prefer\" is a public account: a program call is signed by a public one".to_owned());
        }
        let id = registry::parse_account(text.strip_prefix("Public/").unwrap_or(text)).map_err(|_| "\"prefer\" is a public account, Public/<id>".to_owned())?;
        let written = format!("Public/{}", registry::account_text(&id));
        match &found {
            Some(other) if *other != written => return Err("a call prefers one signer: its \"prefer\" entries name two accounts".to_owned()),
            _ => found = Some(written),
        }
    }
    Ok(found)
}

/// The one call whose root may be the network's token program (Names 0.21): `InitializeHolding
/// { definition }` sent to the chosen account's own actor of it, the token's definition its only
/// other account (`[<definition>]`). It sets up the chosen account's empty holding of that token,
/// so the account can receive it; nothing moves. Anything else sent to the token program is
/// refused ([`TOKEN_ROOT_REFUSED`]): as the root it could move what the account holds.
fn holding_setup_request(app: &str, token: &AccountId, listed: &[Value], instruction_hex: &str, summary: &str, label: Option<&Value>, now: u64) -> Result<Value, String> {
    let instruction = checked_instruction(instruction_hex)?;
    let definition = holding_setup_of(&instruction).ok_or_else(|| TOKEN_ROOT_REFUSED.to_owned())?;
    if definition == *token || definition == registry::NATIVE_TOKEN || definition == clock_program() {
        return Err("that is not a token's definition".to_owned());
    }
    let definition_text = registry::account_text(&definition);
    let named = match listed {
        [Value::String(text)] => Some(text.trim()),
        [Value::Object(fields)] if fields.len() == 1 => fields.get("account").and_then(Value::as_str).map(str::trim),
        _ => None,
    };
    let named = named.map(|text| text.strip_prefix("Public/").unwrap_or(text)).and_then(|text| registry::parse_account(text).ok());
    if named != Some(definition) {
        return Err(format!("setting up a token holding reaches only the token's definition: give the accounts as [\"{definition_text}\"]"));
    }
    let label = match label {
        Some(label) if label["profile"] == true => label.clone(),
        other => label_fields(other),
    };
    let warnings = label_warnings(&label, "token program");
    let effects = vec![
        format!("Sets up an empty holding of token {} on the account you choose, so that account can receive it. Nothing moves; only the fee is paid.", short(&definition_text)),
        "An account holds one token of the network's token program at a time; the wallet's trial run below shows whether the account you choose can take this one.".to_owned(),
    ];
    let token_text = registry::account_text(token);
    let mut request = base(app, CALL, now)?;
    request.insert("program".into(), json!(token_text));
    request.insert("program_label".into(), label);
    request.insert("accounts".into(), json!([{ "account": definition_text, "seed": null, "balance": false }]));
    request.insert("instruction".into(), json!(registry::hex(&instruction)));
    request.insert("instruction_len".into(), json!(instruction.len()));
    request.insert("app_summary".into(), json!(clean_text(summary, MAX_TEXT)));
    request.insert("effects".into(), json!(effects));
    request.insert("warnings".into(), json!(warnings));
    request.insert("token_program".into(), json!(token_text));
    request.insert("token_setup".into(), json!(definition_text));
    request.insert("reaches_tokens".into(), json!(true));
    request.insert("gas".into(), Value::Null);
    Ok(Value::Object(request))
}

// ── The Names app's own requests (Names 0.21.2, "Add a token") ──
//
// Setting up an account to receive a token, and funding a new account for one, are the Names
// app's own sends. They go through the same pending requests and the same approval sheet as an
// app's (the trial run, the fee, Approve), as the app `names_ui`, with `own` saying which and
// `account` the one account the sheet offers (the person picked it on the Add a token screen).

/// `own` on the Names app's request to set up an account to receive a token.
pub const OWN_TOKEN_SETUP: &str = "token_setup";
/// `own` on the Names app's request to fund a new account for a token.
pub const OWN_TOKEN_FUND: &str = "token_fund";
/// `own` on the Names app's request to wrap native LEZ into wLEZ (1:1).
pub const OWN_WRAP: &str = "wrap";
/// `own` on the Names app's request to unwrap wLEZ back into native LEZ (1:1).
pub const OWN_UNWRAP: &str = "unwrap";

/// The Names app's own request to set up `account` (`Public/<id>`) to receive the token
/// `definition` of the network's token program `token` (`InitializeHolding`, checked exactly as an
/// app's set-up is). `name` is the token's own name, for the sheet.
pub fn own_token_setup_request(app: &str, token: &AccountId, definition: &AccountId, name: &str, account: &str, now: u64) -> Result<Value, String> {
    let (private, id) = account_ref(account)?;
    if private {
        return Err("only a public account can be set up to receive a token".to_owned());
    }
    if id == *definition {
        return Err("that account is the token's own address".to_owned());
    }
    let mut message = vec![INITIALIZE_HOLDING];
    message.extend_from_slice(definition);
    let listed = [json!(registry::account_text(definition))];
    let request = holding_setup_request(app, token, &listed, &registry::hex(&message), "", None, now)?;
    let mut request = request.as_object().cloned().ok_or("a set-up request")?;
    let def_text = registry::account_text(definition);
    let shown = token_label(Some(name).filter(|name| !name.trim().is_empty()), &def_text);
    let at = short(&registry::account_text(&id));
    let mut warnings = Vec::new();
    if let Some(warn) = crate::swap::lookalike_warning(&def_text, Some(name), crate::profile::tokens(), crate::profile::wrapped_native()) {
        warnings.push(warn);
    }
    request.insert("own".into(), json!(OWN_TOKEN_SETUP));
    request.insert("account".into(), json!(account_written(false, &id)));
    request.insert("token_name".into(), json!(shown));
    request.insert("title".into(), json!(format!("Set up to receive {shown}")));
    // The network's own token program, named by the profile: no Program Registry warning.
    request.insert("program_label".into(), json!({ "registry": false, "text": "the network's token program", "kind": null, "verified": null, "stale": null, "upgradeable": null }));
    request.insert("warnings".into(), json!(warnings));
    request.insert(
        "effects".into(),
        json!([
            format!("Sets up account {at} to receive {shown}. Nothing moves; only the network fee is paid, from that account."),
            format!("An account can receive only one token of the network's token program, and this can't be undone: after this, {at} can receive {shown} and no other token."),
        ]),
    );
    Ok(Value::Object(request))
}

/// The Names app's own request to send `amount` LEZ from `from` (`Public/<id>`, picked on the Add
/// a token screen) to a new account of the wallet, by its initial key `key` (66 hex: a public
/// account the chain hasn't seen is credited only with its key), so it can pay the fee of setting
/// itself up to receive the token `definition` (`name`). `new_account` is that account.
#[allow(clippy::too_many_arguments)]
pub fn own_token_fund_request(app: &str, from: &str, key: &str, new_account: &str, amount: u128, definition: &AccountId, name: &str, now: u64) -> Result<Value, String> {
    let (private, _) = account_ref(from)?;
    if private {
        return Err("on LEZ 0.4 a new account is funded from a public account".to_owned());
    }
    if amount == 0 {
        return Err("nothing to send".to_owned());
    }
    let request = transfer_request(app, ASSET, &amount.to_string(), key, now)?;
    let mut request = request.as_object().cloned().ok_or("a transfer request")?;
    let def_text = registry::account_text(definition);
    let shown = token_label(Some(name).filter(|name| !name.trim().is_empty()), &def_text);
    request.insert("own".into(), json!(OWN_TOKEN_FUND));
    request.insert("account".into(), json!(from.trim()));
    request.insert("for_account".into(), json!(new_account));
    request.insert("for_token".into(), json!(def_text));
    request.insert("for_token_name".into(), json!(shown));
    request.insert("title".into(), json!(format!("Send {} LEZ to your new account for {shown}", grouped(amount))));
    if let Some(warn) = crate::swap::lookalike_warning(&def_text, Some(name), crate::profile::tokens(), crate::profile::wrapped_native()) {
        request.insert("warnings".into(), json!([warn]));
    }
    Ok(Value::Object(request))
}

/// The Names app's own request to wrap `amount` native LEZ from `from` into `amount` `symbol`
/// (e.g. wLEZ) at `to_holding`, in a single transaction (initializing `to_holding` on first wrap
/// in the same approval when `initialize_holding` is true).
#[allow(clippy::too_many_arguments)]
pub fn own_wrap_request(
    app: &str,
    wlez_program: &AccountId,
    token_program: &AccountId,
    symbol: &str,
    from: &AccountId,
    to_holding: &AccountId,
    amount: u128,
    initialize_holding: bool,
    now: u64,
) -> Result<Value, String> {
    if amount == 0 {
        return Err("the amount must be more than 0".to_owned());
    }
    let pdas = crate::swap::wlez_pdas(wlez_program);
    if *from == pdas.vault {
        return Err("cannot wrap from the wLEZ vault".to_owned());
    }
    if *to_holding == pdas.burn_holding || *to_holding == pdas.definition {
        return Err("cannot wrap into a reserved wLEZ account".to_owned());
    }
    let sym = clean_text(symbol.trim(), 24);
    let sym = if sym.is_empty() { "wLEZ".to_owned() } else { sym };
    let program_text = registry::account_text(wlez_program);
    let def_text = registry::account_text(&pdas.definition);
    let from_text = registry::account_text(from);
    let to_text = registry::account_text(to_holding);
    let amt = grouped(amount);
    let message = crate::swap::wlez_wrap_message(from, to_holding, amount);
    let wrapped = crate::profile::WrappedNative {
        program: program_text.clone(),
        definition: def_text.clone(),
        symbol: sym.clone(),
    };
    let label = profile_wrapped_native_label(wlez_program, Some(&wrapped)).expect("matches program");
    let mint_line = if initialize_holding {
        format!(
            "Creates your {sym} account Public/{} and mints {amt} {sym} into it in this same approval.",
            short(&to_text)
        )
    } else {
        format!("{amt} {sym} is minted into your {sym} account Public/{}.", short(&to_text))
    };
    let mut request = base(app, CALL, now)?;
    request.insert("own".into(), json!(OWN_WRAP));
    request.insert("account".into(), json!(account_written(false, from)));
    request.insert("to_account".into(), json!(account_written(false, to_holding)));
    request.insert("initialize_holding".into(), json!(initialize_holding));
    request.insert("wrap_amount".into(), json!(amount.to_string()));
    request.insert("wrap_symbol".into(), json!(sym));
    request.insert("wrap_definition".into(), json!(def_text));
    request.insert("title".into(), json!(format!("Wrap {amt} LEZ into {amt} {sym}")));
    request.insert("program".into(), json!(program_text));
    request.insert("program_label".into(), label);
    request.insert("accounts".into(), json!([]));
    request.insert("instruction".into(), json!(registry::hex(&message)));
    request.insert("instruction_len".into(), json!(message.len()));
    request.insert("app_summary".into(), json!(""));
    request.insert("token_program".into(), json!(registry::account_text(token_program)));
    request.insert("reaches_tokens".into(), json!(true));
    request.insert("warnings".into(), json!([]));
    request.insert(
        "effects".into(),
        json!([
            format!("{amt} LEZ leaves Public/{} into the {sym} vault.", short(&from_text)),
            mint_line,
            "Exact 1:1 — no pool, no fee except the network fee.",
        ]),
    );
    request.insert("gas".into(), Value::Null);
    Ok(Value::Object(request))
}

/// The Names app's own request to unwrap `amount` `symbol` (e.g. wLEZ) from `from_holding` back
/// into `amount` native LEZ at `to`, with `fee_payer` paying gas. When `from_ata` is true, the
/// names tool moves the tokens from the main account's receive address (ATA) first.
#[allow(clippy::too_many_arguments)]
pub fn own_unwrap_request(
    app: &str,
    wlez_program: &AccountId,
    token_program: &AccountId,
    symbol: &str,
    from_holding: &AccountId,
    to: &AccountId,
    fee_payer: &AccountId,
    amount: u128,
    from_ata: bool,
    now: u64,
) -> Result<Value, String> {
    if amount == 0 {
        return Err("the amount must be more than 0".to_owned());
    }
    let pdas = crate::swap::wlez_pdas(wlez_program);
    if !from_ata && (*from_holding == pdas.burn_holding || *from_holding == pdas.definition) {
        return Err("cannot unwrap from a reserved wLEZ account".to_owned());
    }
    if *to == pdas.vault {
        return Err("cannot unwrap native LEZ into the wLEZ vault".to_owned());
    }
    let sym = clean_text(symbol.trim(), 24);
    let sym = if sym.is_empty() { "wLEZ".to_owned() } else { sym };
    let program_text = registry::account_text(wlez_program);
    let def_text = registry::account_text(&pdas.definition);
    let from_text = registry::account_text(from_holding);
    let to_text = registry::account_text(to);
    let amt = grouped(amount);
    let message = crate::swap::wlez_unwrap_message(from_holding, to, amount);
    let wrapped = crate::profile::WrappedNative {
        program: program_text.clone(),
        definition: def_text.clone(),
        symbol: sym.clone(),
    };
    let label = profile_wrapped_native_label(wlez_program, Some(&wrapped)).expect("matches program");
    let burn_line = if from_ata {
        format!("Moves {amt} {sym} from your receive address into your {sym} account, then burns {amt} {sym}.")
    } else {
        format!("{amt} {sym} is burned from Public/{}.", short(&from_text))
    };
    let mut request = base(app, CALL, now)?;
    request.insert("own".into(), json!(OWN_UNWRAP));
    request.insert("account".into(), json!(account_written(false, if from_ata { fee_payer } else { from_holding })));
    request.insert("to_account".into(), json!(account_written(false, to)));
    request.insert("fee_payer".into(), json!(account_written(false, fee_payer)));
    request.insert("from_ata".into(), json!(from_ata));
    request.insert("wrap_amount".into(), json!(amount.to_string()));
    request.insert("wrap_symbol".into(), json!(sym));
    request.insert("wrap_definition".into(), json!(def_text));
    request.insert("title".into(), json!(format!("Unwrap {amt} {sym} into {amt} LEZ")));
    request.insert("program".into(), json!(program_text));
    request.insert("program_label".into(), label);
    request.insert("accounts".into(), json!([]));
    request.insert("instruction".into(), json!(registry::hex(&message)));
    request.insert("instruction_len".into(), json!(message.len()));
    request.insert("app_summary".into(), json!(""));
    request.insert("token_program".into(), json!(registry::account_text(token_program)));
    request.insert("reaches_tokens".into(), json!(!from_ata));
    request.insert("warnings".into(), json!([]));
    request.insert(
        "effects".into(),
        json!([
            burn_line,
            format!("{amt} LEZ arrives in Public/{} from the {sym} vault.", short(&to_text)),
            "Exact 1:1 — no pool, no fee except the network fee.",
        ]),
    );
    request.insert("gas".into(), Value::Null);
    Ok(Value::Object(request))
}

/// The one account a Names app's own request may use (`own`, `account`), or None for an app's.
pub fn own_pinned<'a>(request: &'a Value, names_app: &str) -> Option<&'a str> {
    if request["app"] != names_app || !request["own"].is_string() {
        return None;
    }
    request["account"].as_str()
}

/// The accounts a stored call reaches, read back. A read of another program's account is taken
/// back only as the clock's, and a token account only under the token program the request was
/// made for (`token_program`), its seed again the calling program's.
pub fn stored_reached(request: &Value) -> Result<Vec<Reached>, String> {
    let token_program = request["token_program"].as_str();
    request["accounts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            let seed = match entry["seed"].as_str() {
                Some(hex) => Some(
                    registry::unhex(hex).ok().and_then(|bytes| <[u8; 32]>::try_from(bytes).ok()).ok_or("a stored seed is unreadable")?,
                ),
                None => None,
            };
            let account = entry["account"].as_str().unwrap_or_default().to_owned();
            let (reads, token) = match entry["program"].as_str() {
                None => (false, None),
                Some(program) if program == registry::account_text(&clock_program()) && account == registry::account_text(&CLOCK_ACCOUNT) && seed.is_none() && entry["balance"] != true => (true, None),
                Some(program) if Some(program) == token_program && entry["balance"] != true => {
                    let token = registry::parse_account(program)?;
                    if account == SIGNER {
                        if seed.is_some() {
                            return Err("a stored call reaches an account it may not".to_owned());
                        }
                    } else {
                        let id = registry::parse_account(&account)?;
                        if let Some(seed) = seed {
                            let call_program = registry::parse_account(request["program"].as_str().unwrap_or_default())?;
                            if registry::pda(&call_program, &seed) != id {
                                return Err("a stored call reaches an account it may not".to_owned());
                            }
                        }
                    }
                    (false, Some(token))
                }
                Some(_) => return Err("a stored call reads an account it may not".to_owned()),
            };
            Ok(Reached { account, seed, balance: entry["balance"] == true, reads, token })
        })
        .collect()
}

/// A token as a sheet line names it: its name as its definition gives it (the maker's text,
/// cleaned), else `token <short id>`.
fn token_label(name: Option<&str>, definition: &str) -> String {
    match name.map(|name| clean_text(name, 32)).filter(|name| !name.trim().is_empty()) {
        Some(name) => name,
        None => format!("token {}", short(definition)),
    }
}

/// Why a token sheet can't show what a call moves while the names tool in use can't try calls
/// (a bare build) or tries them without the token report (older than 0.21): the sheet offers the
/// one-time download of the proving tool then (`needs_prover`).
pub const TOKEN_TRIAL_NEEDS_PROVER: &str = "Names needs its updated proving tool (about 80 MB, one time) to show what this call moves.";

/// What a call that reaches token accounts moves, for its approval sheet (Names 0.21), from the
/// wallet's trial run of it with `signer` (`names module estimate`, its `tokens` part:
/// `{"token_program", "changes": [{"account", "definition", "name", "before", "after", "new"?,
/// "kind"?}], "later": [{"account", "definition", "name", "amount"}], "unreadable": [..],
/// "error"?}`). `trial` is the CLI's answer (None while it runs), `error` why it couldn't run.
///
/// `{state: "trying" | "failed" | "ready", ok, signer, lines, why, limits}`: `ok` only when the
/// trial ran, didn't revert and every token change it made reads; then `lines` say every change
/// in plain words ("Your VESTTEST: 32,581,543 → 31,581,543"), never fewer than the trial shows,
/// and `limits` the most each signing account's holding may lose when it is sent (what the trial
/// showed: the send is refused if it would take more).
pub fn token_trial(request: &Value, signer: &str, trial: Option<&Value>, error: Option<&str>) -> Value {
    token_trial_labeled(request, signer, trial, error, &std::collections::HashMap::new())
}

/// Like [`token_trial`], attaching verified LNS labels (`definition -> "lns:<name>"`) next to
/// matching token names on the network's current token program.
pub fn token_trial_with_lns(
    request: &Value,
    signer: &str,
    trial: Option<&Value>,
    error: Option<&str>,
    lns_labels: &std::collections::HashMap<String, String>,
) -> Value {
    token_trial_labeled(request, signer, trial, error, lns_labels)
}

fn token_label_with_lns(
    name: Option<&str>,
    definition: &str,
    older: bool,
    lns_labels: &std::collections::HashMap<String, String>,
) -> String {
    let base = token_label(name, definition);
    if older {
        return base;
    }
    match lns_labels.get(definition).map(String::as_str).filter(|s| !s.is_empty()) {
        Some(lns) => format!("{base} ({lns})"),
        None => base,
    }
}

fn token_trial_labeled(
    request: &Value,
    signer: &str,
    trial: Option<&Value>,
    error: Option<&str>,
    lns_labels: &std::collections::HashMap<String, String>,
) -> Value {
    let not_ok = |state: &str, why: String| json!({ "state": state, "ok": false, "signer": signer, "lines": [], "why": why, "limits": [] });
    let Some(trial) = trial.filter(|trial| trial["estimating"] != true) else {
        return match error {
            Some(why) => not_ok("failed", format!("The wallet couldn't try this call: {}", clean_text(why, 200))),
            None => not_ok("trying", "The wallet is trying this call to see what it moves…".to_owned()),
        };
    };
    if let Some(reason) = trial["revert"].as_str() {
        return not_ok("failed", format!("The wallet's trial run of this call fails, so it can't be sent: {}", clean_text(reason, 200)));
    }
    // A bare names tool can't try calls (`simulated: false`), and one older than 0.21 tries them
    // without the token report: either way the person is offered the one-time download of the
    // proving tool (`needs_prover`, the button private claims use). Round 6, R6-1.
    if trial["simulated"] != true || !trial["tokens"].is_object() {
        let mut shown = not_ok("failed", TOKEN_TRIAL_NEEDS_PROVER.to_owned());
        shown["needs_prover"] = json!(true);
        return shown;
    }
    let tokens = &trial["tokens"];
    if let Some(why) = tokens["error"].as_str() {
        return not_ok("failed", format!("The wallet couldn't work out what this call moves in tokens: {}", clean_text(why, 200)));
    }
    let program = request["token_program"].as_str().unwrap_or_default();
    if program.is_empty() || tokens["token_program"].as_str() != Some(program) {
        return not_ok("failed", "The trial run was of another token program than this call reaches.".to_owned());
    }
    if let Some(first) = tokens["unreadable"].as_array().and_then(|list| list.first()) {
        return not_ok(
            "failed",
            format!("The trial run changes token state the wallet can't read (on Public/{}), so it can't show what that moves; it refuses.", short(first.as_str().unwrap_or_default())),
        );
    }
    let signer_id = signer.strip_prefix("Public/").unwrap_or(signer);
    let program_text = request["program"].as_str().unwrap_or_default();
    let named = request["program_label"]["text"].as_str().map_or_else(|| short(program_text), str::to_owned);
    // The calling program's own accounts: the entries it gave with a seed.
    let own: Vec<&str> = request["accounts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry["seed"].is_string())
        .filter_map(|entry| entry["account"].as_str())
        .collect();
    let who = |account: &str| {
        if own.contains(&account) {
            format!("{named}'s own account {}", short(account))
        } else {
            format!("Public/{}", short(account))
        }
    };
    let number = |value: &Value| value.as_str().and_then(|text| text.parse::<u128>().ok());
    let unreadable = || not_ok("failed", "The trial run gave a token balance the wallet can't read, so it refuses.".to_owned());
    // A call that reads the network clock (a vesting claim accrues by the second) moves a little
    // more or less by the time its block comes than in the trial: its amounts are said as "about"
    // (Names 0.21.2, round 8 C7).
    let clock = registry::account_text(&clock_program());
    let timed = request["accounts"].as_array().is_some_and(|list| list.iter().any(|entry| entry["program"] == clock.as_str()));
    let about = if timed { "about " } else { "" };
    // Older token programs (Names 0.22: Vest's old deployment) are named on every token line of
    // the sheet so the person sees which program's balance moves.
    let older = registry::parse_account(program)
        .ok()
        .is_some_and(|id| profile_legacy_token_programs().contains(&id));
    let older_tag = if older { format!(" (older token program {})", short(program)) } else { String::new() };
    // What the signer's own holdings gain or lose, for the History's line (round 8 C9).
    let mut moves: Vec<Value> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut named_tokens: Vec<(String, String)> = Vec::new();
    let mut note = |label: &str, definition: &str| {
        if !definition.is_empty() && !named_tokens.iter().any(|(_, seen)| seen == definition) {
            named_tokens.push((label.to_owned(), definition.to_owned()));
        }
    };
    let mut taken: u128 = 0;
    for row in tokens["changes"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let account = row["account"].as_str().unwrap_or_default();
        let definition = row["definition"].as_str().unwrap_or_default();
        let raw = token_label_with_lns(row["name"].as_str(), definition, older, lns_labels);
        let label = format!("{raw}{older_tag}");
        let (Some(before), Some(after)) = (number(&row["before"]), number(&row["after"])) else {
            return unreadable();
        };
        note(&raw, definition);
        match row["kind"].as_str().unwrap_or("holding") {
            "definition" => {
                lines.push(format!("The {label} supply changes: {} → {}.", grouped(before), grouped(after)));
                continue;
            }
            "holding" => {}
            _ => return unreadable(),
        }
        let new = row["new"] == true;
        if account == signer_id {
            taken = taken.saturating_add(before.saturating_sub(after));
            if after != before {
                let change = if after > before { format!("+{}", after - before) } else { format!("-{}", before - after) };
                moves.push(json!({ "token": raw, "definition": definition, "change": change, "about": timed }));
            }
            lines.push(match (new, after) {
                (true, 0) => format!("Set up a {label} holding on Public/{}.", short(signer_id)),
                (true, _) => format!("Set up a {label} holding on Public/{}; it receives {about}{} {raw}.", short(signer_id), grouped(after)),
                (false, _) => format!("Your {label}: {} → {about}{}", grouped(before), grouped(after)),
            });
            continue;
        }
        lines.push(if after > before {
            format!("{} receives {about}{} {label}{}.", who(account), grouped(after - before), if new { " (a new holding)" } else { "" })
        } else if before > after {
            format!("{} pays {about}{} {label}.", who(account), grouped(before - after))
        } else if new {
            format!("{} gets an empty {label} holding.", who(account))
        } else {
            format!("{}'s {label} doesn't change.", who(account))
        });
    }
    for row in tokens["later"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let account = row["account"].as_str().unwrap_or_default();
        let definition = row["definition"].as_str().unwrap_or_default();
        let raw = token_label_with_lns(row["name"].as_str(), definition, older, lns_labels);
        let label = format!("{raw}{older_tag}");
        let Some(amount) = number(&row["amount"]) else {
            return unreadable();
        };
        note(&raw, definition);
        lines.push(if account == signer_id {
            format!("You receive {about}{} {label} later, once your account takes it in.", grouped(amount))
        } else {
            format!("{} receives {about}{} {label} later, once that account takes it in.", who(account), grouped(amount))
        });
    }
    if lines.is_empty() {
        lines.push("The trial run moves no tokens.".to_owned());
    } else if timed {
        lines.push("It reads the network clock, so the amounts are as of the trial run; the block may move a little more or less.".to_owned());
    }
    // The maker's name is only text: the token's ID is said once, too.
    let mut lookalike_warnings: Vec<String> = Vec::new();
    for (label, definition) in &named_tokens {
        if !label.starts_with("token ") {
            lines.push(if older {
                format!("{label} is token {} of older token program {}.", short(definition), short(program))
            } else {
                format!("{label} is token {} of the network's token program.", short(definition))
            });
            if let Some(warn) = crate::swap::lookalike_warning(definition, Some(label), crate::profile::tokens(), crate::profile::wrapped_native()) {
                lines.push(warn.clone());
                if !lookalike_warnings.contains(&warn) {
                    lookalike_warnings.push(warn);
                }
            }
        }
    }
    json!({
        "state": "ready",
        "ok": true,
        "signer": signer,
        "lines": lines,
        "why": null,
        "limits": [{ "account": signer_id, "most": taken.to_string() }],
        "moves": moves,
        "lookalike_warnings": lookalike_warnings,
    })
}

/// `abcd…wxyz`.
pub fn short(text: &str) -> String {
    if text.len() <= 12 {
        return text.to_owned();
    }
    format!("{}…{}", &text[..6], &text[text.len() - 4..])
}

/// Whether a request has been decided: anything but waiting, running, or sent on chain.
pub fn decided(request: &Value) -> bool {
    !matches!(request["state"].as_str(), Some("pending" | "running" | "sent"))
}

/// Drops the oldest ended requests over `MAX_KEPT`.
fn drop_over_cap(requests: &mut Vec<Value>) {
    while requests.len() > MAX_KEPT {
        let Some(oldest) = requests.iter().position(decided) else { break };
        requests.remove(oldest);
    }
}

/// The requests and the access each app has been given.
pub struct Store {
    path: Option<PathBuf>,
    pub requests: Vec<Value>,
    /// app → `{accounts: [account], since}`.
    pub grants: Map<String, Value>,
    /// Secret grants, programs remembered per app and token sources (`provider_private.rs`).
    pub private: crate::provider_private::Grants,
}

impl Store {
    /// Reads the store at `path`; anything unreadable or out of shape is dropped.
    pub fn load(path: Option<PathBuf>) -> Self {
        let saved: Value = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let ok_text = |value: &Value, max: usize| value.as_str().is_some_and(|text| !text.is_empty() && text.len() <= max);
        let mut requests: Vec<Value> = saved["requests"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|request| {
                ok_text(&request["id"], 64)
                    // A phone's payment is the one request whose asker isn't an app (remote.rs).
                    && request["app"].as_str().is_some_and(|app| app_name(app).is_ok() || crate::remote::is_phone(app) && request["kind"] == TRANSFER)
                    && matches!(
                        request["kind"].as_str(),
                        Some(CONNECT | TRANSFER | CALL | CALLS | SET_TEXT | INSCRIBE | PRIVATE_CALL | SECRET | TOKEN_SOURCE)
                            | Some(crate::provider_public::RELAYED_CALL | crate::provider_public::PROGRAMS)
                    )
                    && ok_text(&request["state"], 16)
                    && request["created"].is_u64()
                    && request["expires"].is_u64()
            })
            .cloned()
            .collect();
        // The oldest ended ones go first; one still under way is never dropped (0.26.13).
        drop_over_cap(&mut requests);
        let mut grants = Map::new();
        for (app, grant) in saved["grants"].as_object().into_iter().flatten() {
            if app_name(app).is_err() || grants.len() >= MAX_APPS {
                continue;
            }
            let accounts: Vec<String> = grant["accounts"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter_map(|account| account_ref(account.as_str()?).ok())
                .map(|(private, id)| account_written(private, &id))
                .take(MAX_GRANTED)
                .collect();
            if !accounts.is_empty() {
                grants.insert(app.clone(), json!({ "accounts": accounts, "since": grant["since"].as_u64().unwrap_or(0) }));
            }
        }
        let private = crate::provider_private::Grants::load(&saved);
        let mut store = Self { path, requests, grants, private };
        // A request left from before a restart keeps call bytes only as long as it may still
        // use them.
        store.scrub(now_ms());
        store
    }

    /// Whether a relayed call may still need its call bytes: while the person may approve it,
    /// and once signed, while the app that made it may still have it signed again
    /// (`resign_relayed_call`: within the window, under the count, still connected).
    fn keeps_call_bytes(&self, request: &Value, now: u64) -> bool {
        use crate::provider_public::{MAX_RESIGNS, RESIGN_WINDOW_MS};
        let connected = request["app"].as_str().is_some_and(|app| self.grants.contains_key(app));
        match request["state"].as_str() {
            // A pending call of an app that was disconnected can never be approved now.
            Some("pending") => connected,
            Some("done") => {
                request["decided"].as_u64().is_some_and(|at| at.saturating_add(RESIGN_WINDOW_MS) > now)
                    && request["resigns"].as_u64().unwrap_or(0) < MAX_RESIGNS
                    && connected
            }
            _ => false,
        }
    }

    /// Drops the call bytes, and what is made from them, from every request that can no longer
    /// use them: a relayed call's message and half-signed transaction (a bridge claim's message
    /// carries its claim secret) once it is rejected, cancelled, expired, failed, past its
    /// re-sign window or count, or its app was disconnected; a program call's instruction once
    /// it is decided. Returns whether anything was dropped.
    pub fn scrub(&mut self, now: u64) -> bool {
        let keep: Vec<bool> = self.requests.iter().map(|request| self.keeps_call_bytes(request, now)).collect();
        let mut changed = false;
        for (request, keep) in self.requests.iter_mut().zip(keep) {
            let drop: &[&str] = match request["kind"].as_str() {
                Some(crate::provider_public::RELAYED_CALL) if !keep => &["message", "transaction"],
                Some(CALL) if request["state"] != "pending" => &["instruction"],
                _ => &[],
            };
            if let Some(fields) = request.as_object_mut() {
                for key in drop {
                    changed |= fields.remove(*key).is_some();
                }
            }
        }
        changed
    }

    /// Writes the store, 0600, in one step. Failing to save is not an error
    /// for the caller: the store still serves this run.
    pub fn save(&self) {
        let _ = self.write();
    }

    /// The same for what has to be on disk before anything is sent.
    pub fn save_checked(&self) -> Result<(), String> {
        self.write().map_err(|e| format!("cannot keep a note of this call, so nothing was sent: {e}"))
    }

    fn write(&self) -> std::io::Result<()> {
        if let Some(path) = &self.path {
            // A private call's message (which may carry an app's secret) and its simulation are
            // kept only while the person may still approve it; the job has its own copy.
            // The same rule as `scrub`, applied to what is written, whatever is still in memory.
            let mut written = Store { path: None, requests: self.requests.clone(), grants: self.grants.clone(), private: Default::default() };
            written.scrub(now_ms());
            let requests: Vec<Value> = written
                .requests
                .iter()
                .map(|request| {
                    let mut request = request.clone();
                    if request["kind"] == PRIVATE_CALL && request["state"] != "pending" {
                        if let Some(fields) = request.as_object_mut() {
                            fields.remove("message");
                            fields.remove("report");
                        }
                    }
                    request
                })
                .collect();
            let mut saved = json!({ "requests": requests, "grants": self.grants });
            self.private.save_into(&mut saved);
            crate::cli::write_private(path, saved.to_string().as_bytes())?;
        }
        Ok(())
    }

    /// Expires requests nobody decided in time and forgets old decided ones.
    /// Returns whether anything changed.
    pub fn sweep(&mut self, now: u64) -> bool {
        let mut changed = false;
        for request in &mut self.requests {
            if request["state"] == "pending" && request["expires"].as_u64().is_some_and(|at| at <= now) {
                request["state"] = json!("expired");
                request["decided"] = json!(now);
                changed = true;
            }
        }
        changed |= self.scrub(now);
        let before = self.requests.len();
        self.requests.retain(|request| {
            // From its end, not from the approval: one settled only when Basecamp is opened again the
            // next day must still tell how it ended (0.26.13).
            // `settled`: when Names saw that a batch had ended, which may be a later run.
            let ended = ["decided", "finished", "settled"].iter().filter_map(|key| request[*key].as_u64()).max().unwrap_or(0);
            !decided(request) || ended.saturating_add(KEEP_DECIDED_MS) > now
        });
        drop_over_cap(&mut self.requests);
        changed || self.requests.len() != before
    }

    /// Adds a new request, unless the app or everyone has too many waiting.
    pub fn add(&mut self, request: Value, now: u64) -> Result<(), String> {
        let app = request["app"].as_str().unwrap_or_default().to_owned();
        self.room_for(&app, now)?;
        if self.requests.len() >= MAX_KEPT {
            if let Some(oldest) = self.requests.iter().position(decided) {
                self.requests.remove(oldest);
            }
        }
        self.requests.push(request);
        Ok(())
    }

    /// Whether `app` may make another request now: checked before anything
    /// costly is done for one, such as reading a token from the chain.
    pub fn room_for(&self, app: &str, now: u64) -> Result<(), String> {
        let waiting = |of: Option<&str>| {
            self.requests.iter().filter(|r| r["state"] == "pending" && of.is_none_or(|app| r["app"] == app)).count()
        };
        if waiting(Some(app)) >= MAX_PENDING_PER_APP {
            return Err(format!("this app already has {MAX_PENDING_PER_APP} requests waiting; wait for the person to answer them"));
        }
        if waiting(None) >= MAX_PENDING {
            return Err("the wallet has too many requests waiting; try again later".to_owned());
        }
        let recent = self
            .requests
            .iter()
            .filter(|r| r["app"] == app && r["created"].as_u64().unwrap_or(0).saturating_add(60 * 60 * 1000) > now)
            .count();
        if recent >= MAX_PER_HOUR {
            return Err(format!("this app has made {MAX_PER_HOUR} requests in the last hour; try again later"));
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Value> {
        self.requests.iter().find(|request| request["id"] == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Value> {
        self.requests.iter_mut().find(|request| request["id"] == id)
    }

    /// The accounts `app` has been given.
    pub fn granted(&self, app: &str) -> Vec<String> {
        self.grants
            .get(app)
            .and_then(|grant| grant["accounts"].as_array())
            .map(|accounts| accounts.iter().filter_map(|account| account.as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    }

    /// Gives `app` these accounts too.
    pub fn grant(&mut self, app: &str, accounts: &[String], now: u64) -> Result<Vec<String>, String> {
        if !self.grants.contains_key(app) && self.grants.len() >= MAX_APPS {
            return Err(format!("{MAX_APPS} apps already have access; take it back from one in Settings first"));
        }
        let mut all = self.granted(app);
        for account in accounts {
            if !all.contains(account) {
                all.push(account.clone());
            }
        }
        if all.len() > MAX_GRANTED {
            return Err(format!("an app can be given at most {MAX_GRANTED} accounts"));
        }
        let since = self.grants.get(app).and_then(|grant| grant["since"].as_u64()).unwrap_or(now);
        self.grants.insert(app.to_owned(), json!({ "accounts": all, "since": since }));
        Ok(all)
    }

    /// Takes back everything `app` was given. Returns whether it had anything.
    pub fn revoke(&mut self, app: &str) -> bool {
        let private = self.private.revoke(app);
        let revoked = self.grants.remove(app).is_some() || private;
        let now = now_ms();
        // "Remove access" ends what the app still waits on too (deep review A3): a payment, call,
        // secret or declaration it asked for before can no longer be approved.
        self.reject_waiting(app, ACCESS_TAKEN_BACK, now);
        // A disconnected app's relayed calls can't be signed again: their bytes go now.
        self.scrub(now);
        revoked
    }

    /// Rejects every request `app` still waits on, saying `why`. Returns whether there was any.
    pub fn reject_waiting(&mut self, app: &str, why: &str, now: u64) -> bool {
        let mut any = false;
        for request in self.requests.iter_mut().filter(|request| request["app"] == app && request["state"] == "pending") {
            request["state"] = json!("rejected");
            request["decided"] = json!(now);
            request["error"] = json!(why);
            any = true;
        }
        any
    }
}

/// What an app can rely on about a `failed` request without reading its words (`outcome`, 0.26.13):
/// `unknown` when it may have gone through, `not_sent` when it was cut off and surely wasn't sent.
/// None for any other failure. Says nothing of the person's accounts.
fn failed_outcome(request: &Value) -> Option<&'static str> {
    if request["state"] != "failed" {
        return None;
    }
    let says = |words: &str| [&request["problem"], &request["error"]].iter().any(|text| text.as_str().is_some_and(|text| text.contains(words)));
    if ["may have gone through", "not confirmed in a block yet", "the job's record is gone", "was interrupted by a restart"].into_iter().any(says) {
        Some("unknown")
    } else if says(crate::provider_batch::NOT_SENT) {
        Some("not_sent")
    } else {
        None
    }
}

/// A request as the app that made it sees it: what it asked, and how it
/// went. Never the job's log, which may show the person's accounts.
pub fn app_view(request: &Value) -> Value {
    // A `set_text` request names the paying/holding account only on the wallet's sheet until
    // approved, so a pending/rejected/cancelled request never exposes wallet accounts
    // (independent review, 0.21.21: ChunkTech's requests then; `set_text` replaced `point_name`).
    let hide_account = request["kind"].as_str() == Some(SET_TEXT) && !matches!(
        request["state"].as_str(),
        Some("running" | "done" | "failed")
    );
    let mut view = json!({
        "request": request["id"],
        "kind": request["kind"],
        "state": request["state"],
        "created": request["created"],
        "expires": request["expires"],
        "decided": request["decided"],
        "account": if hide_account { Value::Null } else { request["account"].clone() },
        "tx": request["tx"],
        "error": request["error"],
    });
    if let Some(code) = request["error_code"].as_str() {
        view["error_code"] = json!(code);
    }
    if let Some(outcome) = failed_outcome(request) {
        view["outcome"] = json!(outcome);
    }
    match request["kind"].as_str() {
        Some(CONNECT) => view["accounts"] = request["granted"].clone(),
        Some(TRANSFER) => {
            for key in ["asset", "asset_kind", "token_name", "amount", "destination"] {
                view[key] = request[key].clone();
            }
            zone_view(&mut view, request);
        }
        Some(CALL) => {
            view["program"] = request["program"].clone();
            zone_view(&mut view, request);
        }
        Some(CALLS) => {
            for key in [
                "count",
                "completed",
                "current",
                "paused",
                "progress",
                "fee_about",
                "fee_at_most",
                "fee_note",
                "fee_spent",
                "items",
                "programs",
                "started",
                "finished",
            ] {
                view[key] = request[key].clone();
            }
            zone_view(&mut view, request);
        }
        Some(SET_TEXT) => {
            for key in [
                "name",
                "display",
                "key",
                "value",
                "clear_keys",
                "action",
                "term",
                "registry_price",
                "registry_mode",
                "fee_estimate",
                "fee_note",
                "step",
                "steps_total",
                "phase",
                "started",
                "finished",
                "progress",
            ] {
                view[key] = request[key].clone();
            }
            zone_view(&mut view, request);
            // One asked for without access (or for the main name) says only what the app itself
            // wrote until the person approves it (Names 0.26.2).
            if hide_account && request["quiet"] == true {
                view["zone"] = Value::Null;
                view["zone_channel"] = Value::Null;
                if request["main_name"] == true {
                    view["name"] = json!("");
                    view["display"] = json!("");
                }
            }
        }
        Some(INSCRIBE) => {
            for key in ["chain", "says", "submission", "text", "fee", "channel", "msg_id"] {
                view[key] = request[key].clone();
            }
        }
        // The app sees how its call stands, never the simulation (it may show the person's
        // balances): `check` is running, needs_prover, downloading_prover, ready, refused or failed;
        // `phase` while it runs. For a public-signer call, once `check == "ready"`, `quote` exposes
        // only the public signer's fee figures and refusal code (never private rows or balances).
        Some(PRIVATE_CALL) => {
            for key in ["programs", "check", "phase", "message_len"] {
                view[key] = request[key].clone();
            }
            if request["signer"].is_string() {
                view["signer"] = request["signer"].clone();
                if request["check"] == "ready" && request["report"].is_object() {
                    view["quote"] = crate::provider_private::app_quote(request);
                }
            }
            zone_view(&mut view, request);
        }
        // A relayed call: how its build stands, and once approved, the half-signed transaction
        // and its hash (what the app hands its relay). The person's other accounts never show.
        Some(crate::provider_public::RELAYED_CALL) => {
            for key in ["program", "check", "message_len", "transaction", "hash", "resigns"] {
                view[key] = request[key].clone();
            }
            view["payer"] = request["fee"]["payer"].clone();
            view["network"] = request["network"].clone();
        }
        Some(crate::provider_public::PROGRAMS) => view["programs"] = request["programs"].clone(),
        Some(SECRET) => view["scope"] = request["scope"].clone(),
        Some(TOKEN_SOURCE) => view["token_program"] = request["token_program"].clone(),
        _ => {}
    }
    view
}

/// Adds the zone a transfer or a call was asked for to the app's view of it: `zone`
/// (`home`, or the zone's channel) and `zone_channel` when it is known. Never what the
/// person calls the zone.
fn zone_view(view: &mut Value, request: &Value) {
    view["zone"] = json!(request["zone"].as_str().unwrap_or(crate::zones::HOME));
    view["zone_channel"] = request["zone_channel"].clone();
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
    const TWO: &str = "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";

    /// Names 0.22: an app may say which account it would like to sign (`prefer` on the signer
    /// entry); it becomes the sheet's `account_hint`, and a malformed or misplaced one is refused.
    /// Names 0.22: with no Program Registry answer, the network's token program (and an older
    /// one of the profile) is named by the profile, with no "isn't installed" warning.
    #[test]
    fn the_network_s_token_program_is_named_by_its_profile() {
        let current = [9u8; 32];
        let label = profile_token_label(&current, Some(&current)).unwrap();
        assert_eq!((label["text"].as_str(), label["profile"].as_bool()), (Some("the network's token program"), Some(true)));
        assert!(label_warnings(&label, "token program").is_empty());
        assert!(profile_token_label(&[8u8; 32], Some(&current)).is_none(), "any other program is not named");
        assert!(profile_token_label(&current, None).is_none(), "off the profile's chain, nothing is named");
        let mut request = json!({});
        add_token(&mut request, Some("TKNA"), &current, Some(&label));
        assert_eq!((request["program_label"]["text"].as_str(), request["warnings"].as_array().map(Vec::len)), (Some("the network's token program"), Some(0)));
        let mut unknown = json!({});
        add_token(&mut unknown, Some("TKNA"), &[8u8; 32], None);
        assert!(unknown["warnings"][0].as_str().unwrap().contains("isn't installed"));
    }

    #[test]
    fn a_call_may_prefer_a_signer() {
        let program = registry::account_text(&[7u8; 32]);
        let token = [9u8; 32];
        let holder = registry::account_text(&[5u8; 32]);
        let tok = registry::account_text(&token);
        let made = call_request_with("vest", &program, &json!([{ "account": "signer", "program": tok, "prefer": format!("Public/{holder}") }]).to_string(), "01", "", None, None, Some(&token), 1).unwrap();
        assert_eq!(made["account_hint"], format!("Public/{holder}"));
        let bare = call_request_with("vest", &program, &json!([{ "account": "signer", "balance": true, "prefer": holder }]).to_string(), "01", "", None, None, None, 1).unwrap();
        assert_eq!(bare["account_hint"], format!("Public/{holder}"));
        assert!(call_request_with("vest", &program, &json!([{ "account": "signer", "balance": true }]).to_string(), "01", "", None, None, None, 1).unwrap().get("account_hint").is_none());
        for (accounts, why) in [
            (json!([{ "account": holder, "prefer": format!("Public/{holder}") }]), "goes on the"),
            (json!([{ "account": "signer", "balance": true, "prefer": "Private/abc" }]), "public one"),
            (json!([{ "account": "signer", "balance": true, "prefer": "nope" }]), "Public/<id>"),
            (json!([{ "account": "signer", "balance": true, "prefer": holder }, { "account": "signer", "program": tok, "prefer": program }]), "two accounts"),
        ] {
            let error = call_request_with("vest", &program, &accounts.to_string(), "01", "", None, None, Some(&token), 1).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }

    #[test]
    fn app_text_is_cleaned_before_anyone_sees_it() {
        assert_eq!(clean_text("  pay\n\tme  now ", 100), "pay me now");
        // Right-to-left override and zero-width space can't hide or reorder text.
        assert_eq!(clean_text("send 1\u{202E}000\u{200B}1", 100), "send 1 000 1");
        assert_eq!(clean_text(&"x".repeat(400), 10).chars().count(), 10);
        assert!(app_name("testimonial_ui").is_ok());
        for bad in ["", "a b", "evil\nNames", "naïve", &"a".repeat(65)] {
            assert!(app_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn accounts_are_written_with_their_kind() {
        assert_eq!(account_ref(&format!("Public/{ONE}")).unwrap().0, false);
        assert_eq!(account_ref(&format!("Private/{ONE}")).unwrap().0, true);
        for bad in [ONE.to_owned(), format!("Public/{ONE}/x"), "Public/nope".to_owned(), format!("public/{ONE}")] {
            assert!(account_ref(&bad).is_err(), "{bad}");
        }
    }

    /// Deep review A3: "Remove access" ends the app's waiting requests, so none of them can be
    /// approved after; another app's, and a request already decided, stay as they were.
    #[test]
    fn taking_access_back_ends_the_app_s_waiting_requests() {
        let mut store = Store { path: None, requests: Vec::new(), grants: Default::default(), private: Default::default() };
        store.grant("tips_ui", &[format!("Public/{ONE}")], 5).unwrap();
        store.grant("other_ui", &[format!("Public/{ONE}")], 5).unwrap();
        let pending = transfer_request("tips_ui", "LEZ", "7", "jef", 5).unwrap();
        let mut done = transfer_request("tips_ui", "LEZ", "8", "jef", 5).unwrap();
        done["state"] = json!("done");
        let others = transfer_request("other_ui", "LEZ", "9", "jef", 5).unwrap();
        let ids: Vec<String> = [&pending, &done, &others].iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect();
        store.requests = vec![pending, done, others];
        assert!(store.revoke("tips_ui"));
        let state = |id: &str| store.get(id).unwrap()["state"].clone();
        assert_eq!((state(&ids[0]), state(&ids[1]), state(&ids[2])), (json!("rejected"), json!("done"), json!("pending")));
        assert_eq!(store.get(&ids[0]).unwrap()["error"], ACCESS_TAKEN_BACK);
        assert!(store.granted("tips_ui").is_empty());
        assert_eq!(store.granted("other_ui").len(), 1);
    }

    #[test]
    fn a_transfer_is_checked_when_it_is_asked_for() {
        let made = transfer_request("app", "lez", "1,000", "Jef.lez", 5).unwrap();
        assert_eq!((made["asset"].as_str(), made["amount"].as_str(), made["destination"].as_str()), (Some("LEZ"), Some("1000"), Some("jef")));
        assert_eq!(made["destination_kind"], "name");
        assert_eq!(made["expires"], 5 + PENDING_FOR_MS);
        assert_eq!(made["id"].as_str().unwrap().len(), 32);
        let to_account = transfer_request("app", "", "7", &format!("Public/{ONE}"), 5).unwrap();
        assert_eq!(to_account["destination"], format!("Public/{ONE}"));
        let init_key = "0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2";
        let init_id = "Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA";
        let to_init = transfer_request("app", "LEZ", "7", init_key, 5).unwrap();
        assert_eq!(to_init["destination"], init_key);
        assert_eq!(to_init["destination_kind"], "account");
        let token_to_init = transfer_request("app", TWO, "7", init_key, 5).unwrap();
        assert_eq!(token_to_init["destination"], format!("Public/{init_id}"));
        assert_eq!(made["asset_kind"], NATIVE);
        assert!(transfer_request("app", "USDC", "7", "jef", 5).unwrap_err().contains("neither"));
        for (amount, to) in [("0", "jef"), ("-5", "jef"), ("1.5", "jef"), ("7", ONE), ("7", &format!("Private/{ONE}") as &str), ("7", "$(id)")] {
            assert!(transfer_request("app", "LEZ", amount, to, 5).is_err(), "{amount} {to}");
            assert!(transfer_request("app", TWO, amount, to, 5).is_err(), "token {amount} {to}");
        }
        // The native token's own ID is LEZ, not a token.
        assert_eq!(transfer_request("app", &registry::account_text(&registry::NATIVE_TOKEN), "7", "jef", 5).unwrap()["asset"], ASSET);
    }

    #[test]
    fn a_token_transfer_names_its_token_and_program() {
        // A token is named by its definition's ID; its amounts reach 2^128 - 1.
        let max = u128::MAX.to_string();
        let mut made = transfer_request("app", &format!(" {TWO} "), &max, "jef", 5).unwrap();
        assert_eq!((made["asset"].as_str(), made["asset_kind"].as_str(), made["amount"].as_str()), (Some(TWO), Some(TOKEN), Some(max.as_str())));
        assert_eq!(token_of(&made), Some(registry::parse_account(TWO).unwrap()));
        assert!(transfer_request("app", TWO, "340282366920938463463374607431768211456", "jef", 5).is_err());
        assert_eq!(token_of(&transfer_request("app", "LEZ", "7", "jef", 5).unwrap()), None);
        // The name is the maker's text: cleaned, and a missing one is warned about.
        let program = registry::parse_account(ONE).unwrap();
        add_token(&mut made, Some("Demo\u{202E}DSU"), &program, None);
        assert_eq!(made["token_name"], "Demo DSU");
        assert_eq!(made["token_program"], ONE);
        assert_eq!(made["program_label"]["registry"], false);
        assert!(made["warnings"].to_string().contains("this token program"), "{}", made["warnings"]);
        let label = json!({ "text": "Tokens 0.1 ✓ verified", "kind": "deployer", "verified": true, "stale": false, "upgradeable": false });
        add_token(&mut made, Some("Demo"), &program, Some(&label));
        assert_eq!(made["warnings"], json!([]));
        assert_eq!(made["program_label"]["text"], "Tokens 0.1 ✓ verified");
        add_token(&mut made, None, &program, Some(&label));
        assert!(made["warnings"].to_string().contains("no name"));
        // The app sees what it asked, with the token's name.
        let view = app_view(&made);
        assert_eq!((view["asset"].as_str(), view["asset_kind"].as_str()), (Some(TWO), Some(TOKEN)));
        assert!(view.get("warnings").is_none() && view.get("program_label").is_none());
    }

    #[test]
    fn a_call_says_what_it_can_do_not_what_the_app_claims() {
        let program = registry::parse_account(ONE).unwrap();
        let seed = [9_u8; 32];
        let own = registry::account_text(&registry::pda(&program, &seed));
        let accounts = format!("[\"{TWO}\", {{\"seed\": \"{}\"}}, {{\"account\": \"signer\", \"balance\": true}}]", registry::hex(&seed));
        let made = call_request("app", ONE, &accounts, "0x000a0b", "Just a harmless \u{202E}tip", None, Some(&program), 9).unwrap();
        assert_eq!(made["instruction"], "000a0b");
        assert_eq!(made["instruction_len"], 3);
        assert_eq!(made["app_summary"], "Just a harmless tip");
        assert_eq!(made["program_label"]["registry"], false);
        assert_eq!(made["accounts"][1], json!({ "account": own, "seed": registry::hex(&seed), "balance": false }));
        let effects = made["effects"].to_string();
        assert!(effects.contains("can change the LEZ in the account you choose"), "{effects}");
        assert!(effects.contains(&format!("data on Public/{TWO}")), "{effects}");
        assert!(effects.contains(&format!("own account Public/{own} (made if it is new)")), "{effects}");
        let warnings = made["warnings"].to_string();
        assert!(warnings.contains("Names registry"), "{warnings}");
        assert!(warnings.contains("isn't installed"), "{warnings}");
        // Without the signer's balance, the call can't move its LEZ, and says so.
        let label = json!({ "text": "Tips 1.0 ✓ verified", "kind": "deployer", "verified": true, "stale": false, "upgradeable": false, "extra": "x" });
        let made = call_request("app", TWO, "[]", "01", "", Some(&label), Some(&program), 9).unwrap();
        assert_eq!(made["program_label"]["text"], "Tips 1.0 ✓ verified");
        assert_eq!(made["warnings"], json!([]));
        assert!(made["effects"][0].as_str().unwrap().contains("Tips 1.0"));
        assert!(made["effects"][1].as_str().unwrap().contains("can't move the LEZ"));
        // Unverified, stale and unregistered are each said.
        for (label, says) in [
            (json!({ "text": "x", "kind": "deployer", "verified": false }), "hasn't been verified"),
            (json!({ "text": "x", "kind": "deployer", "verified": false, "stale": true }), "different code"),
            (json!({ "text": "x", "kind": "unregistered", "verified": false }), "isn't in the Program Registry"),
        ] {
            let made = call_request("app", TWO, "", "01", "", Some(&label), None, 9).unwrap();
            assert!(made["warnings"].to_string().contains(says), "{says}");
        }
        // A stored call reads back as it was made.
        let made = call_request("app", ONE, &accounts, "01", "", None, None, 9).unwrap();
        let back = stored_reached(&made).unwrap();
        assert_eq!(back[1].seed, Some(seed));
        assert_eq!((back[2].account.as_str(), back[2].balance), (SIGNER, true));
    }

    /// Names 0.18: a call may read the network clock, another program's account, and only that.
    #[test]
    fn a_call_reads_the_network_clock_and_no_other_program_s_account() {
        let clock = registry::account_text(&CLOCK_ACCOUNT);
        let clock_prog = registry::account_text(&clock_program());
        // The ids the LEZ v0.4.1 clock has (`clock_core`), as the chain names them.
        assert_eq!((clock.as_str(), clock_prog.as_str()), ("4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT", "7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2"));
        let seed = [9_u8; 32];
        let read = format!("{{\"account\": \"{clock}\", \"program\": \"{clock_prog}\"}}");
        let accounts = format!("[{{\"seed\": \"{}\"}}, {{\"account\": \"signer\", \"balance\": true}}, {read}]", registry::hex(&seed));
        let made = call_request("app", ONE, &accounts, "01", "Create a schedule", None, None, 9).unwrap();
        assert_eq!(made["accounts"][2], json!({ "account": clock, "seed": null, "balance": false, "program": clock_prog }));
        let effects: Vec<&str> = made["effects"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
        assert_eq!(effects.last().copied(), Some("Reads the network clock (the time of the last block). It can't change the clock."), "{effects:?}");
        assert!(!made["effects"].to_string().contains(&format!("data on Public/{clock}")), "never as the program's own data");
        // Read back as the clock, with its program; nothing else is taken back as a read.
        let back = stored_reached(&made).unwrap();
        assert!(back[2].reads && !back[2].balance && back[2].seed.is_none());
        let program = registry::parse_account(ONE).unwrap();
        assert_eq!((back[2].program(&program), back[1].program(&program), back[0].program(&program)), (clock_program(), registry::NATIVE_TOKEN, program));
        let mut forged = made.clone();
        forged["accounts"][0]["program"] = json!(clock_prog);
        assert!(stored_reached(&forged).is_err(), "a stored seed entry can't be turned into a read");
        let mut forged = made.clone();
        forged["accounts"][2]["account"] = json!(TWO);
        assert!(stored_reached(&forged).is_err(), "nor another account read under the clock");
        // Anything else of another program is refused, in plain words.
        let native = registry::account_text(&registry::NATIVE_TOKEN);
        for (entry, says) in [
            (format!("{{\"account\": \"{TWO}\", \"program\": \"{clock_prog}\"}}"), "only one account of another program"),
            (format!("{{\"account\": \"{clock}\", \"program\": \"{TWO}\"}}"), "only one account of another program"),
            (format!("{{\"account\": \"signer\", \"program\": \"{clock_prog}\"}}"), "only one account of another program"),
            (format!("{{\"account\": \"{clock}\", \"program\": \"{clock_prog}\", \"balance\": true}}"), "only read"),
            (format!("{{\"account\": \"{clock}\", \"program\": \"{clock_prog}\", \"seed\": \"{}\"}}", "11".repeat(32)), "only read"),
            (format!("{{\"account\": \"{TWO}\", \"program\": \"{native}\"}}"), "balance\": true"),
            (format!("{{\"account\": \"{TWO}\", \"program\": \"{ONE}\"}}"), "ID alone"),
            (format!("{{\"account\": \"{clock}\", \"program\": 5}}"), "program ID"),
        ] {
            let refused = call_request("app", ONE, &format!("[{entry}]"), "01", "", None, None, 9).unwrap_err();
            assert!(refused.contains(says), "{entry}: {refused}");
        }
    }

    #[test]
    fn a_bad_call_is_refused_when_it_is_asked_for() {
        let big = "00".repeat(MAX_INSTRUCTION + 1);
        let many = format!("[{}]", (0..=MAX_CALL_ACCOUNTS).map(|_| format!("\"{TWO}\"")).collect::<Vec<_>>().join(","));
        let private_one = format!("[\"Private/{TWO}\"]");
        let wrong_seed = format!("[{{\"account\": \"{TWO}\", \"seed\": \"{}\"}}]", "01".repeat(32));
        let native = registry::account_text(&registry::NATIVE_TOKEN);
        let cases: Vec<(&str, &str, &str)> = vec![
            ("nope", "[]", "01"),
            (&native, "[]", "01"),
            (ONE, &many, "01"),
            (ONE, "[\"signer\"]", "01"),
            (ONE, "[{\"account\": \"signer\"}]", "01"),
            (ONE, &private_one, "01"),
            (ONE, &wrong_seed, "01"),
            (ONE, "[{\"seed\": \"0102\"}]", "01"),
            (ONE, "[{\"balance\": true}]", "01"),
            (ONE, "{\"signer\": 1}", "01"),
            (ONE, "[]", ""),
            (ONE, "[]", "xyz"),
            (ONE, "[]", &big),
        ];
        for (program, accounts, instruction) in cases {
            assert!(call_request("app", program, accounts, instruction, "", None, None, 1).is_err(), "{program} {accounts} {}", instruction.len());
        }
    }

    #[test]
    fn requests_are_bounded_expire_and_are_forgotten() {
        let mut store = Store::load(None);
        for _ in 0..MAX_PENDING_PER_APP {
            store.add(connect_request("one", "", 0).unwrap(), 0).unwrap();
        }
        assert!(store.add(connect_request("one", "", 0).unwrap(), 0).unwrap_err().contains("waiting"));
        store.add(connect_request("two", "", 0).unwrap(), 0).unwrap();
        // Ten minutes on, they expire; a day later they're gone.
        assert!(store.sweep(PENDING_FOR_MS));
        assert!(store.requests.iter().all(|request| request["state"] == "expired"));
        store.sweep(PENDING_FOR_MS + KEEP_DECIDED_MS + 1);
        assert!(store.requests.is_empty());
        // An app that keeps asking is stopped for the hour.
        let mut store = Store::load(None);
        for at in 0..MAX_PER_HOUR as u64 {
            store.add(connect_request("pest", "", at).unwrap(), at).unwrap();
            store.requests.last_mut().unwrap()["state"] = json!("rejected");
        }
        assert!(store.add(connect_request("pest", "", 99).unwrap(), 99).unwrap_err().contains("last hour"));
        assert!(store.add(connect_request("pest", "", 2 * 60 * 60 * 1000).unwrap(), 2 * 60 * 60 * 1000).is_ok());
    }

    #[test]
    fn grants_are_bounded_and_survive_a_reload() {
        let dir = std::env::temp_dir().join(format!("logos-names-provider-{}-{}", std::process::id(), now_ms()));
        let path = dir.join("provider.json");
        let mut store = Store::load(Some(path.clone()));
        let one = format!("Public/{ONE}");
        let two = format!("Private/{TWO}");
        assert_eq!(store.grant("app", &[one.clone()], 5).unwrap(), vec![one.clone()]);
        assert_eq!(store.grant("app", &[one.clone(), two.clone()], 6).unwrap(), vec![one.clone(), two.clone()]);
        store.add(connect_request("app", "hi", 5).unwrap(), 5).unwrap();
        store.save();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let again = Store::load(Some(path.clone()));
        assert_eq!(again.granted("app"), vec![one.clone(), two]);
        assert_eq!(again.grants["app"]["since"], 5);
        assert_eq!(again.requests.len(), 1);
        // A hand-edited file can't smuggle in a bad app name or account.
        std::fs::write(&path, format!("{{\"grants\": {{\"evil app\": {{\"accounts\": [\"Public/{ONE}\"]}}, \"ok\": {{\"accounts\": [\"{ONE}\", \"Public/{ONE}\"]}}}}, \"requests\": [{{\"id\": \"x\"}}]}}")).unwrap();
        let edited = Store::load(Some(path));
        assert!(edited.grants.get("evil app").is_none());
        assert_eq!(edited.granted("ok"), vec![one]);
        assert!(edited.requests.is_empty());
        assert_eq!(edited.grants.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A relayed call's bytes (a bridge claim's message carries its claim secret) and its
    /// half-signed transaction leave provider.json on every path that ends their use: rejected,
    /// cancelled, expired, failed, past the re-sign window, at the re-sign count, the app
    /// disconnected, and a stale request found after a restart. Read back from the file each time.
    #[test]
    fn a_relayed_call_s_bytes_leave_the_file_when_its_use_ends() {
        use crate::provider_public::{MAX_RESIGNS, RELAYED_CALL, RESIGN_WINDOW_MS};
        let dir = std::env::temp_dir().join(format!("provider-scrub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("provider.json");
        let now = now_ms();
        let secret = "5ec2e7".repeat(10);
        let request = |id: &str, state: &str, decided: u64, resigns: u64| {
            json!({ "id": id, "app": "lez_bridge", "kind": RELAYED_CALL, "state": state, "created": now, "expires": now + PENDING_FOR_MS,
                    "decided": decided, "resigns": resigns, "message": secret, "transaction": format!("{secret}aa"), "account": format!("Public/{ONE}") })
        };
        let file = || std::fs::read_to_string(&path).unwrap();
        let kept = |id: &str| -> bool {
            let saved: Value = serde_json::from_str(&file()).unwrap();
            saved["requests"].as_array().unwrap().iter().any(|r| r["id"] == id && r.get("message").is_some())
        };
        let mut store = Store::load(Some(path.clone()));
        store.grants.insert("lez_bridge".into(), json!({ "accounts": [format!("Public/{ONE}")], "since": 1 }));
        for (id, state, decided, resigns) in [
            ("pending", "pending", 0, 0),
            ("signed", "done", now, 0),
            ("rejected", "rejected", now, 0),
            ("cancelled", "cancelled", now, 0),
            ("failed", "failed", now, 0),
            ("old", "done", now - RESIGN_WINDOW_MS - 1, 0),
            ("spent", "done", now, MAX_RESIGNS),
        ] {
            store.requests.push(request(id, state, decided, resigns));
        }
        store.save();
        assert!(kept("pending") && kept("signed"), "{}", file());
        for gone in ["rejected", "cancelled", "failed", "old", "spent"] {
            assert!(!kept(gone), "{gone}: {}", file());
        }
        assert_eq!(file().matches(&secret).count(), 4, "only the two live ones keep a message and a transaction");
        // Expiry: the pending one, past its time.
        store.sweep(now + PENDING_FOR_MS + 1);
        store.save();
        assert!(!kept("pending"), "expired");
        // The app disconnected: the signed one can't be signed again, a pending one can't be
        // approved.
        store.requests.push(request("pending2", "pending", 0, 0));
        store.save();
        assert!(kept("pending2"));
        store.revoke("lez_bridge");
        store.save();
        assert!(!kept("signed") && !kept("pending2"), "revoked");
        // A restart finds a stale request written by an older run: its bytes go at load.
        std::fs::write(&path, json!({ "requests": [request("stale", "done", now - RESIGN_WINDOW_MS - 1, 0)], "grants": {} }).to_string()).unwrap();
        Store::load(Some(path.clone())).save();
        assert!(!kept("stale") && !file().contains(&secret), "{}", file());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sent_request_is_open_and_survives_sweep_with_tx_hash() {
        let now = now_ms();
        let mut store = Store::load(None);
        let req = json!({
            "id": "sent-1",
            "app": "vesting_ui",
            "kind": CALL,
            "state": "sent",
            "tx": "deadbeef01",
            "program": ONE,
            "created": now,
            "expires": now + PENDING_FOR_MS,
            "decided": now,
            "account": format!("Public/{ONE}"),
        });
        assert!(!decided(&req), "sent requests stay open until the chain confirms them");
        store.requests.push(req);
        store.sweep(now + KEEP_DECIDED_MS + 1000);
        let mut settled_late = store.get("sent-1").expect("sent request is not swept as decided").clone();
        settled_late["id"] = json!("late-1");
        settled_late["state"] = json!("done");
        settled_late["finished"] = json!(now + KEEP_DECIDED_MS);
        store.requests.push(settled_late);
        store.sweep(now + KEEP_DECIDED_MS + 1000);
        assert!(store.get("late-1").is_some(), "kept a day from its end");
        store.sweep(now + 2 * KEEP_DECIDED_MS + 1000);
        assert!(store.get("late-1").is_none());
        // Over the cap only ended ones go, when it is read again too.
        let dir = std::env::temp_dir().join(format!("names-provider-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let of = |id: String, state: &str| json!({ "id": id, "app": "vesting_ui", "kind": CALL, "state": state, "created": now, "expires": now, "decided": now });
        let mut many: Vec<Value> = (0..MAX_KEPT + 5).map(|i| of(format!("done-{i}"), "done")).collect();
        many.push(of("newest".into(), "sent"));
        std::fs::write(dir.join("provider.json"), json!({ "requests": many }).to_string()).unwrap();
        let read = Store::load(Some(dir.join("provider.json")));
        assert_eq!(read.requests.len(), MAX_KEPT);
        assert!(read.get("newest").is_some() && read.get("done-0").is_none());
        let _ = std::fs::remove_dir_all(dir);
        let kept = store.get("sent-1").expect("sent request is not swept as decided");
        let view = app_view(kept);
        assert_eq!(view["state"], "sent");
        assert_eq!(view["tx"], "deadbeef01");
        assert!(view["error"].is_null());
        assert!(view.get("error_code").is_none(), "error_code is omitted unless present");
    }

    #[test]
    fn app_view_exposes_non_revealing_error_code_when_present() {
        let now = now_ms();
        let req = json!({
            "id": "fee-short-1",
            "app": "vesting_ui",
            "kind": CALL,
            "state": "failed",
            "program": ONE,
            "created": now,
            "expires": now + PENDING_FOR_MS,
            "decided": now,
            "account": format!("Public/{ONE}"),
            "error": "the wallet couldn't send it",
            "error_code": "fee_reserve",
            "problem": format!("Public/{ONE} holds 1022660; about 2034297 is held for the fee while this runs"),
        });
        let view = app_view(&req);
        assert_eq!(view["state"], "failed");
        assert_eq!(view["error"], "the wallet couldn't send it");
        assert_eq!(view["error_code"], "fee_reserve");
        assert!(view.get("problem").is_none());
        assert!(!view.to_string().contains("1022660"), "balances must never leak in app_view");
    }

    /// The network's canonical token program and a VESTTEST definition, as on the LEZ v0.4.1 testnet.
    const TOKEN_PROGRAM: &str = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y";
    const LEGACY_TOKEN_PROGRAM: &str = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
    const DEF: &str = "A8gixPChaXwPbMSoC1Pt54pP53Kk3KiXcJacfELubVzm";

    /// Names 0.21 (`call_reaches_tokens`): a call reaches accounts of the network's token program,
    /// in one shape (Vest's token create), and still no other program's but the clock's.
    #[test]
    fn a_call_reaches_the_network_s_token_program_and_no_other() {
        let token = registry::parse_account(TOKEN_PROGRAM).unwrap();
        let program = registry::parse_account(ONE).unwrap();
        let seed = [9_u8; 32];
        let own = registry::account_text(&registry::pda(&program, &seed));
        let clock = registry::account_text(&CLOCK_ACCOUNT);
        let clock_prog = registry::account_text(&clock_program());
        let accounts = json!([
            { "account": "signer", "program": TOKEN_PROGRAM },
            { "account": DEF, "program": TOKEN_PROGRAM },
            { "account": own, "seed": registry::hex(&seed) },
            { "account": own, "seed": registry::hex(&seed), "program": TOKEN_PROGRAM },
            { "account": clock, "program": clock_prog },
        ])
        .to_string();
        let made = call_request_with("vesting_ui", ONE, &accounts, "01", "Create a schedule", None, None, Some(&token), 9).unwrap();
        assert_eq!((made["token_program"].as_str(), made["reaches_tokens"].as_bool()), (Some(TOKEN_PROGRAM), Some(true)));
        assert_eq!(made["accounts"][0], json!({ "account": "signer", "seed": null, "balance": false, "program": TOKEN_PROGRAM }));
        assert_eq!(made["accounts"][1], json!({ "account": DEF, "seed": null, "balance": false, "program": TOKEN_PROGRAM }));
        assert_eq!(made["accounts"][3], json!({ "account": own, "seed": registry::hex(&seed), "balance": false, "program": TOKEN_PROGRAM }));
        let effects = made["effects"].to_string();
        assert!(effects.contains("may move the tokens the account you choose holds"), "{effects}");
        assert!(effects.contains("can't move the LEZ in the account you choose"), "a token holding is not its LEZ: {effects}");
        assert!(effects.contains(&format!("own token holding Public/{own}")), "{effects}");
        assert!(effects.contains(&format!("token program's state on Public/{DEF}")), "{effects}");
        // Read back as made: the chosen account's holding, the definition, the program's own holding.
        let back = stored_reached(&made).unwrap();
        assert_eq!((back[0].account.as_str(), back[0].token, back[0].program(&program)), (SIGNER, Some(token), token));
        assert_eq!((back[1].token, back[1].seed, back[1].program(&program)), (Some(token), None, token));
        assert_eq!((back[2].token, back[2].program(&program)), (None, program));
        assert_eq!((back[3].token, back[3].seed, back[3].program(&program)), (Some(token), Some(seed), token));
        assert!(back[4].reads && back[4].token.is_none());
        // A seed alone is the calling program's own account.
        let by_seed = call_request_with("app", ONE, &json!([{ "seed": registry::hex(&seed), "program": TOKEN_PROGRAM }]).to_string(), "01", "", None, None, Some(&token), 9).unwrap();
        assert_eq!(by_seed["accounts"][0]["account"], own);
        // A stored entry can't be moved to another program or account, nor given a seed.
        let forges: [fn(&mut Value); 5] = [
            |made: &mut Value| made["accounts"][1]["program"] = json!(TWO),
            |made: &mut Value| made["accounts"][3]["account"] = json!(TWO),
            |made: &mut Value| made["token_program"] = json!(TWO),
            |made: &mut Value| made["accounts"][0]["seed"] = json!("09".repeat(32)),
            |made: &mut Value| made["accounts"][1]["balance"] = json!(true),
        ];
        for forge in forges {
            let mut forged = made.clone();
            forge(&mut forged);
            assert!(stored_reached(&forged).is_err(), "{forged}");
        }
        // Not given the token program (another chain, a profile without one): refused as before.
        let refused = call_request_with("app", ONE, &accounts, "01", "", None, None, None, 9).unwrap_err();
        assert!(refused.starts_with("a call reads only one account of another program: the network clock"), "{refused}");
        // Any other program's account stays refused, with the same words.
        let other = registry::account_text(&[7_u8; 32]);
        for entry in [json!({ "account": "signer", "program": other }), json!({ "account": DEF, "program": other })] {
            let refused = call_request_with("app", ONE, &json!([entry]).to_string(), "01", "", None, None, Some(&token), 9).unwrap_err();
            assert!(refused.starts_with("a call reads only one account of another program: the network clock"), "{refused}");
        }
        // Token accounts in other forms are refused, in plain words.
        for (entry, says) in [
            (json!({ "account": "signer", "program": TOKEN_PROGRAM, "balance": true }), "reached for its tokens"),
            (json!({ "account": "signer", "program": TOKEN_PROGRAM, "seed": registry::hex(&seed) }), "a seed names one of the calling program's own accounts"),
            (json!({ "account": TWO, "program": TOKEN_PROGRAM, "seed": registry::hex(&seed) }), "not the calling program's account for that seed"),
            (json!({ "account": format!("Private/{TWO}"), "program": TOKEN_PROGRAM }), "public accounts only"),
            (json!({ "program": TOKEN_PROGRAM }), "needs \"account\" or \"seed\""),
            (json!({ "account": TWO, "program": TOKEN_PROGRAM, "seed": 5 }), "32 bytes of hex"),
        ] {
            let refused = call_request_with("app", ONE, &json!([entry]).to_string(), "01", "", None, None, Some(&token), 9).unwrap_err();
            assert!(refused.contains(says), "{entry}: {refused}");
        }
    }

    /// Names 0.21: the token program is a call's root only to set up the chosen account's empty
    /// holding of a token (`InitializeHolding`), reaching only that token's definition.
    #[test]
    fn the_token_program_is_a_root_only_to_set_up_a_holding() {
        let token = registry::parse_account(TOKEN_PROGRAM).unwrap();
        let definition = registry::parse_account(DEF).unwrap();
        let setup = format!("01{}", registry::hex(&definition));
        assert_eq!(holding_setup_of(&registry::unhex(&setup).unwrap()), Some(definition));
        for accounts in [format!("[\"{DEF}\"]"), format!("[\"Public/{DEF}\"]"), format!("[{{\"account\": \"{DEF}\"}}]")] {
            let made = call_request_with("vesting_ui", TOKEN_PROGRAM, &accounts, &setup, "Set up VESTTEST", None, None, Some(&token), 9).unwrap();
            assert_eq!((made["program"].as_str(), made["token_setup"].as_str(), made["token_program"].as_str()), (Some(TOKEN_PROGRAM), Some(DEF), Some(TOKEN_PROGRAM)));
            assert_eq!(made["reaches_tokens"], true);
            assert_eq!(made["accounts"], json!([{ "account": DEF, "seed": null, "balance": false }]));
            assert!(made["effects"][0].as_str().unwrap().starts_with("Sets up an empty holding of token"), "{}", made["effects"]);
            let back = stored_reached(&made).unwrap();
            assert_eq!((back.len(), back[0].program(&token), back[0].token), (1, token, None));
        }
        // Anything else sent to the token program is refused: as the root it could move tokens.
        let transfer = format!("02{}{}", registry::hex(&registry::parse_account(TWO).unwrap()), "00".repeat(16));
        let refused = call_request_with("app", TOKEN_PROGRAM, &format!("[\"{TWO}\"]"), &transfer, "", None, None, Some(&token), 9).unwrap_err();
        assert_eq!(refused, TOKEN_ROOT_REFUSED);
        for (accounts, instruction) in [
            ("[]".to_owned(), setup.clone()),
            (format!("[\"{TWO}\"]"), setup.clone()),
            (format!("[\"{DEF}\", \"{TWO}\"]"), setup.clone()),
            (format!("[{{\"account\": \"{DEF}\", \"seed\": \"{}\"}}]", "09".repeat(32)), setup.clone()),
            (format!("[{{\"account\": \"signer\", \"program\": \"{TOKEN_PROGRAM}\"}}]"), setup.clone()),
            (format!("[\"{DEF}\"]"), format!("{setup}00")),
            (format!("[\"{DEF}\"]"), format!("01{}", registry::hex(&token))),
        ] {
            assert!(call_request_with("app", TOKEN_PROGRAM, &accounts, &instruction, "", None, None, Some(&token), 9).is_err(), "{accounts} {instruction}");
        }
    }

    /// Names 0.21.2: the Names app's own set-up and funding requests: the set-up is exactly the
    /// checked holding set-up, pinned to the account picked, with plain words and no Program
    /// Registry noise; the funding pays the new account by its initial key.
    #[test]
    fn the_names_app_s_own_token_requests_are_pinned_and_plain() {
        let token = registry::parse_account(TOKEN_PROGRAM).unwrap();
        let definition = registry::parse_account(DEF).unwrap();
        let account = format!("Public/{TWO}");
        let setup = own_token_setup_request("names_ui", &token, &definition, "VESTTEST", &account, 9).unwrap();
        assert_eq!((setup["kind"].as_str(), setup["app"].as_str(), setup["own"].as_str()), (Some(CALL), Some("names_ui"), Some(OWN_TOKEN_SETUP)));
        assert_eq!((setup["account"].as_str(), setup["token_setup"].as_str(), setup["title"].as_str()), (Some(account.as_str()), Some(DEF), Some("Set up to receive VESTTEST")));
        assert_eq!(holding_setup_of(&registry::unhex(setup["instruction"].as_str().unwrap()).unwrap()), Some(definition));
        assert_eq!(setup["warnings"], json!([]));
        assert!(setup["effects"][1].as_str().unwrap().contains("can't be undone"));
        assert!(!setup.to_string().to_lowercase().contains("initialize"), "never 'initialize' in what the sheet shows: {setup}");
        assert_eq!(own_pinned(&setup, "names_ui"), Some(account.as_str()));
        assert_eq!(own_pinned(&setup, "vesting_ui"), None);
        assert!(own_token_setup_request("names_ui", &token, &definition, "", &format!("Private/{TWO}"), 9).is_err());
        assert!(own_token_setup_request("names_ui", &token, &definition, "", &format!("Public/{DEF}"), 9).is_err());
        // Read back as the module sends it: the token program as root, the definition its one account.
        let reached = stored_reached(&setup).unwrap();
        assert_eq!((reached.len(), reached[0].account.as_str(), reached[0].token), (1, DEF, None));
        let key = format!("00{}", "ab".repeat(32));
        let fund = own_token_fund_request("names_ui", &account, &key, &format!("Public/{ONE}"), 2_500, &definition, "VESTTEST", 9).unwrap();
        assert_eq!((fund["kind"].as_str(), fund["own"].as_str(), fund["account"].as_str()), (Some(TRANSFER), Some(OWN_TOKEN_FUND), Some(account.as_str())));
        assert_eq!((fund["amount"].as_str(), fund["asset_kind"].as_str(), fund["destination"].as_str()), (Some("2500"), Some(NATIVE), Some(key.as_str())));
        assert_eq!(fund["title"], "Send 2,500 LEZ to your new account for VESTTEST");
        assert!(own_token_fund_request("names_ui", &account, &key, "x", 0, &definition, "", 9).is_err());
    }

    /// Names 0.21: the sheet says every token change the trial run shows, in plain words, which
    /// side is the person's, and how much their holding may lose when it is sent.
    #[test]
    fn the_sheet_says_what_the_trial_run_moves() {
        let token = registry::parse_account(TOKEN_PROGRAM).unwrap();
        let program = registry::parse_account(ONE).unwrap();
        let seed = [9_u8; 32];
        let own = registry::account_text(&registry::pda(&program, &seed));
        let label = json!({ "text": "Vest", "kind": "deployer", "verified": true, "stale": false, "upgradeable": false });
        let accounts = json!([
            { "account": "signer", "program": TOKEN_PROGRAM },
            { "account": DEF, "program": TOKEN_PROGRAM },
            { "account": own, "seed": registry::hex(&seed) },
            { "account": own, "seed": registry::hex(&seed), "program": TOKEN_PROGRAM },
        ])
        .to_string();
        let made = call_request_with("vesting_ui", ONE, &accounts, "01", "", Some(&label), None, Some(&token), 9).unwrap();
        let signer = format!("Public/{TWO}");
        let trial = |changes: Value, later: Value, unreadable: Value| {
            json!({ "about": "5", "at_most": "9", "simulated": true, "tokens": { "token_program": TOKEN_PROGRAM, "changes": changes, "later": later, "unreadable": unreadable } })
        };
        // A token create: the person's holding pays, the schedule's new holding receives.
        let create = trial(
            json!([
                { "account": TWO, "definition": DEF, "name": "VESTTEST", "before": "32581543", "after": "31581543" },
                { "account": own, "definition": DEF, "name": "VESTTEST", "before": "0", "after": "1000000", "new": true },
            ]),
            json!([]),
            json!([]),
        );
        let shown = token_trial(&made, &signer, Some(&create), None);
        assert_eq!((shown["state"].as_str(), shown["ok"].as_bool(), shown["signer"].as_str()), (Some("ready"), Some(true), Some(signer.as_str())));
        assert_eq!(
            shown["lines"],
            json!([
                "Your VESTTEST: 32,581,543 → 31,581,543",
                format!("Vest's own account {} receives 1,000,000 VESTTEST (a new holding).", short(&own)),
                format!("VESTTEST is token {} of the network's token program.", short(DEF)),
            ])
        );
        assert_eq!(shown["limits"], json!([{ "account": TWO, "most": "1000000" }]));
        // Never fewer lines than the trial shows: one per change, a credit for later too.
        let busy = trial(
            json!([
                { "account": TWO, "definition": DEF, "name": null, "before": "10", "after": "4" },
                { "account": ONE, "definition": DEF, "name": null, "before": "7", "after": "1" },
                { "account": DEF, "definition": DEF, "name": null, "before": "100", "after": "94", "kind": "definition" },
            ]),
            json!([{ "account": own, "definition": DEF, "name": null, "amount": "6" }]),
            json!([]),
        );
        let shown = token_trial(&made, &signer, Some(&busy), None);
        let lines: Vec<&str> = shown["lines"].as_array().unwrap().iter().map(|line| line.as_str().unwrap()).collect();
        let tok = format!("token {}", short(DEF));
        assert_eq!(
            lines,
            [
                format!("Your {tok}: 10 → 4"),
                format!("Public/{} pays 6 {tok}.", short(ONE)),
                format!("The {tok} supply changes: 100 → 94."),
                format!("Vest's own account {} receives 6 {tok} later, once that account takes it in.", short(&own)),
            ]
        );
        assert_eq!(shown["limits"][0]["most"], "6");
        // A claim: the person's holding only receives, so nothing may be taken from it.
        let claim = trial(json!([{ "account": TWO, "definition": DEF, "name": "VESTTEST", "before": "5", "after": "105" }]), json!([]), json!([]));
        let shown = token_trial(&made, &signer, Some(&claim), None);
        assert_eq!((shown["lines"][0].as_str(), shown["limits"][0]["most"].as_str()), (Some("Your VESTTEST: 5 → 105"), Some("0")));
        assert_eq!(shown["moves"], json!([{ "token": "VESTTEST", "definition": DEF, "change": "+100", "about": false }]));
        // The same claim by a call that reads the network clock (vesting accrues by the second):
        // its amounts are "about" (Names 0.21.2, round 8 C7), and the History's move says so too.
        let timed_accounts = json!([
            { "account": "signer", "program": TOKEN_PROGRAM },
            { "account": registry::account_text(&CLOCK_ACCOUNT), "program": registry::account_text(&clock_program()) },
        ])
        .to_string();
        let timed = call_request_with("vesting_ui", ONE, &timed_accounts, "01", "", Some(&label), None, Some(&token), 9).unwrap();
        let shown = token_trial(&timed, &signer, Some(&claim), None);
        assert_eq!(shown["lines"][0], "Your VESTTEST: 5 → about 105");
        assert!(shown["lines"].as_array().unwrap().iter().any(|line| line.as_str().unwrap_or_default().contains("network clock")), "{shown}");
        assert_eq!(shown["moves"][0]["about"], true);
        // A holding set-up on the chosen account.
        let setup = trial(json!([{ "account": TWO, "definition": DEF, "name": "VESTTEST", "before": "0", "after": "0", "new": true }]), json!([]), json!([]));
        assert_eq!(token_trial(&made, &signer, Some(&setup), None)["lines"][0], format!("Set up a VESTTEST holding on Public/{}.", short(TWO)));
        // Nothing moved is said, not left blank.
        assert_eq!(token_trial(&made, &signer, Some(&trial(json!([]), json!([]), json!([]))), None)["lines"][0], "The trial run moves no tokens.");
        // Every trial that doesn't show what moves keeps Approve dim, with its reason.
        let failed = |trial: Option<&Value>, error: Option<&str>| {
            let shown = token_trial(&made, &signer, trial, error);
            assert_eq!((shown["ok"].as_bool(), shown["lines"].as_array().map(Vec::len), shown["limits"].as_array().map(Vec::len)), (Some(false), Some(0), Some(0)), "{shown}");
            (shown["state"].as_str().unwrap_or_default().to_owned(), shown["why"].as_str().unwrap_or_default().to_owned())
        };
        assert_eq!(failed(None, None).0, "trying");
        assert_eq!(failed(Some(&json!({ "estimating": true })), None).0, "trying");
        let (state, why) = failed(Some(&json!({ "simulated": true, "revert": "refused: recipient has no token holding; initialize it first" })), None);
        assert_eq!(state, "failed");
        assert!(why.contains("fails, so it can't be sent") && why.contains("recipient has no token holding"), "{why}");
        assert!(failed(None, Some("the names CLI took too long")).1.contains("couldn't try this call"));
        // A bare tool (no trial) and one older than 0.21 (no token report) both offer the
        // proving tool's download (round 6, R6-1); no other failure does.
        for old_tool in [json!({ "about": "5", "at_most": "9", "simulated": false }), json!({ "about": "5", "at_most": "9", "simulated": true })] {
            assert_eq!(failed(Some(&old_tool), None).1, TOKEN_TRIAL_NEEDS_PROVER);
            let shown = token_trial(&made, &signer, Some(&old_tool), None);
            assert_eq!((shown["state"].as_str(), shown["needs_prover"].as_bool()), (Some("failed"), Some(true)), "{shown}");
        }
        assert!(!TOKEN_TRIAL_NEEDS_PROVER.contains("look again"));
        assert_ne!(token_trial(&made, &signer, None, Some("the names CLI took too long"))["needs_prover"], true);
        assert_ne!(token_trial(&made, &signer, Some(&json!({ "simulated": true, "revert": "no" })), None)["needs_prover"], true);
        assert!(failed(Some(&json!({ "simulated": true, "tokens": { "error": "replay failed" } })), None).1.contains("replay failed"));
        assert!(failed(Some(&json!({ "simulated": true, "tokens": { "token_program": TWO, "changes": [] } })), None).1.contains("another token program"));
        assert!(failed(Some(&trial(json!([]), json!([]), json!([own.clone()]))), None).1.contains("can't read"));
        assert!(failed(Some(&trial(json!([{ "account": TWO, "definition": DEF, "before": "x", "after": "1" }]), json!([]), json!([]))), None).1.contains("can't read"));
        assert!(failed(Some(&trial(json!([{ "account": TWO, "definition": DEF, "before": "1", "after": "1", "kind": "nft" }]), json!([]), json!([]))), None).1.contains("can't read"));
    }

    /// Names 0.22: the network's older token programs (`programs.legacy_tokens`, here DtFUN7, the
    /// built-in profile's) are reached like the current one, so Vest's old deployment can still
    /// claim and cancel; but never as a root, never for a holding set-up, never two in one call,
    /// and only where the wallet offers the current one.
    #[test]
    fn older_token_programs_are_reached_but_make_nothing_new() {
        let current = registry::parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let legacy = registry::parse_account("DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD").unwrap();
        assert_eq!(profile_token_program(), Some(current));
        assert_eq!(profile_legacy_token_programs(), vec![legacy]);
        assert_eq!(reachable_token_programs(Some(&current)), vec![current, legacy]);
        assert!(reachable_token_programs(None).is_empty(), "off the profile's chain: none");
        let old = registry::account_text(&legacy);
        // A claim on the old Vest: its holding and the chosen account's, both of the old program.
        let accounts = json!([{ "account": "signer", "program": old }, { "account": DEF, "program": old }]).to_string();
        let made = call_request_with("vesting_ui", ONE, &accounts, "01", "Claim", None, None, Some(&current), 9).unwrap();
        assert_eq!((made["token_program"].as_str(), made["reaches_tokens"].as_bool()), (Some(old.as_str()), Some(true)));
        let back = stored_reached(&made).unwrap();
        assert_eq!((back[0].token, back[1].token), (Some(legacy), Some(legacy)));
        // Two token programs in one call: refused.
        let both = json!([{ "account": "signer", "program": old }, { "account": DEF, "program": registry::account_text(&current) }]).to_string();
        assert!(call_request_with("vesting_ui", ONE, &both, "01", "", None, None, Some(&current), 9).unwrap_err().contains("one token program at most"));
        // The old program as a root, even for a holding set-up: refused.
        let setup = format!("01{}", registry::hex(&registry::parse_account(DEF).unwrap()));
        let root = call_request_with("vesting_ui", &old, &json!([DEF]).to_string(), &setup, "", None, None, Some(&current), 9).unwrap_err();
        assert!(root.contains("older token programs"), "{root}");
        // Off the profile's chain (no current program offered): the old one isn't reached either.
        let off = call_request_with("vesting_ui", ONE, &accounts, "01", "", None, None, None, 9).unwrap_err();
        assert!(off.starts_with("a call reads only one account of another program"), "{off}");
    }

    /// Names 0.22: when a call reaches an older token program, every token line `token_trial`
    /// makes for the approval sheet names it (with `short()`), so the person sees it is not the
    /// network's current token program.
    #[test]
    fn older_token_program_is_named_on_every_sheet_line() {
        let current = registry::parse_account(TOKEN_PROGRAM).unwrap();
        let program = registry::parse_account(ONE).unwrap();
        let seed = [9_u8; 32];
        let own = registry::account_text(&registry::pda(&program, &seed));
        let label = json!({ "text": "Vest", "kind": "deployer", "verified": true, "stale": false, "upgradeable": false });
        let accounts = json!([
            { "account": "signer", "program": LEGACY_TOKEN_PROGRAM },
            { "account": DEF, "program": LEGACY_TOKEN_PROGRAM },
            { "account": own, "seed": registry::hex(&seed), "program": LEGACY_TOKEN_PROGRAM },
        ])
        .to_string();
        let made = call_request_with("vesting_ui", ONE, &accounts, "01", "Cancel", Some(&label), None, Some(&current), 9).unwrap();
        let signer = format!("Public/{TWO}");
        let tag = format!("(older token program {})", short(LEGACY_TOKEN_PROGRAM));
        let trial = json!({
            "about": "5",
            "at_most": "9",
            "simulated": true,
            "tokens": {
                "token_program": LEGACY_TOKEN_PROGRAM,
                "changes": [
                    { "account": TWO, "definition": DEF, "name": "VESTTEST", "before": "10", "after": "5" },
                    { "account": own, "definition": DEF, "name": "VESTTEST", "before": "0", "after": "5", "new": true },
                    { "account": DEF, "definition": DEF, "name": null, "before": "100", "after": "95", "kind": "definition" },
                ],
                "later": [
                    { "account": TWO, "definition": DEF, "name": "VESTTEST", "amount": "2" },
                ],
                "unreadable": [],
            }
        });
        let shown = token_trial(&made, &signer, Some(&trial), None);
        assert_eq!(shown["ok"], true);
        assert_eq!(
            shown["lines"],
            json!([
                format!("Your VESTTEST {tag}: 10 → 5"),
                format!("Vest's own account {} receives 5 VESTTEST {tag} (a new holding).", short(&own)),
                format!("The token {} {tag} supply changes: 100 → 95.", short(DEF)),
                format!("You receive 2 VESTTEST {tag} later, once your account takes it in."),
                format!("VESTTEST is token {} of older token program {}.", short(DEF), short(LEGACY_TOKEN_PROGRAM)),
            ])
        );
        assert_eq!(shown["limits"], json!([{ "account": TWO, "most": "5" }]));
    }

    /// Names 0.22 review: an asset may name its token program (`<program>/<definition>`), but a
    /// definition written with its privacy prefix (`Public/<id>`, `Private/<id>`, any case) is
    /// still just a definition.
    #[test]
    fn a_prefixed_definition_is_not_a_token_program() {
        let legacy = "DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD";
        for text in [format!("Public/{DEF}"), format!("public/{DEF}"), format!("Private/{DEF}"), format!(" PRIVATE/{DEF}"), DEF.to_owned()] {
            assert_eq!(transfer_asset_program(&text).unwrap(), (None, text.as_str()), "{text}");
        }
        let named = format!("{legacy}/{DEF}");
        let (program, rest) = transfer_asset_program(&named).unwrap();
        assert_eq!((program, rest), (Some(registry::parse_account(legacy).unwrap()), DEF));
        assert!(transfer_asset_program(&format!("nope/{DEF}")).unwrap_err().contains("is not"));
    }

    #[test]
    fn capabilities_advertises_v1_frozen_kinds_and_omits_removed_chunk_kinds() {
        let cap = capabilities();
        assert_eq!(cap["api"], API_VERSION);
        let kinds: Vec<&str> = cap["kinds"]
            .as_array()
            .expect("kinds array")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for required in [
            CONNECT,
            TRANSFER,
            CALL,
            CALLS,
            SET_TEXT,
            PRIVATE_CALL,
            crate::provider_public::RELAYED_CALL,
            crate::provider_public::PROGRAMS,
            SECRET,
            TOKEN_SOURCE,
            INSCRIBE,
            "nft_list",
            "nft_transfers",
            "nft_transfer",
            "membership_proof",
        ] {
            assert!(kinds.contains(&required), "missing kind {required} in {kinds:?}");
            let fields = cap["fields"][required].as_array().unwrap_or_else(|| panic!("missing fields for {required}"));
            assert!(!fields.is_empty(), "empty fields for {required}");
        }
        for removed in ["store_file", "store_folder", "point_name"] {
            assert!(!kinds.contains(&removed), "removed kind {removed} must not be advertised");
            assert!(cap["fields"][removed].is_null(), "removed kind {removed} must not have fields");
        }
        assert_eq!(cap["fields"][CALLS], json!(["calls", "summary", "prefer", "label", "tx_refs", "then"]));
        assert_eq!((&cap["set_text_without_access"], &cap["set_text_main_name"]), (&json!(true), &json!(true)));
        assert_eq!(cap["fields"][SET_TEXT], json!(["name", "key", "value", "summary", "clear_keys", "register_if_free", "term"]));
    }

    #[test]
    fn set_text_validation_options_request_and_cli_args() {
        assert_eq!(validate_text_key(" cid ").unwrap(), "cid");
        assert!(validate_text_key("").is_err());
        assert!(validate_text_key(&"a".repeat(MAX_TEXT_KEY + 1)).is_err());
        assert!(validate_text_key("bad key").is_err());
        assert!(validate_text_key("bad=key").is_err());

        assert_eq!(validate_text_value(" z123 ").unwrap(), "z123");
        assert_eq!(validate_text_value("").unwrap(), "");
        assert!(validate_text_value(&"x".repeat(MAX_TEXT_VALUE + 1)).is_err());
        assert!(validate_text_value("line\nbreak").is_err());

        assert_eq!(
            parse_set_text_options("").unwrap(),
            SetTextOptions { clear_keys: vec![], register_if_free: false, term: "1y".to_owned() }
        );
        assert_eq!(
            parse_set_text_options(r#"{"clear_keys":["chunk","chunk","old"],"register_if_free":true,"term":"5y"}"#).unwrap(),
            SetTextOptions { clear_keys: vec!["chunk".to_owned(), "old".to_owned()], register_if_free: true, term: "5y".to_owned() }
        );
        assert!(parse_set_text_options(r#"{"unknown":1}"#).is_err());
        assert!(parse_set_text_options(r#"{"term":"2y"}"#).is_err());
        assert!(parse_set_text_options(r#"{"register_if_free":"yes"}"#).is_err());
        assert!(parse_set_text_options(r#"{"clear_keys":["a","b","c","d","e"]}"#).is_err());

        let req = set_text_request(
            "chunktech",
            "mycat",
            "cid",
            "zTestCid",
            "Point mycat.lez at file",
            &["chunk".to_owned()],
            &format!("Public/{TWO}"),
            true,
            "1y",
            10_000_000,
            "fee",
            500,
        )
        .unwrap();
        assert_eq!(req["kind"], SET_TEXT);
        assert_eq!(req["action"], "register_and_set");
        assert_eq!(req["steps_total"], 2);
        assert_eq!(req["display"], format!("mycat{}", registry::NAME_SUFFIX));
        let view = app_view(&req);
        assert_eq!(view["kind"], SET_TEXT);
        assert_eq!(view["name"], "mycat");
        assert_eq!(view["key"], "cid");
        assert_eq!(view["value"], "zTestCid");
        assert_eq!(view["clear_keys"], json!(["chunk"]));
        assert_eq!(view["steps_total"], 2);

        assert_eq!(
            set_text_cli_args("mycat", "cid", "zTestCid", &[]),
            vec!["set-text", "--", "mycat", "cid", "zTestCid"]
        );
        assert_eq!(
            set_text_cli_args("mycat", "cid", "zTestCid", &["chunk".to_owned(), "cid".to_owned()]),
            vec!["profile", "--set=cid=zTestCid", "--clear=chunk", "--", "mycat"]
        );
        assert_eq!(
            set_text_cli_args("mycat", "cid", "", &[]),
            vec!["profile", "--clear=cid", "--", "mycat"]
        );
        assert_eq!(parse_reveal_ready_at("committed\nreveal-ready-at 1792000123456\ndone\n"), Some(1792000123456));
        assert_eq!(parse_reveal_ready_at("no timestamp here"), None);
    }

    #[test]
    fn own_wrap_and_unwrap_sheets_and_lookalike_warnings() {
        let wlez = [0x11; 32];
        let token_prog = [0x33; 32];
        let alice = [0x44; 32];
        let bob = [0x55; 32];
        let pdas = crate::swap::wlez_pdas(&wlez);

        let wrap = own_wrap_request("names_ui", &wlez, &token_prog, "wLEZ", &alice, &bob, 5, true, 100).unwrap();
        assert_eq!(wrap["own"], OWN_WRAP);
        assert_eq!(wrap["title"], "Wrap 5 LEZ into 5 wLEZ");
        assert_eq!(wrap["program_label"]["text"], "wLEZ wrapper");
        assert_eq!(wrap["program_label"]["profile"], true);
        assert_eq!(wrap["program_label"]["kind"], "wrapped_native");
        assert_eq!(wrap["reaches_tokens"], true);
        assert_eq!(wrap["initialize_holding"], true);
        assert_eq!(wrap["instruction_len"], 81);
        assert!(wrap["effects"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("5 LEZ leaves")));
        assert!(wrap["effects"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("Creates your wLEZ account") && l.as_str().unwrap().contains("mints 5 wLEZ")));

        let unwrap = own_unwrap_request("names_ui", &wlez, &token_prog, "wLEZ", &bob, &alice, &alice, 5, false, 100).unwrap();
        assert_eq!(unwrap["own"], OWN_UNWRAP);
        assert_eq!(unwrap["title"], "Unwrap 5 wLEZ into 5 LEZ");
        assert_eq!(unwrap["program_label"]["text"], "wLEZ wrapper");
        assert_eq!(unwrap["reaches_tokens"], true);
        assert_eq!(unwrap["fee_payer"], account_written(false, &alice));
        assert!(unwrap["effects"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("5 wLEZ is burned")));
        assert!(unwrap["effects"].as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("5 LEZ arrives")));

        // Look-alike token transfer gets the exact warning.
        let fake_def = registry::account_text(&[0x99; 32]);
        let wrapped = crate::profile::WrappedNative {
            program: registry::account_text(&wlez),
            definition: registry::account_text(&pdas.definition),
            symbol: "wLEZ".into(),
        };
        let mut req = transfer_request("app", &fake_def, "5", "jef", 100).unwrap();
        add_token_with_profile(&mut req, Some("wlez"), &token_prog, None, crate::profile::tokens(), Some(&wrapped));
        assert!(
            req["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w.as_str() == Some("Not the wLEZ in this network's list. Check its address.")),
            "{:?}",
            req["warnings"]
        );
        // Real wLEZ definition does NOT get the look-alike warning.
        let mut real_req = transfer_request("app", &wrapped.definition, "5", "jef", 100).unwrap();
        add_token_with_profile(&mut real_req, Some("wLEZ"), &token_prog, None, crate::profile::tokens(), Some(&wrapped));
        assert!(
            !real_req["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w.as_str().unwrap_or("").contains("Not the wLEZ")),
            "{:?}",
            real_req["warnings"]
        );
    }

    /// Step 10: verified `lns:<name>` label appears in `token_trial_with_lns` only on the matching
    /// definition of the current token program, never on an unverified token or an older program.
    #[test]
    fn token_trial_with_lns_shows_label_only_on_matching_definition() {
        let token = registry::parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let legacy = registry::parse_account("DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD").unwrap();
        let def = registry::account_text(&[21u8; 32]);
        let other = registry::account_text(&[22u8; 32]);
        let signer_id = registry::account_text(&[23u8; 32]);
        let signer = format!("Public/{signer_id}");
        let req = own_token_setup_request("names_ui", &token, &[21u8; 32], "Mint", &signer, 10).unwrap();
        let trial = json!({
            "about": "5",
            "at_most": "9",
            "simulated": true,
            "tokens": {
                "token_program": registry::account_text(&token),
                "changes": [
                    { "account": signer_id, "definition": def, "name": "Mint", "before": "0", "after": "100", "new": true },
                    { "account": signer_id, "definition": other, "name": "Mint", "before": "0", "after": "50", "new": false }
                ],
                "later": [],
                "unreadable": []
            }
        });
        let mut lns = std::collections::HashMap::new();
        lns.insert(def.clone(), "lns:mint".to_owned());
        let shown = token_trial_with_lns(&req, &signer, Some(&trial), None, &lns);
        assert_eq!(shown["ok"], true, "{shown}");
        let lines = shown["lines"].as_array().unwrap();
        assert!(lines[0].as_str().unwrap().contains("Mint (lns:mint)"), "{shown}");
        assert!(!lines[1].as_str().unwrap().contains("lns:mint"), "unmatched definition must not get label: {shown}");

        // Older token program never shows a current-program verified LNS label.
        let mut old_req = req.clone();
        old_req["token_program"] = json!(registry::account_text(&legacy));
        let mut old_trial = trial.clone();
        old_trial["tokens"]["token_program"] = json!(registry::account_text(&legacy));
        let shown_old = token_trial_with_lns(&old_req, &signer, Some(&old_trial), None, &lns);
        assert!(!shown_old["lines"][0].as_str().unwrap().contains("lns:mint"), "{shown_old}");
    }
}
