//! Paying for ChunkTech uploads through Basecamp's own LEZ Wallet (module `lez_core` 0.8.0 or
//! later) when Names Wallet isn't there.
//!
//! - [`LezHost`] is how `chunktech_core` reaches `lez_core`: the module build calls it through the
//!   Logos SDK (`rust-lib`), the unit tests through a stand-in. Every call is made on the thread
//!   the ChunkTech call came in on, and only after `lez_core`'s endpoint was seen listening (or
//!   could not be told), so a missing or stopped LEZ Wallet answers at once instead of holding
//!   ChunkTech for the SDK's whole wait (the Names hang of 2026-11-18, `peer.rs` in Names).
//! - `lez_core` signs with whatever wallet is unlocked and asks nobody (reported upstream as
//!   logos-execution-zone-module#94): ChunkTech's own approval screen (`lez_quote`, then
//!   `lez_start`) is the only prompt, and nothing is sent before `lez_start`.
//! - `lez_core` older than 0.8.0 has another send: its version is read first and its send is never
//!   called.
//! - The test-LEZ faucet is the one Names Wallet uses (`bridge_faucet` on
//!   <https://lez.nameswallet.app/official>), asked for the chosen LEZ Wallet account by its initial
//!   key, which is checked against the account first.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The LEZ Wallet's module.
pub const LEZ_MODULE: &str = "lez_core";
/// The first `lez_core` whose `send_generic_public_transaction` ChunkTech calls.
pub const MIN_VERSION: (u64, u64, u64) = (0, 8, 0);
/// The test-LEZ faucet Names Wallet uses on the official LEZ 0.4.1 testnet.
pub const FAUCET_URL: &str = "https://lez.nameswallet.app/official";
/// The LEZ Wallet app, opened by ChunkTech's "Open LEZ Wallet" button.
pub const LEZ_WALLET_APP: &str = "lez_wallet_ui";

/// How long a quick read of `lez_core` may take.
pub const READ_WAIT: Duration = Duration::from_secs(8);
/// How long `version()` may take (the first call after LEZ Wallet started can be slow).
pub const VERSION_WAIT: Duration = Duration::from_secs(6);
/// How long one send may take (a dry run asks the sequencer; a send submits).
pub const SEND_WAIT: Duration = Duration::from_secs(120);
/// How long one status poll may take.
pub const POLL_WAIT: Duration = Duration::from_secs(20);
/// How long the faucet may take: it answers once its transfer is in a block.
pub const FAUCET_WAIT: Duration = Duration::from_secs(150);
/// At most this many public accounts are listed with their balances.
pub const MAX_ACCOUNTS: usize = 12;

/// LEZ v0.4.1 `AccountId::for_initial_key` domain separators (`lee_core`; Names `pay_address.rs`).
const PUBLIC_KEY_PREFIX: &[u8; 32] = b"/LEE/v0.3/AccountId/Public/\x00\x00\x00\x00\x00";
const SCHNORR_KEY_PREFIX: &[u8; 32] = b"/LEE/v0.3/AccountId/Public/Schn/";
/// The `KeyType` tag of a Schnorr initial key, the only one LEZ v0.4.1 has.
const SCHNORR_KEY_TYPE_HEX: &str = "00";

/// Whether `lez_core` is loaded, as its endpoint says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Up,
    Down,
    Unknown,
}

/// Why a call to `lez_core` has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// `lez_core` isn't loaded. Nothing was sent.
    NotLoaded,
    /// Sent, and no answer came: what it does may have happened.
    NoAnswer(String),
    /// It answered with a refusal (an unknown method, bad arguments).
    Refused(String),
}

impl Failure {
    pub fn text(&self) -> String {
        match self {
            Failure::NotLoaded => "LEZ Wallet isn't running".to_owned(),
            Failure::NoAnswer(why) => format!("LEZ Wallet didn't answer ({why})"),
            Failure::Refused(why) => format!("LEZ Wallet refused: {why}"),
        }
    }
}

/// The host side of the calls to `lez_core`: in the module build its typed client (generated
/// from `lidl/lez_core.lidl` by the builder, `modules().lez_core`), each call bounded by `wait`.
/// The arguments are exactly the contract's: hex ids as text, `message` as bytes.
pub trait LezHost {
    fn presence(&self) -> Presence;
    /// `version()`: the identity method every generated module answers.
    fn version(&self, wait: Duration) -> Result<String, Failure>;
    fn get_sequencer_addr(&self, wait: Duration) -> Result<String, Failure>;
    fn list_accounts(&self, wait: Duration) -> Result<Value, Failure>;
    fn get_balance(&self, account_id_hex: &str, is_public: bool, wait: Duration) -> Result<String, Failure>;
    fn get_public_account_initial_key(&self, account_id_hex: &str, wait: Duration) -> Result<String, Failure>;
    #[allow(clippy::too_many_arguments)]
    fn send_generic_public_transaction(
        &self,
        account_ids: &Value,
        root_mention: u64,
        signing_requirements: &Value,
        message: &[u8],
        payer_account_id_hex: &str,
        actor_state_program_account_ids_hex: &Value,
        fee_params_json: &str,
        dry_run: bool,
        wait: Duration,
    ) -> Result<String, Failure>;
    fn poll_transaction_status(&self, tx_hash_hex: &str, wait: Duration) -> Result<bool, Failure>;
}

/// No `lez_core` at all (the Names path's tests, a build without Basecamp).
pub struct NoHost;

impl LezHost for NoHost {
    fn presence(&self) -> Presence {
        Presence::Down
    }
    fn version(&self, _: Duration) -> Result<String, Failure> {
        Err(Failure::NotLoaded)
    }
    fn get_sequencer_addr(&self, _: Duration) -> Result<String, Failure> {
        Err(Failure::NotLoaded)
    }
    fn list_accounts(&self, _: Duration) -> Result<Value, Failure> {
        Err(Failure::NotLoaded)
    }
    fn get_balance(&self, _: &str, _: bool, _: Duration) -> Result<String, Failure> {
        Err(Failure::NotLoaded)
    }
    fn get_public_account_initial_key(&self, _: &str, _: Duration) -> Result<String, Failure> {
        Err(Failure::NotLoaded)
    }
    fn send_generic_public_transaction(&self, _: &Value, _: u64, _: &Value, _: &[u8], _: &str, _: &Value, _: &str, _: bool, _: Duration) -> Result<String, Failure> {
        Err(Failure::NotLoaded)
    }
    fn poll_transaction_status(&self, _: &str, _: Duration) -> Result<bool, Failure> {
        Err(Failure::NotLoaded)
    }
}

/// An HTTPS POST of a JSON body; `(status, body)`. Only the faucet uses it.
pub trait Http: Send + Sync {
    fn post_json(&self, url: &str, body: &str, wait: Duration) -> Result<(u16, String), String>;
}

/// `curl` (built into macOS; on Linux the system's). No HTTP crate is linked into the module.
pub struct Curl;

impl Http for Curl {
    fn post_json(&self, url: &str, body: &str, wait: Duration) -> Result<(u16, String), String> {
        let curl = if Path::new("/usr/bin/curl").exists() { "/usr/bin/curl" } else { "curl" };
        let secs = wait.as_secs().max(1).to_string();
        let mut child = std::process::Command::new(curl)
            .args(["-sS", "-m", secs.as_str(), "-X", "POST", "-H", "Content-Type: application/json", "--data-binary", "@-", "-w", "\n%{http_code}", url])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    "Get test LEZ needs curl, which this computer doesn't have. Install curl, or get test LEZ at nameswallet.app/lns.".to_owned()
                } else {
                    format!("couldn't start curl: {e}")
                }
            })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(body.as_bytes()).map_err(|e| format!("couldn't send the request: {e}"))?;
        }
        let out = child.wait_with_output().map_err(|e| format!("curl failed: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let (reply, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
        let status = code.trim().parse::<u16>().unwrap_or(0);
        if status == 0 {
            let why = clean_remote(&String::from_utf8_lossy(&out.stderr), 160);
            return Err(if why.is_empty() { "the faucet couldn't be reached".to_owned() } else { format!("the faucet couldn't be reached: {why}") });
        }
        if reply.len() > 64 * 1024 {
            return Err("the faucet sent a reply too large for a faucet answer".to_owned());
        }
        Ok((status, reply.to_owned()))
    }
}

// ── Plain helpers ──────────────────────────────────────────────────────────────────

/// Untrusted text cut to one plain line of at most `max` characters.
pub fn clean_remote(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(*c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'))
        .collect();
    let trimmed = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > max {
        let mut cut: String = trimmed.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    } else {
        trimmed
    }
}

/// `MAJOR.MINOR.PATCH` anywhere in `text` ("0.8.1", "v0.8.1", `{"version":"0.8.1"}`).
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit() && bytes[i - 1] != b'.') {
            let rest = &text[i..];
            let token: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            let parts: Vec<&str> = token.split('.').collect();
            if parts.len() >= 3 && parts[..3].iter().all(|p| !p.is_empty()) {
                if let (Ok(a), Ok(b), Ok(c)) = (parts[0].parse(), parts[1].parse(), parts[2].parse()) {
                    return Some((a, b, c));
                }
            }
        }
        i += 1;
    }
    None
}

pub fn version_text(v: (u64, u64, u64)) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

/// Base64url without padding: the SDK's canonical `{"_bytes": …}` encoding for `bstr`.
pub fn b64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(ALPHABET[(n >> 18) as usize & 0x3f] as char);
        out.push(ALPHABET[(n >> 12) as usize & 0x3f] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 0x3f] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 0x3f] as char);
        }
    }
    out
}

/// A `bstr` argument as the protocol carries it.
pub fn bytes_arg(bytes: &[u8]) -> Value {
    json!({ "_bytes": b64url(bytes) })
}

/// 64 lowercase hex digits for a 32-byte id, or an error.
pub fn hex32(text: &str) -> Result<String, String> {
    let t = text.trim().trim_start_matches("0x").to_ascii_lowercase();
    if t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(t)
    } else {
        Err("that isn't a 32-byte hex id".to_owned())
    }
}

/// An account written as base58 (optionally `Public/<id>`) or 64 hex, as 64 lowercase hex.
pub fn account_hex(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.starts_with("Private/") {
        return Err("choose a public account: a private one can't sign ChunkTech's transactions".to_owned());
    }
    let t = t.strip_prefix("Public/").unwrap_or(t);
    if let Ok(hex) = hex32(t) {
        return Ok(hex);
    }
    let raw = bs58::decode(t).into_vec().map_err(|_| "that isn't a LEZ account ID".to_owned())?;
    if raw.len() != 32 {
        return Err("that isn't a LEZ account ID".to_owned());
    }
    Ok(hex::encode(raw))
}

/// A 64-hex id as base58 (how LEZ Wallet shows accounts and programs).
pub fn base58_of_hex(hex64: &str) -> String {
    hex::decode(hex64).map(|raw| bs58::encode(raw).into_string()).unwrap_or_default()
}

/// The LEZ v0.4.1 public account ID of a Schnorr initial key's 32-byte commitment
/// (`AccountId::for_initial_key`; Names `pay_address::key_account`).
pub fn account_of_commitment(commitment: &[u8; 32]) -> [u8; 32] {
    let key_hash: [u8; 32] = Sha256::new().chain_update(SCHNORR_KEY_PREFIX).chain_update(commitment).finalize().into();
    Sha256::new().chain_update(PUBLIC_KEY_PREFIX).chain_update(key_hash).finalize().into()
}

/// A decimal amount, or None.
pub fn decimal(value: &Value) -> Option<u128> {
    match value {
        Value::String(s) if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) => s.parse().ok(),
        Value::Number(n) => n.as_u64().map(u128::from),
        _ => None,
    }
}

/// `1234567` -> `1,234,567`.
pub fn grouped(value: u128) -> String {
    crate::chunking::grouped_u128(value)
}

/// A reply that may be a JSON document carried as a string, as the JSON itself.
fn as_json(value: Value) -> Value {
    match value {
        Value::String(s) => serde_json::from_str(&s).unwrap_or(Value::String(s)),
        other => other,
    }
}

/// What a failed call's error text says: no answer, or a refusal by a module that answered
/// (Names `peer::classify_message`, kept in step).
pub fn classify_message(message: &str) -> Failure {
    let parsed = serde_json::from_str::<Value>(message).ok();
    let code = parsed.as_ref().and_then(|v| v["code"].as_str()).unwrap_or_default().to_owned();
    let raw = parsed.as_ref().and_then(|v| v["message"].as_str()).unwrap_or(message);
    let text = clean_remote(raw, 400);
    if ["dispatch_failed", "invalid_args", "unknown_method", "unauthorized"].contains(&code.as_str()) {
        return Failure::Refused(text);
    }
    let lower = raw.to_ascii_lowercase();
    let unreachable = ["unavailable", "acquire", "timed out", "timeout", "not loaded", "transport", "unreachable", "no listener"];
    let refusal = ["expected ", "unknown method", "invalid arg", "wrong number of arg", "no such method", "method not found"];
    if code.is_empty() && !unreachable.iter().any(|w| lower.contains(w)) && refusal.iter().any(|w| lower.contains(w)) {
        return Failure::Refused(text);
    }
    Failure::NoAnswer(text)
}

/// Whether the module whose QtRO registry socket is `logos_<module>_<instance>` in `dir` is
/// listening there (Names `peer::endpoint_presence`). Checked against this module's own endpoint
/// (`own`): when that isn't found the host keeps endpoints elsewhere and nothing is claimed.
#[cfg(unix)]
pub fn endpoint_presence(dir: &Path, instance: &str, own: &str, module: &str, within: Duration) -> Presence {
    let safe = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !safe(instance) || !safe(module) || !safe(own) {
        return Presence::Unknown;
    }
    if !dir.join(format!("logos_{own}_{instance}")).exists() {
        return Presence::Unknown;
    }
    let path = dir.join(format!("logos_{module}_{instance}"));
    let (tell, told) = std::sync::mpsc::channel();
    let probe = std::thread::Builder::new().name("chunktech-endpoint-probe".into()).spawn(move || {
        let presence = match std::os::unix::net::UnixStream::connect(&path) {
            Ok(_) => Presence::Up,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => Presence::Down,
            Err(_) => Presence::Unknown,
        };
        let _ = tell.send(presence);
    });
    if probe.is_err() {
        return Presence::Unknown;
    }
    told.recv_timeout(within).unwrap_or(Presence::Unknown)
}

#[cfg(not(unix))]
pub fn endpoint_presence(_dir: &Path, _instance: &str, _own: &str, _module: &str, _within: Duration) -> Presence {
    Presence::Unknown
}

/// Where Qt puts a relative local-socket name: `QDir::tempPath()` (`$TMPDIR`, or `/tmp`).
pub fn socket_dir() -> PathBuf {
    let dir = std::env::var("TMPDIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/tmp".to_owned());
    let trimmed = dir.trim_end_matches('/');
    PathBuf::from(if trimmed.is_empty() { "/" } else { trimmed })
}

// ── Typed calls to lez_core ────────────────────────────────────────────────────────

/// What one `send_generic_public_transaction` answered.
#[derive(Debug, Clone, Default)]
pub struct SendOutcome {
    /// Sent (or, on a dry run, simulated) without an error.
    pub ok: bool,
    /// The transaction hash (empty on a dry run or an error).
    pub tx: String,
    pub error: String,
    /// The dry run's fee at the chain's head.
    pub fee_at_head: Option<u128>,
    /// The fee the transaction declared (or would declare) at most.
    pub max_fee: Option<u128>,
    /// The dry run's revert reason, when it would fail.
    pub revert: Option<String>,
    pub raw: Value,
}

impl SendOutcome {
    pub fn from_reply(raw: Value) -> Self {
        let raw = as_json(raw);
        let tx = raw["tx_hash"].as_str().unwrap_or_default().trim().to_owned();
        let error = raw["error"].as_str().map(|e| clean_remote(e, 300)).unwrap_or_default();
        let fee_at_head = decimal(&raw["dry_run"]["fee_at_head"]);
        let max_fee = decimal(&raw["fee"]["max_fee"]);
        let revert = raw["dry_run"]["revert_reason"].as_str().map(|r| clean_remote(r, 300)).filter(|r| !r.is_empty());
        let ok = error.is_empty() && raw["success"] != false && raw.is_object();
        SendOutcome { ok, tx, error, fee_at_head, max_fee, revert, raw }
    }
}

/// What ChunkTech says when LEZ Wallet can't sign a program call. lez_core 0.8.0 (and a 0.8.1
/// built before logos-execution-zone-module c4a403d) never lets an account mention authorize, so
/// the LEZ 0.4.1 wallet drops the signer's key and every program call fails while it is built
/// ("no signing account to pay its fees", wallet FFI error 99). The dry run is the gate: nothing
/// is offered for approval unless it passes.
pub const CANT_SIGN_LINE: &str = "This LEZ Wallet version can't sign program calls yet (a LEZ Wallet bug that Logos has fixed but not released). Update LEZ Wallet when Logos releases the fix; until then use Names Wallet";

/// Whether `version` may be a lez_core without the mention fix (0.8.0, or 0.8.1 built before it).
pub fn may_lack_sign_fix(version: &str) -> bool {
    matches!(parse_version(version), Some((0, 8, 0)) | Some((0, 8, 1)))
}

/// A send error from LEZ Wallet in plain words: [`CANT_SIGN_LINE`] for the wallet's "error 99"
/// from a lez_core that may lack the fix, else the wallet's own text.
pub fn send_error_line(error: &str, version: &str) -> String {
    let error = error.trim();
    if error.is_empty() {
        return "LEZ Wallet gave no reason".to_owned();
    }
    if error.contains("wallet FFI error 99") && may_lack_sign_fix(version) {
        return format!("{CANT_SIGN_LINE} ({error})");
    }
    error.to_owned()
}

/// `lez_core`, through a host. Every call checks presence first: nothing is asked of a
/// `lez_core` whose endpoint nobody listens on.
pub struct Lez<'a> {
    host: &'a dyn LezHost,
}

impl<'a> Lez<'a> {
    pub fn new(host: &'a dyn LezHost) -> Self {
        Lez { host }
    }

    fn up(&self) -> Result<(), Failure> {
        if self.host.presence() == Presence::Down {
            Err(Failure::NotLoaded)
        } else {
            Ok(())
        }
    }

    pub fn version(&self) -> Result<String, Failure> {
        self.up()?;
        self.host.version(VERSION_WAIT)
    }

    /// "" with no wallet open (LEZ Wallet's own test: LEZWalletBackend.cpp).
    pub fn sequencer_addr(&self) -> Result<String, Failure> {
        self.up()?;
        self.host.get_sequencer_addr(READ_WAIT).map(|a| a.trim().to_owned())
    }

    /// `(account hex, public)` of every account the open wallet holds.
    pub fn list_accounts(&self) -> Result<Vec<(String, bool)>, Failure> {
        self.up()?;
        let value = as_json(self.host.list_accounts(READ_WAIT)?);
        let mut out = Vec::new();
        for entry in value.as_array().map(Vec::as_slice).unwrap_or_default() {
            let entry = as_json(entry.clone());
            if let Some(Ok(hex)) = entry["account_id"].as_str().map(hex32) {
                let public = entry["is_public"].as_bool().unwrap_or(false);
                out.push((hex, public));
            }
        }
        Ok(out)
    }

    /// A public account's balance, or None when the wallet couldn't read it.
    pub fn balance(&self, hex: &str) -> Result<Option<u128>, Failure> {
        self.up()?;
        let text = self.host.get_balance(hex, true, READ_WAIT)?;
        Ok(decimal(&Value::String(text.trim().to_owned())))
    }

    /// The 32-byte commitment of a public account's initial key, as 64 hex.
    pub fn initial_key_commitment(&self, hex: &str) -> Result<String, Failure> {
        self.up()?;
        self.host.get_public_account_initial_key(hex, READ_WAIT).map(|k| k.trim().to_ascii_lowercase())
    }

    /// One public transaction signed by `signer_hex`, delivered to it under `program_hex`: one
    /// mention (the signer, signing, under the program; Names sends a piece the same way), root
    /// mention 0, the signer pays (payer ""), the wallet's own fee choice (fee params "").
    pub fn send_one(&self, signer_hex: &str, program_hex: &str, message: &[u8], dry_run: bool) -> Result<SendOutcome, Failure> {
        self.up()?;
        let reply = self.host.send_generic_public_transaction(
            &json!([signer_hex]),
            0,
            &json!([true]),
            message,
            "",
            &json!([program_hex]),
            "",
            dry_run,
            SEND_WAIT,
        )?;
        Ok(SendOutcome::from_reply(Value::String(reply)))
    }

    /// Whether the transaction is in a block.
    pub fn poll(&self, tx_hex: &str) -> Result<bool, Failure> {
        self.up()?;
        self.host.poll_transaction_status(tx_hex, POLL_WAIT)
    }
}

/// What ChunkTech can do with the LEZ Wallet now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalletState {
    /// `lez_core` isn't loaded (LEZ Wallet not installed, or not opened yet).
    Missing,
    /// `lez_core` is too old, or didn't say its version.
    Old(String),
    /// No wallet is unlocked.
    Locked(String),
    /// Unlocked: version and sequencer.
    Ready(String, String),
}

/// The plain line ChunkTech shows for a state (Ready has none).
pub fn state_line(state: &WalletState) -> String {
    match state {
        WalletState::Missing => "LEZ Wallet isn't running. Open LEZ Wallet and unlock it, then press Try again. If it isn't installed, install LEZ Wallet from App Manager.".to_owned(),
        WalletState::Old(v) if v.is_empty() => format!("ChunkTech needs LEZ Wallet's module (lez_core) {} or later, and this one didn't say its version. Update LEZ Wallet in App Manager, then press Try again.", version_text(MIN_VERSION)),
        WalletState::Old(v) => format!("ChunkTech needs LEZ Wallet's module (lez_core) {} or later; this Basecamp has {v}. Update LEZ Wallet in App Manager, then press Try again.", version_text(MIN_VERSION)),
        WalletState::Locked(_) => "Open LEZ Wallet and unlock it, then press Try again.".to_owned(),
        WalletState::Ready(..) => String::new(),
    }
}

/// Reads what the LEZ Wallet can do now. Never calls a send.
pub fn wallet_state(lez: &Lez) -> WalletState {
    let version = match lez.version() {
        Ok(v) => v,
        Err(Failure::NotLoaded) | Err(Failure::NoAnswer(_)) => return WalletState::Missing,
        Err(Failure::Refused(_)) => return WalletState::Old(String::new()),
    };
    let parsed = parse_version(&version);
    match parsed {
        Some(v) if v >= MIN_VERSION => {}
        Some(v) => return WalletState::Old(version_text(v)),
        None => return WalletState::Old(String::new()),
    }
    let shown = version_text(parsed.unwrap_or(MIN_VERSION));
    match lez.sequencer_addr() {
        Ok(addr) if !addr.is_empty() => WalletState::Ready(shown, addr),
        Ok(_) => WalletState::Locked(shown),
        Err(Failure::NotLoaded) | Err(Failure::NoAnswer(_)) => WalletState::Missing,
        Err(Failure::Refused(_)) => WalletState::Old(shown),
    }
}

/// `lez_status()`: the wallet's state, its version and network, and (unlocked) its public
/// accounts with their balances.
pub fn status_value(lez: &Lez) -> Value {
    let state = wallet_state(lez);
    let (name, version, sequencer) = match &state {
        WalletState::Missing => ("missing", String::new(), String::new()),
        WalletState::Old(v) => ("old", v.clone(), String::new()),
        WalletState::Locked(v) => ("locked", v.clone(), String::new()),
        WalletState::Ready(v, s) => ("ready", v.clone(), s.clone()),
    };
    let mut out = json!({
        "state": name,
        "version": version,
        "needed": version_text(MIN_VERSION),
        "sequencer": clean_remote(&sequencer, 200),
        "line": state_line(&state),
        "app": LEZ_WALLET_APP,
        "accounts": [],
        "more_accounts": 0,
    });
    if let WalletState::Ready(..) = state {
        match lez.list_accounts() {
            Ok(list) => {
                let public: Vec<String> = list.into_iter().filter(|(_, p)| *p).map(|(h, _)| h).collect();
                let more = public.len().saturating_sub(MAX_ACCOUNTS);
                let mut accounts = Vec::new();
                for hex in public.into_iter().take(MAX_ACCOUNTS) {
                    let balance = lez.balance(&hex).ok().flatten();
                    accounts.push(json!({
                        "account": base58_of_hex(&hex),
                        "hex": hex,
                        "balance": balance.map(|b| b.to_string()),
                    }));
                }
                if accounts.is_empty() {
                    out["line"] = json!("LEZ Wallet has no public account. Create one in LEZ Wallet (Accounts, New account, Public), then press Try again.");
                }
                out["accounts"] = Value::Array(accounts);
                out["more_accounts"] = json!(more);
            }
            Err(f) => {
                out["line"] = json!(format!("{}. Press Try again.", f.text()));
            }
        }
    }
    out
}

/// The ready wallet's public account `account` (base58 or hex) as hex, or why not.
pub fn ready_account(lez: &Lez, account: &str) -> Result<String, String> {
    let hex = account_hex(account)?;
    match wallet_state(lez) {
        WalletState::Ready(..) => {}
        other => return Err(state_line(&other)),
    }
    let held = lez.list_accounts().map_err(|f| format!("{}. Press Try again.", f.text()))?;
    match held.iter().find(|(h, _)| *h == hex) {
        Some((_, true)) => Ok(hex),
        Some((_, false)) => Err("choose a public account: a private one can't sign ChunkTech's transactions".to_owned()),
        None => Err(format!("{} isn't an account of the unlocked LEZ Wallet. Choose one of its accounts.", base58_of_hex(&hex))),
    }
}

// ── Faucet ─────────────────────────────────────────────────────────────────────────

/// The initial key the faucet takes for `hex` (`00` + the commitment, 66 hex), after checking
/// that the commitment LEZ Wallet gave really is this account's.
pub fn faucet_key(lez: &Lez, hex: &str) -> Result<String, String> {
    let commitment = lez.initial_key_commitment(hex).map_err(|f| format!("{}. Nothing was asked.", f.text()))?;
    let bytes = lez_chunk_core::hex_decode_32(&commitment).map_err(|_| "LEZ Wallet didn't give this account's key, so the faucet wasn't asked.".to_owned())?;
    if hex::encode(account_of_commitment(&bytes)) != hex {
        return Err("LEZ Wallet gave a key that isn't this account's, so the faucet wasn't asked.".to_owned());
    }
    Ok(format!("{SCHNORR_KEY_TYPE_HEX}{commitment}"))
}

/// The `bridge_faucet` request for `key66` and its account.
pub fn faucet_body(key66: &str, account_b58: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "bridge_faucet", "params": [key66, format!("Public/{account_b58}")] }).to_string()
}

/// The faucet's answer, kept to what the app shows (Names `bridge_net::faucet_call` +
/// `faucet_shown`): `{ok, tx, block, amount, account}` or `{ok: false, code, reason, retry}`.
pub fn faucet_answer(status: u16, body: &str) -> Result<Value, String> {
    match status {
        429 => return Ok(json!({ "ok": false, "code": "rate_limited", "reason": "Too many requests to the faucet just now. Try again in a minute.", "retry": false })),
        502 | 503 => return Ok(json!({ "ok": false, "code": "busy", "reason": "The faucet is busy. Try again in a few seconds.", "retry": true })),
        200 => {}
        other => return Err(format!("the faucet answered HTTP {other}")),
    }
    let reply: Value = serde_json::from_str(body).map_err(|_| "the faucet's reply isn't JSON".to_owned())?;
    if let Some(error) = reply.get("error").filter(|e| !e.is_null()) {
        let message = error["message"].as_str().unwrap_or("refused");
        return Err(format!("the faucet refused: {}", clean_remote(message, 160)));
    }
    let value = &reply["result"];
    let mut out = serde_json::Map::new();
    for key in ["ok", "available", "retry"] {
        if let Some(flag) = value[key].as_bool() {
            out.insert(key.into(), json!(flag));
        }
    }
    for key in ["amount", "per_account_hours", "block"] {
        match &value[key] {
            Value::String(t) if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) => {
                out.insert(key.into(), json!(t));
            }
            Value::Number(n) => {
                out.insert(key.into(), json!(n.to_string()));
            }
            _ => {}
        }
    }
    for key in ["reason", "code", "tx", "account"] {
        if let Some(t) = value[key].as_str() {
            out.insert(key.into(), json!(clean_remote(t, 200)));
        }
    }
    if out.is_empty() {
        return Err("the faucet gave no answer".to_owned());
    }
    Ok(Value::Object(out))
}

// ── Batch runner state ─────────────────────────────────────────────────────────────

/// One transaction of a LEZ Wallet upload's current batch. Its instruction bytes are in
/// `<data dir>/lez/<upload id>/<batch>-<index>.bin`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LezItem {
    #[serde(default)]
    pub label: String,
    /// The program (base58) it is delivered under.
    #[serde(default)]
    pub program: String,
    /// `(byte offset, item index)`: 32 bytes at the offset are that item's confirmed hash.
    #[serde(default)]
    pub tx_refs: Vec<(usize, usize)>,
    #[serde(default)]
    pub tx: Option<String>,
    /// Set just before the send, cleared when it answers: still set means a send without an answer.
    #[serde(default)]
    pub sending_ms: Option<u64>,
    #[serde(default)]
    pub sent_ms: Option<u64>,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub max_fee: Option<String>,
}

/// A LEZ Wallet upload's run: the account, the approval, and where the batch is.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LezRun {
    /// The chosen account (base58) and its hex.
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub account_hex: String,
    /// Set by `lez_start` only: nothing is sent before.
    #[serde(default)]
    pub approved: bool,
    /// The fee check the approval screen showed (`lez_quote`).
    #[serde(default)]
    pub quote: Value,
    #[serde(default)]
    pub quote_ms: u64,
    /// 0 = the files (pieces and manifests); 1.. = a folder's links lists.
    #[serde(default)]
    pub batch: u32,
    #[serde(default)]
    pub items: Vec<LezItem>,
    #[serde(default)]
    pub next: usize,
    /// Transactions confirmed in all batches.
    #[serde(default)]
    pub confirmed_total: usize,
    #[serde(default)]
    pub balance_start: Option<String>,
    #[serde(default)]
    pub started_ms: u64,
    /// A send that gave no answer: shown, and only `lez_start` (Send it again) clears it.
    #[serde(default)]
    pub stuck: Option<String>,
    #[serde(default)]
    pub last_note: Option<String>,
}

impl LezRun {
    pub fn view(&self) -> Value {
        let current = self.items.get(self.next);
        json!({
            "account": self.account,
            "approved": self.approved,
            "batch": self.batch,
            "next": self.next,
            "count": self.items.len(),
            "confirmed": self.items.iter().filter(|i| i.confirmed).count(),
            "confirmed_total": self.confirmed_total,
            "current_label": current.map(|i| i.label.clone()),
            "current_tx": current.and_then(|i| i.tx.clone()),
            "waiting_since": current.and_then(|i| i.sent_ms),
            "stuck": self.stuck,
            "note": self.last_note,
            "quote": if self.quote.is_null() { Value::Null } else { self.quote.clone() },
            "started_ms": self.started_ms,
        })
    }
}

/// Whether `id` is safe as a folder name (ChunkTech's own upload ids are `ct-<ms>-<n>`).
pub fn safe_upload_id(id: &str) -> Result<&str, String> {
    let id = id.trim();
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        Ok(id)
    } else {
        Err("unknown upload".to_owned())
    }
}

/// Writes a batch's `calls` (the Names `calls` JSON shape) as item files, returning its items.
pub fn write_batch(dir: &Path, batch: u32, calls: &[Value]) -> Result<Vec<LezItem>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot keep the upload's transactions: {e}"))?;
    let mut items = Vec::with_capacity(calls.len());
    for (i, call) in calls.iter().enumerate() {
        let bytes = hex::decode(call["instruction_hex"].as_str().unwrap_or_default()).map_err(|_| "a prepared transaction isn't hex".to_owned())?;
        if bytes.is_empty() {
            return Err("a prepared transaction is empty".to_owned());
        }
        write_private(&item_path(dir, batch, i), &bytes)?;
        let tx_refs = call["tx_refs"]
            .as_array()
            .map(|refs| {
                refs.iter()
                    .filter_map(|r| Some((usize::try_from(r["offset"].as_u64()?).ok()?, usize::try_from(r["from_item"].as_u64()?).ok()?)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for &(offset, from) in &tx_refs {
            if from >= i || offset + 32 > bytes.len() {
                return Err("a prepared manifest refers to a transaction it can't".to_owned());
            }
        }
        items.push(LezItem {
            label: call["label"].as_str().unwrap_or_default().to_owned(),
            program: call["program_id"].as_str().unwrap_or_default().to_owned(),
            tx_refs,
            ..LezItem::default()
        });
    }
    Ok(items)
}

pub fn item_path(dir: &Path, batch: u32, index: usize) -> PathBuf {
    dir.join(format!("{batch}-{index}.bin"))
}

/// Item `index`'s instruction bytes with its `tx_refs` filled from the confirmed hashes
/// (`zeros`: leave unconfirmed ones zero, for a fee check).
pub fn item_message(dir: &Path, batch: u32, items: &[LezItem], index: usize, zeros: bool) -> Result<Vec<u8>, String> {
    let item = items.get(index).ok_or("no such transaction")?;
    let mut bytes = std::fs::read(item_path(dir, batch, index)).map_err(|e| format!("the upload's prepared transaction is missing ({e}); store the file again"))?;
    for &(offset, from) in &item.tx_refs {
        let source = items.get(from).ok_or("a manifest refers to a transaction that isn't there")?;
        let hash = match (&source.tx, source.confirmed) {
            (Some(tx), true) => lez_chunk_core::hex_decode_32(tx.trim().trim_start_matches("0x")).map_err(|_| "a confirmed transaction hash isn't 32 bytes of hex")?,
            _ if zeros => [0u8; 32],
            _ => return Err("a piece this manifest needs isn't confirmed yet".to_owned()),
        };
        bytes.get_mut(offset..offset + 32).ok_or("a manifest reference is out of range")?.copy_from_slice(&hash);
    }
    Ok(bytes)
}

pub fn program_hex(program: &str) -> Result<String, String> {
    let program = if program.trim().is_empty() { crate::cid::DEFAULT_CHUNK_PROGRAM } else { program.trim() };
    account_hex(program).map_err(|_| format!("the lez-chunk program {program} isn't a valid program ID"))
}

pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        f.write_all(bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}
