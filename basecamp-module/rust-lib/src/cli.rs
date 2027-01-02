//! Changes made through the person's own `names` command-line client.
//!
//! A name held by a private account can't be changed through the LEZ wallet
//! module: its changes are proven on this machine, which the CLI does (a few
//! minutes each) with the keys in its own wallet directory. This runs that CLI
//! as a separate process, never through a shell: every argument is passed as
//! one argv entry, options as `--key=value` and the positionals after `--`, so
//! a value that starts with `-` or holds quotes or newlines arrives verbatim.
//!
//! A proof outlasts a module call, so each change runs as a job in the
//! background: its output goes to a log under the jobs directory, and `state`
//! reads how it is going. At most one job runs per name.

use crate::changes::check_text;
use crate::registry;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The file a wallet directory holds once the wallet has been made.
pub const STORAGE_FILE: &str = "storage.json";
/// `names mine` is answered while the caller waits, so it gives up early.
const MINE_PATIENCE: Duration = Duration::from_secs(15);
/// A feed reads a few thousand recent blocks.
const FEED_PATIENCE: Duration = Duration::from_secs(120);
/// `names balance` first catches the wallet up with the chain.
const BALANCE_PATIENCE: Duration = Duration::from_secs(90);
/// `names bridge` makes no proof: it asks the sequencer and the person's own
/// node. Generous all the same, since a send stopped midway may still go through.
const BRIDGE_PATIENCE: Duration = Duration::from_secs(120);
/// Basecamp's Logos Blockchain node.
pub const DEFAULT_BRIDGE_NODE: &str = "http://127.0.0.1:8080";
/// The largest snapshot fetched: the whole registry of the earlier chain.
const MAX_SNAPSHOT: u64 = 64 * 1024 * 1024;
/// Most notes one deposit spends (the CLI's MAX_DEPOSIT_NOTES).
const MAX_DEPOSIT_NOTES: u64 = 30;
/// A change that takes longer than this is stopped.
pub(crate) const JOB_PATIENCE: Duration = Duration::from_secs(45 * 60);
/// How long an upload job may run (0.21.17): a 128 MiB file is 2,048 pieces, about 4 hours on the
/// testnet (15 a block). A stuck one is stopped sooner by the stall guard (`STALL_LIMIT`).
pub(crate) const UPLOAD_PATIENCE: Duration = Duration::from_secs(12 * 60 * 60);
/// How much of a job's log `state` returns.
const TAIL_BYTES: u64 = 4096;
const TAIL_LINES: usize = 20;
/// How much of a job's output is read for its fee lines.
const FEE_LOG_BYTES: u64 = 256 * 1024;
/// How much of a batch job's log is read for its start line (`Jobs::takes_turns`).
const TURNS_HEAD_BYTES: u64 = 16 * 1024;
/// How long reading the wallet's accounts may take (it catches up with the chain first).
const ACCOUNTS_PATIENCE: Duration = Duration::from_secs(150);
/// How long a length proof may take: the first downloads the locked-name list (about 61 MB).
#[cfg_attr(test, allow(dead_code))]
const SHORTLIST_PATIENCE: Duration = Duration::from_secs(10 * 60);
/// How long a change to the wallet's own files, or a fee quote, may take.
const QUICK_PATIENCE: Duration = Duration::from_secs(30);
/// The longest nickname an account takes (the CLI's `MAX_LABEL`).
pub const MAX_LABEL: usize = 40;
/// Finished jobs are forgotten after a week.
const KEEP_FINISHED_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// Jobs whose process this module started and is still waiting on.
static WATCHED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Makes `dir` (and any missing parents) and leaves `dir` itself readable by this
/// user only.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Writes `bytes` to `path` so only this user can read them, in one step: a new
/// 0600 file beside it (never an existing one, so never through a symlink), then a
/// rename over `path`, which replaces a symlink rather than following it. A reader
/// sees the old file or the new one, never half of one.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::fs::DirBuilderExt;
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder to write in"))?;
    // A missing folder is made private; an existing one is the caller's business.
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = dir.join(format!(".{name}.{}.{}.tmp", std::process::id(), now_ms()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// A new file only this user can read, failing if anything (a symlink included)
/// is already at `path`.
pub fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

/// Whether `path` is safe to run or sign with: an absolute path to a file (or, with
/// `dir`, a directory) owned by this user (or by root, with `root_ok`, for a program
/// installed system-wide), that nobody else can write. Otherwise another account on
/// the machine could swap in its own program or wallet.
pub fn is_owned_safely(path: &Path, dir: bool, root_ok: bool) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let Some(me) = std::env::var_os("HOME").and_then(|home| std::fs::metadata(home).ok()).map(|home| home.uid()) else {
        return false;
    };
    path.is_absolute()
        && path.metadata().is_ok_and(|meta| {
            (if dir { meta.is_dir() } else { meta.is_file() })
                && (meta.uid() == me || (root_ok && meta.uid() == 0))
                && meta.permissions().mode() & 0o022 == 0
        })
}

/// The CLI to run: the configured path, else `~/.local/bin/names` (where the
/// installer puts it), else the copy `cli_install` put in the module's own
/// folder, else the first `names` on `PATH`.
pub fn find_program(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return Some(PathBuf::from(path));
    }
    let installed = std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/bin/names"));
    if let Some(path) = installed.filter(|path| is_executable(path)) {
        return Some(path);
    }
    if let Some(path) = crate::install_dir().map(|dir| dir.join("names")).filter(|path| is_executable(path)) {
        return Some(path);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join("names")).find(|path| is_executable(path))
}

/// The CLI's wallet directory: the configured one, else what the CLI itself
/// would use (`LEE_WALLET_HOME_DIR`, default `~/.lee/wallet`).
pub fn find_wallet(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(dir) = configured {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("LEE_WALLET_HOME_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("HOME").map(|home| Path::new(&home).join(".lee/wallet"))
}

/// Where the CLI is, which wallet it signs with, and which registry it uses:
/// the module's own, so the app never shows one registry and edits another.
#[derive(Clone)]
pub struct Setup {
    pub program: PathBuf,
    pub wallet: PathBuf,
    pub registry: Option<String>,
    pub sequencer: String,
}

/// Names this process to a run it waits for (cli/src/parent.rs): when the host is gone, a run that
/// only reads ends instead of holding the wallet, and one that sends carries on to its end.
pub const PARENT_ENV: &str = "LOGOS_NAMES_PARENT";

impl Setup {
    /// The whole argv after the program: the registry and sequencer, then `command`.
    pub fn argv(&self, command: Vec<String>) -> Vec<String> {
        let mut argv = Vec::with_capacity(command.len() + 2);
        if let Some(registry) = &self.registry {
            argv.push(format!("--program={registry}"));
        }
        argv.push(format!("--rpc={}", self.sequencer));
        argv.extend(command);
        argv
    }

    pub(crate) fn command(&self, command: Vec<String>) -> Command {
        let mut process = Command::new(&self.program);
        process
            .args(self.argv(command))
            .env("LEE_WALLET_HOME_DIR", &self.wallet)
            .env(PARENT_ENV, std::process::id().to_string())
            .stdin(Stdio::null());
        process
    }

    /// Fails unless the wallet directory holds a wallet. The CLI would make a
    /// new one otherwise, printing its recovery phrase where nobody reads it.
    pub fn wallet_ready(&self) -> Result<(), String> {
        if self.wallet.join(STORAGE_FILE).is_file() {
            Ok(())
        } else {
            Err(format!(
                "there is no wallet in {} yet; create your wallet first (Create my wallet), or choose the CLI's wallet folder in App settings",
                self.wallet.display()
            ))
        }
    }
}

// ── The commands ────────────────────────────────────────────────────────

/// `names register`: from the CLI's private account, so the holder never
/// appears on chain. It returns once the commitment is made; the CLI reveals
/// it in the background (`names mine` says when).
pub fn register_args(name: &str, public: bool) -> Result<Vec<String>, String> {
    register_args_with_term(name, public, "")
}

/// `names register` with an explicit term (`30d`, `1y`, `5y`, `permanent`).
pub fn register_args_with_term(name: &str, public: bool, term: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_top_level_name(name)?;
    let mut args = vec!["register".to_owned()];
    if public {
        args.push("--public".to_owned());
    }
    let term = term.trim();
    if !term.is_empty() {
        let parsed = registry::parse_term(term)?;
        args.push(format!("--term={}", registry::term_label(parsed)));
    }
    args.extend(["--".to_owned(), name]);
    Ok(args)
}

/// `names renew <name> --term=<term>`: anyone may pay to extend a top-level name.
pub fn renew_args(name: &str, term: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_top_level_name(name)?;
    let parsed = registry::parse_term(term)?;
    Ok(vec![
        "renew".to_owned(),
        format!("--term={}", registry::term_label(parsed)),
        "--".to_owned(),
        name,
    ])
}

/// `names list <name> <price> [--pay-to=...] [--expires=...] [--public-name]`.
pub fn list_args(
    name: &str,
    price: &str,
    pay_to: &str,
    expires: &str,
    public_name: bool,
) -> Result<Vec<String>, String> {
    let name = registry::parse_top_level_name(name)?;
    let price_num = amount(price)?;
    if price_num < registry::MIN_SALE_PRICE {
        return Err(format!(
            "the minimum listing price is {} (so the 2.5% fee is at least 1)",
            registry::MIN_SALE_PRICE
        ));
    }
    let mut args = vec!["list".to_owned()];
    let pay_to = pay_to.trim();
    if !pay_to.is_empty() {
        let id = pay_to.strip_prefix("Public/").unwrap_or(pay_to);
        if pay_to.starts_with("Private/") {
            return Err("the payout account for a listing must be a public account (Public/<id>)".to_owned());
        }
        let account = registry::bare_account(id)?;
        args.push(format!("--pay-to=Public/{}", registry::account_text(&account)));
    }
    let expires = expires.trim();
    if !expires.is_empty() {
        plain_text(expires, "listing expiry")?;
        if expires.len() > 32 || !expires.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err("listing expiry must be a duration such as 7d, 24h, or a timestamp in ms".to_owned());
        }
        args.push(format!("--expires={expires}"));
    }
    if public_name {
        args.push("--public-name".to_owned());
    }
    args.extend(["--".to_owned(), name, price_num.to_string()]);
    Ok(args)
}

/// `names cancel <name>`.
pub fn cancel_args(name: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_top_level_name(name)?;
    Ok(vec!["cancel".to_owned(), "--".to_owned(), name])
}

/// `names buy <name>`.
pub fn buy_args(name: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_top_level_name(name)?;
    Ok(vec!["buy".to_owned(), "--".to_owned(), name])
}

/// `names transfer --via-nft <name> <new_owner>`.
pub fn transfer_via_nft_args(name: &str, new_owner: &str) -> Result<Vec<String>, String> {
    let mut args = transfer_args(name, new_owner)?;
    args.insert(1, "--via-nft".to_owned());
    Ok(args)
}

/// `names subname create <label>.<parent> [--owner=...] [--revocable|--permanent]`.
pub fn subname_create_args(parent: &str, label: &str, owner: &str, revocable: bool) -> Result<Vec<String>, String> {
    let parent = registry::parse_top_level_name(parent)?;
    let label = registry::normalize_name(label);
    if !registry::is_valid_label(&label) {
        return Err("subname label must be 1-32 characters of a-z, 0-9 or '-' (without '--')".to_owned());
    }
    let full = format!("{label}.{parent}");
    registry::parse_name(&full)?;
    let mut args = vec!["subname".to_owned(), "create".to_owned()];
    if revocable {
        args.push("--revocable".to_owned());
    } else {
        args.push("--permanent".to_owned());
    }
    let owner = owner.trim();
    if !owner.is_empty() {
        let (kind, id) = match (owner.strip_prefix("Public/"), owner.strip_prefix("Private/")) {
            (Some(id), _) => ("Public", id),
            (_, Some(id)) => ("Private", id),
            _ => return Err("write Public/ or Private/ before the recipient account ID".to_owned()),
        };
        let account = registry::bare_account(id)?;
        registry::plausible_holder(id, &account)?;
        args.push(format!("--owner={kind}/{}", registry::account_text(&account)));
    }
    args.extend(["--".to_owned(), full]);
    Ok(args)
}

/// `names subname revoke <label>.<parent>`.
pub fn subname_revoke_args(parent: &str, label: &str) -> Result<Vec<String>, String> {
    let parent = registry::parse_top_level_name(parent)?;
    let label = registry::normalize_name(label);
    let full = if label.contains('.') { label } else { format!("{label}.{parent}") };
    if registry::split_subname(&full).is_none() {
        return Err("enter a valid subname label".to_owned());
    }
    Ok(vec!["subname".to_owned(), "revoke".to_owned(), "--".to_owned(), full])
}

/// `names subname sale <parent> --off` or `names subname sale <parent> --price=<p> [--payout=Public/<id>]`.
pub fn subname_sale_args(parent: &str, enabled: bool, price: &str, payout: &str) -> Result<Vec<String>, String> {
    let parent = registry::parse_top_level_name(parent)?;
    let mut args = vec!["subname".to_owned(), "sale".to_owned()];
    if !enabled {
        args.push("--off".to_owned());
    } else {
        let typed = price.trim();
        let p = if typed.is_empty() || typed.bytes().all(|b| b == b'0') {
            "0".to_owned()
        } else {
            amount_text(typed)?
        };
        args.push(format!("--price={p}"));
        let payout = payout.trim();
        if !payout.is_empty() {
            if payout.starts_with("Private/") {
                return Err("subname sales payout must be a public account (Public/<id>)".to_owned());
            }
            let id = payout.strip_prefix("Public/").unwrap_or(payout);
            let account = registry::bare_account(id)?;
            args.push(format!("--payout=Public/{}", registry::account_text(&account)));
        }
    }
    args.extend(["--".to_owned(), parent]);
    Ok(args)
}

/// `names subname buy <label>.<parent>`.
pub fn subname_buy_args(parent: &str, label: &str) -> Result<Vec<String>, String> {
    let parent = registry::parse_top_level_name(parent)?;
    let label = registry::normalize_name(label);
    let full = if label.contains('.') { label } else { format!("{label}.{parent}") };
    if registry::split_subname(&full).is_none() {
        return Err("enter a valid subname label".to_owned());
    }
    Ok(vec!["subname".to_owned(), "buy".to_owned(), "--".to_owned(), full])
}

/// `names profile --no-discover` / `names profile --discover [--display=...] <name>`.
pub fn set_discover_args(name: &str, discover_off: bool, title: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_top_level_name(name)?;
    let mut args = vec!["profile".to_owned()];
    if discover_off {
        args.push("--no-discover".to_owned());
    } else {
        args.push("--discover".to_owned());
        let title = title.trim();
        if !title.is_empty() {
            registry::validate_site_title(title)?;
            args.push(format!("--display={title}"));
        }
    }
    args.extend(["--".to_owned(), name]);
    Ok(args)
}

/// A board post reference: its ID (the address of its account) or
/// `<name>/<n>`, checked like anything typed.
pub fn post_ref(post: &str) -> Result<String, String> {
    let post = post.trim();
    let Some((name, n)) = post.rsplit_once('/') else {
        return registry::parse_account(post)
            .map(|account| registry::account_text(&account))
            .map_err(|_| format!("not a post: {post}"));
    };
    let name = registry::parse_name(name)?;
    let n: u64 = n.parse().map_err(|_| format!("not a post number: {n}"))?;
    Ok(format!("{name}/{n}"))
}

/// Refuses text with a control character in it other than a line break or a tab: a
/// NUL can't be passed to a program at all (the spawn failed with an OS error naming
/// the CLI's path), and the rest only hide what a post or entry says.
pub fn plain_text(text: &str, what: &str) -> Result<(), String> {
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(format!("{what} can't hold control characters (such as a NUL); remove them and try again"));
    }
    Ok(())
}

/// Refuses a page body of text (a `text/…` content type, or none, the CLI's default
/// being text) with a control character in it other than a line break (`\n`, `\r`) or a
/// tab: a NUL, an escape sequence or a bell only hide what the page says.
pub fn page_text(content_type: &str, body: &str) -> Result<(), String> {
    let kind = content_type.trim().to_ascii_lowercase();
    if (kind.is_empty() || kind.starts_with("text/")) && body.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
        return Err("a page of text can't hold control characters (such as a NUL); remove them and try again".to_owned());
    }
    Ok(())
}

/// `names post`.
pub fn post_args(name: &str, text: &str, cids: &[String], reply: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_name(name)?;
    plain_text(text, "a post")?;
    if text.len() > 1024 {
        return Err("a post holds at most 1,024 bytes of text".to_owned());
    }
    if text.trim().is_empty() && cids.is_empty() {
        return Err("a post needs text or a file".to_owned());
    }
    if cids.len() > 4 || cids.iter().any(|cid| cid.is_empty() || cid.len() > 100 || !cid.bytes().all(|b| b.is_ascii_alphanumeric())) {
        return Err("up to four CIDs, each letters and digits".to_owned());
    }
    let mut args = vec!["post".to_owned(), format!("--as={name}")];
    args.extend(cids.iter().map(|cid| format!("--cid={cid}")));
    if !reply.trim().is_empty() {
        args.push(format!("--reply={}", post_ref(reply)?));
    }
    args.extend(["--".to_owned(), text.to_owned()]);
    Ok(args)
}

/// `names like`.
pub fn like_args(name: &str, post: &str, undo: bool) -> Result<Vec<String>, String> {
    let mut args = vec!["like".to_owned(), format!("--as={}", registry::parse_name(name)?)];
    if undo {
        args.push("--undo".to_owned());
    }
    args.extend(["--".to_owned(), post_ref(post)?]);
    Ok(args)
}

/// `names pay`, privately from the CLI's private account.
pub fn pay_args(name: &str, amount: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_name(name)?;
    let amount = amount_text(amount)?;
    Ok(vec!["pay".to_owned(), "--".to_owned(), name, amount])
}

/// `names pay --public` from the given public account (`from_public`, bare base58 ID):
/// the name's public account is paid in the open, with no proof.
pub fn pay_public_args_from(from_public: &str, name: &str, amount: &str) -> Result<Vec<String>, String> {
    let mut args = pay_from_public_args_from(from_public, name, amount)?;
    args.insert(1, "--public".to_owned());
    Ok(args)
}

/// `names pay --public` from the wallet's default public account: the name's public
/// account is paid in the open, with no proof.
pub fn pay_public_args(setup: &Setup, name: &str, amount: &str) -> Result<Vec<String>, String> {
    let mut args = pay_from_public_args(setup, name, amount)?;
    args.insert(1, "--public".to_owned());
    Ok(args)
}

/// `names pay` from the given public account (`from_public`, bare base58 ID) rather than
/// the private one: the chain then shows that account paying.
pub fn pay_from_public_args_from(from_public: &str, name: &str, amount: &str) -> Result<Vec<String>, String> {
    let mut args = pay_args(name, amount)?;
    args.insert(1, format!("--from=Public/{from_public}"));
    Ok(args)
}

/// `names pay` from the wallet's default public account rather than its
/// private one: the chain then shows that account paying.
pub fn pay_from_public_args(setup: &Setup, name: &str, amount: &str) -> Result<Vec<String>, String> {
    let mut args = pay_args(name, amount)?;
    args.insert(1, format!("--from=Public/{}", default_public(setup)?));
    Ok(args)
}

/// Every amount a person types, read one way: a whole number above 0 that fits in 128
/// bits, `,` or `_` only between groups of three digits (`1,000`), so `1,5` is refused,
/// never read as 15 (SC-2). The words are the app's (logic.mjs `amountRead`) and the
/// names CLI's (`tokens::parse_amount`); all three are tested against amounts.json.
pub fn amount(text: &str) -> Result<u128, String> {
    let typed = text.trim();
    if typed.is_empty() {
        return Err("Enter an amount, such as 1,000.".to_owned());
    }
    if typed.strip_prefix('-').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
        return Err(format!("{typed} is negative. Enter an amount above 0."));
    }
    if !typed.bytes().all(|b| b.is_ascii_digit() || b == b',' || b == b'_') || !typed.bytes().any(|b| b.is_ascii_digit()) {
        return Err(format!("{typed} isn't a whole number. Enter digits only, such as 1000 or 1,000."));
    }
    let groups: Vec<&str> = typed.split([',', '_']).collect();
    // A first group starting with 0 (`0,001`) is no thousands grouping either.
    if groups.len() > 1 && !((1..=3).contains(&groups[0].len()) && !groups[0].starts_with('0') && groups[1..].iter().all(|group| group.len() == 3)) {
        return Err(format!("{typed} isn't a whole number: commas go only between groups of three digits, such as 1,000."));
    }
    let digits = groups.concat();
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Err("Enter an amount above 0.".to_owned());
    }
    digits.parse().map_err(|_| format!("{typed} is more than an amount can be."))
}

/// [`amount`] written plainly, as the CLI is given it: `1,000` is `1000`.
pub fn amount_text(text: &str) -> Result<String, String> {
    amount(text).map(|amount| amount.to_string())
}

#[cfg(test)]
#[test]
fn every_amount_is_read_as_the_app_and_the_cli_read_it() {
    let table: Value = serde_json::from_str(include_str!("amounts.json")).unwrap();
    for case in table["accept"].as_array().unwrap() {
        let (typed, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        assert_eq!(amount_text(typed).as_deref(), Ok(want), "{typed:?}");
    }
    for case in table["refuse"].as_array().unwrap() {
        let (typed, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
        assert_eq!(amount(typed), Err(want.to_owned()), "{typed:?}");
    }
    let args = bridge_args("5,000", "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR", &"39".repeat(32), "", true).unwrap();
    assert_eq!(args.last().map(String::as_str), Some("5000"));
}

// ── Bridging from the Logos Blockchain ──────────────────────────────────

/// A Logos Blockchain public key: exactly 64 hex characters, in lower case.
/// It is not a secret; the node's wallet lists its notes under it.
pub fn bridge_key(key: &str) -> Result<String, String> {
    let key = key.trim().to_ascii_lowercase();
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("a Logos Blockchain public key is 64 characters, 0-9 and a-f".to_owned());
    }
    Ok(key)
}

/// The person's own Logos Blockchain node: `http(s)://127.0.0.1:<port>` or
/// `http(s)://localhost:<port>`, with nothing else, so the module can't be
/// pointed at another machine. Empty means Basecamp's node.
pub fn bridge_node(node: &str) -> Result<String, String> {
    let node = node.trim();
    if node.is_empty() {
        return Ok(DEFAULT_BRIDGE_NODE.to_owned());
    }
    let refuse = || Err(format!("the node is an address on this computer, such as {DEFAULT_BRIDGE_NODE}"));
    let bare = node.strip_suffix('/').unwrap_or(node);
    let Some((scheme, rest)) = bare.split_once("://") else { return refuse() };
    if scheme != "http" && scheme != "https" {
        return refuse();
    }
    let Some((host, port)) = rest.split_once(':') else { return refuse() };
    if host != "127.0.0.1" && host != "localhost" {
        return refuse();
    }
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return refuse();
    }
    match port.parse::<u32>() {
        Ok(1..=65535) => Ok(format!("{scheme}://{host}:{port}")),
        _ => refuse(),
    }
}

/// `names bridge`: deposit `amount` from the notes of `from_key` into LEZ,
/// credited to the public account `to`. Without `send` the CLI only shows the
/// plan; with it, `--yes`, and the deposit is made and cannot be undone.
pub fn bridge_args(amount: &str, to: &str, from_key: &str, node: &str, send: bool) -> Result<Vec<String>, String> {
    let amount = amount_text(amount)?;
    // An account, or its public key (`BridgeTo::arg`), which the CLI takes as it is.
    let to = match crate::deposit::public_key_text(to) {
        Some(key) => registry::hex(&key),
        None => format!("Public/{}", registry::account_text(&registry::parse_account(to)?)),
    };
    let mut args = vec![
        "bridge".to_owned(),
        format!("--to={to}"),
        format!("--from-key={}", bridge_key(from_key)?),
        format!("--node={}", bridge_node(node)?),
    ];
    if send {
        args.push("--yes".to_owned());
    }
    args.extend(["--".to_owned(), amount]);
    Ok(args)
}

/// The CLI wallet's default public account, as `names setup` saved it in the
/// wallet's `names.json` (what `names balance` marks `(default)`).
pub fn default_public(setup: &Setup) -> Result<String, String> {
    saved_account(&setup.wallet, "public")
        .ok_or_else(|| "your wallet has no public account yet; create your wallet first (Create my wallet)".to_owned())
}

/// The public account a ChunkTech upload pays from: the wallet's saved main one, else, for a
/// wallet made without `names setup` (a CLI- or script-made wallet whose `names.json` says
/// `"public": null`), the wallet's only public account. Read-only: `names.json` is not written.
pub fn paying_public(setup: &Setup) -> Result<String, String> {
    if let Ok(saved) = default_public(setup) {
        return Ok(saved);
    }
    let none = || "your wallet has no public account yet; create your wallet first (Create my wallet)".to_owned();
    let accounts = wallet_accounts(setup, registry::Deadline::after(Duration::from_secs(8))).map_err(|_| none())?;
    let public: Vec<String> = accounts
        .iter()
        .filter_map(|account| account.strip_prefix("Public/"))
        .filter_map(|id| registry::parse_account(id).ok())
        .map(|id| registry::account_text(&id))
        .collect();
    match public.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(none()),
        _ => Err("your wallet has several public accounts and none is saved as its main one, so it can't tell which pays; this wallet wasn't set up by Names Wallet".to_owned()),
    }
}

/// The Names faucet: a little LEZ for a new wallet's public account, so a new
/// person can hold a name without bridging first. It pays each account once a day.
pub const FAUCET_URL: &str = "https://lez.buggers.online/faucet";

/// Asks the faucet at `url` to pay `account` (base58): `{account, amount, tx}`,
/// or the faucet's own reason in plain words (funded today, empty, busy).
pub fn request_faucet(url: &str, account: &str) -> Result<Value, String> {
    crate::served::blocking("cli::request_faucet");
    let sent = ureq::post(url)
        .timeout(std::time::Duration::from_secs(60))
        .send_json(json!({ "account": account }));
    let reply = match sent {
        Ok(reply) => reply,
        Err(ureq::Error::Status(_, reply)) => {
            let body: Value = reply.into_json().unwrap_or(Value::Null);
            // The faucet's own words: cleaned, as `bridge_net::faucet_shown` cleans its endpoint's.
            return Err(crate::text::clean_remote(body["error"].as_str().unwrap_or("the faucet refused"), 200));
        }
        Err(_) => return Err("could not reach the faucet; check your internet and try again".to_owned()),
    };
    let body: Value = reply.into_json().map_err(|_| "the faucet sent an unreadable reply".to_owned())?;
    if body["tx"].as_str().is_none() {
        return Err("the faucet sent an unreadable reply".to_owned());
    }
    Ok(body)
}

/// What `names bridge` printed: `{sent, lines, hash, total, notes, fee, to, channel, note_ids, metadata}`.
/// `total`, `notes` and `fee` come from its plan line (`deposit <total> from
/// <notes> note(s) of <key>` and `..., fee at most <fee>`), `hash` from
/// `submitted deposit <hash>` (null unless it is hex), `channel` from `into LEZ channel <hex>`,
/// and `note_ids` / `metadata` from the deposit's `notes <hex,...>` and `metadata <hex>` lines.
pub fn parse_bridge(output: &str, sent: bool) -> Value {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let digits = |word: Option<&str>| word.filter(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit())).map(str::to_owned);
    let hex64 = |word: &str| {
        let word = word.trim().trim_end_matches(',');
        (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then(|| word.to_ascii_lowercase())
    };
    let (mut total, mut notes, mut fee, mut hash, mut to, mut channel, mut metadata) = (None, None, None, None, None, None, None);
    let mut note_ids: Vec<String> = Vec::new();
    for line in &lines {
        if let Some(rest) = line.strip_prefix("deposit ") {
            let mut words = rest.split_whitespace();
            total = digits(words.next());
            notes = digits(words.nth(1));
        }
        if let Some((_, rest)) = line.split_once("fee at most ") {
            fee = digits(rest.split_whitespace().next());
        }
        if let Some((_, rest)) = line.split_once("into LEZ channel ") {
            if let Some(ch) = rest.split_whitespace().next().and_then(hex64) {
                channel = Some(ch);
            }
        }
        if let Some((_, rest)) = line.split_once("credited to Public/") {
            to = rest.split_whitespace().next().and_then(|id| registry::parse_account(id).ok()).map(|id| registry::account_text(&id));
        }
        if let Some(rest) = line.strip_prefix("notes ") {
            let parsed: Vec<String> = rest.split(',').filter_map(hex64).collect();
            if !parsed.is_empty() {
                note_ids = parsed;
            }
        }
        if let Some(rest) = line.strip_prefix("metadata ") {
            let rest = rest.trim();
            if !rest.is_empty() && rest.len() % 2 == 0 && rest.bytes().all(|b| b.is_ascii_hexdigit()) {
                metadata = Some(rest.to_ascii_lowercase());
            }
        }
        if let Some(rest) = line.strip_prefix("submitted deposit ") {
            let rest = rest.trim();
            let rest = rest.strip_prefix("0x").unwrap_or(rest);
            if !rest.is_empty() && rest.len() <= 128 && rest.bytes().all(|b| b.is_ascii_hexdigit()) {
                hash = Some(rest.to_ascii_lowercase());
            }
        }
    }
    json!({
        "sent": sent,
        "lines": lines,
        "hash": hash,
        "total": total,
        "notes": notes,
        "fee": fee,
        "to": to,
        "channel": channel,
        "note_ids": note_ids,
        "metadata": metadata,
    })
}

/// Why `names bridge` failed, in plain words, from what it wrote. What it wrote carries the node's
/// and the sequencer's words: read as they are, shown cleaned.
pub fn bridge_problem(output: &str, node: &str) -> String {
    crate::text::clean_remote(&bridge_problem_raw(output, node), 300)
}

fn bridge_problem_raw(output: &str, node: &str) -> String {
    let text = output;
    // A refusal from the deposit's metadata (`deposit::Refusal`, `deposit::UNKNOWN_LEZ`) is
    // already in plain words.
    if let Some(line) = text.lines().map(str::trim).find(|line| line.ends_with("Nothing was sent.")) {
        return line.trim_start_matches("Error:").trim().to_owned();
    }
    if text.contains("cannot reach your Logos Blockchain node") {
        // The node answered, but not with the key's notes (ureq: `http status: 404`).
        let status = text.split_once("http status: ").and_then(|(_, rest)| rest.split_whitespace().next());
        return match status {
            Some("404") => "Your node's wallet doesn't have that key. Use a public key your node's wallet lists.".to_owned(),
            Some("400") => "Your node says that isn't a valid key. Copy the public key your node's wallet lists.".to_owned(),
            Some(code) => format!("Your Logos Blockchain node at {node} answered with an error (HTTP {code})."),
            None => format!("Your Logos Blockchain node at {node} isn't answering. Check that it's running, or check the node address."),
        };
    }
    if text.contains("cannot reach the sequencer") {
        return "LEZ isn't answering right now. Try again in a minute.".to_owned();
    }
    if text.contains("lists no notes") {
        return "Your node has nothing under that key. Check the key: it's the public key your node's wallet shows.".to_owned();
    }
    if let Some(line) = text.lines().find(|line| line.contains("bridge in smaller steps")) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let notes = words.iter().position(|w| *w == "note(s)").and_then(|i| i.checked_sub(1)).and_then(|i| words[i].trim_start_matches("Error:").parse::<u64>().ok());
        let held = words.iter().position(|w| *w == "hold").and_then(|i| words.get(i + 1)).map(|w| w.trim_end_matches(','));
        if notes == Some(MAX_DEPOSIT_NOTES) {
            return format!("That takes more than {MAX_DEPOSIT_NOTES} notes, the most one deposit can use. Bridge in smaller steps.");
        }
        return match held {
            Some(held) if held.bytes().all(|b| b.is_ascii_digit()) => format!("That key holds only {held}. Bridge {held} or less."),
            _ => "That key doesn't hold that much.".to_owned(),
        };
    }
    if let Some(line) = text.lines().find(|line| line.contains("the node refused the deposit")) {
        return format!("Your node refused the deposit: {}", line.split_once("refused the deposit").map_or("", |(_, why)| why).trim_start_matches([':', ' ']));
    }
    if text.contains("did not return a channel ID") {
        return "LEZ didn't say where deposits go. Try again later.".to_owned();
    }
    // The CLI's own first error line says it best.
    let first = text.lines().map(str::trim).find(|line| line.starts_with("Error:")).or_else(|| text.lines().map(str::trim).rfind(|line| !line.is_empty()));
    format!("the names CLI failed: {}", first.unwrap_or("no reason given").trim_start_matches("Error:").trim())
}

/// Where a bridge goes: the public LEZ account (base58) and, when it was given by its
/// public key, that key. LEZ 0.4 credits a bridge only to an account named by its key
/// (`deposit::metadata`), which the wallet has for its own accounts and only the owner can
/// give for another's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeTo {
    pub account: String,
    pub key: Option<[u8; 33]>,
}

impl BridgeTo {
    /// How `names bridge --to` takes it: the key when there is one (it names the account).
    pub fn arg(&self) -> String {
        self.key.map_or_else(|| format!("Public/{}", self.account), |key| registry::hex(&key))
    }
}

/// The public LEZ account a bridge credits, as typed: `Public/` and its ID, written once
/// (`Public/Private/<id>` was read as `Public/<id>`), as base58, or the account's public
/// key (66 hex characters, a `SigningKeyState` LEZ accepts); `None` when empty (the wallet's default).
pub fn bridge_to(to: &str) -> Result<Option<BridgeTo>, String> {
    let to = to.trim();
    if to.is_empty() {
        return Ok(None);
    }
    if let Some(key) = crate::deposit::public_key_text(to) {
        if !crate::deposit::valid_public_key(&key) {
            return Err(crate::deposit::Refusal::NotAKey { key }.words(&registry::account_text));
        }
        return Ok(Some(BridgeTo { account: registry::account_text(&crate::deposit::key_account(&key)), key: Some(key) }));
    }
    let id = to
        .strip_prefix("Public/")
        .ok_or("the bridge credits a public LEZ account: Public/ and its ID, or the account's public key (66 hex characters)")?;
    let account = registry::bare_account(id).map_err(|_| "that isn't a public LEZ account: Public/ once, then its ID".to_owned())?;
    Ok(Some(BridgeTo { account: registry::account_text(&account), key: None }))
}

/// Runs `names bridge` (only the plan unless `send`) to the wallet's default
/// public account and returns what `parse_bridge` makes of it, or why it failed.
pub fn run_bridge(setup: &Setup, amount: &str, from_key: &str, node: &str, send: bool) -> Result<Value, String> {
    run_bridge_to(setup, amount, from_key, "", node, send)
}

/// `run_bridge` into the public account `to` (`Public/<id>`); empty is the wallet's default one.
pub fn run_bridge_to(setup: &Setup, amount: &str, from_key: &str, to: &str, node: &str, send: bool) -> Result<Value, String> {
    setup.wallet_ready()?;
    // Checked before the wallet is read, so bad input fails the same way every time.
    let node = bridge_node(node)?;
    self::amount(amount)?;
    bridge_key(from_key)?;
    let to = match bridge_to(to)? {
        Some(to) => to.arg(),
        None => default_public(setup)?,
    };
    let args = bridge_args(amount, &to, from_key, &node, send)?;
    let (code, out, err) = run_capture(setup, args, BRIDGE_PATIENCE)?;
    if code != Some(0) {
        return Err(bridge_problem(&format!("{err}\n{out}"), &node));
    }
    Ok(parse_bridge(&out, send))
}

// ── The wallet: making it, and moving tokens to its private account ─────

/// The job name for work on the wallet itself (moving tokens to private,
/// paying an account). A name never starts with `-`, so it is nobody's name.
pub const WALLET_JOB: &str = "-wallet";
/// `names setup --shield=0` makes the wallet and its two accounts and moves
/// nothing, so it never proves. It may first catch up with the chain.
const SETUP_PATIENCE: Duration = Duration::from_secs(180);
/// What `names setup` moves to the private account unless told otherwise (its
/// own default): a few names' deposits and private changes. On LEZ 0.4 each
/// private transaction reserves its fee in the proof, about 5,400,000 at the lowest
/// base fees, and an account that can't cover it can't act.
pub const DEFAULT_SHIELD: &str = "50000000";

/// `names setup --shield=<amount>`: the wallet and its accounts, and, with an
/// amount above zero and that much in the public account, that much moved to
/// the private account. Empty is the CLI's default, 50,000,000.
pub fn setup_args(shield: &str) -> Result<Vec<String>, String> {
    let typed = shield.trim();
    // 0 (or 00) only makes the accounts; anything else is an amount like every other.
    let shield = if typed.is_empty() {
        DEFAULT_SHIELD.to_owned()
    } else if typed.bytes().all(|b| b == b'0') {
        "0".to_owned()
    } else {
        amount_text(typed)?
    };
    Ok(vec!["setup".to_owned(), format!("--shield={shield}")])
}

/// What `names setup` printed: `{public, private, phrase}`. `phrase` is the
/// new wallet's recovery phrase, or null when the wallet already existed (the
/// CLI prints it only when it makes one). Every part is checked: an account
/// must parse, and a phrase is 12 to 24 words of a-z.
pub fn parse_setup(output: &str) -> Value {
    let account = |prefix: &str, kind: &str| {
        output.lines().map(str::trim).find_map(|line| {
            let rest = line.strip_prefix(prefix)?.trim_start();
            let id = rest.strip_prefix(kind)?.split_whitespace().next()?;
            registry::parse_account(id).ok().map(|id| registry::account_text(&id))
        })
    };
    let mut lines = output.lines().map(str::trim);
    let phrase = lines
        .by_ref()
        .find(|line| line.contains("the only way to get the wallet back"))
        .and_then(|_| lines.find(|line| !line.is_empty()))
        .filter(|line| {
            let words: Vec<&str> = line.split(' ').collect();
            (12..=24).contains(&words.len()) && words.iter().all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()))
        })
        .map(str::to_owned);
    json!({
        "public": account("public account", "Public/"),
        "private": account("private account", "Private/"),
        "phrase": phrase,
    })
}

/// Makes the CLI's wallet, if there is none, and its public and private
/// accounts, moving nothing (`names setup --shield=0`). Waits for it.
/// Returns `parse_setup`'s `{public, private, phrase}`.
///
/// The output is held only in memory and never written to a log: a new
/// wallet's recovery phrase is in it. If the CLI fails after making the
/// wallet, the phrase is still returned (with `problem` saying what went
/// wrong), since it can't be shown again.
/// `names claim`: takes back a name held on the earlier chain, for free. `snapshot`
/// is the snapshot file the registry's claims list was made from; the CLI checks it
/// against the registry's settings.
pub fn claim_args(name: &str, snapshot: &Path) -> Result<Vec<String>, String> {
    let snapshot = snapshot.to_str().ok_or("the snapshot's path is not text")?;
    Ok(vec!["claim".to_owned(), format!("--snapshot={snapshot}"), "--".to_owned(), registry::parse_name(name)?])
}

/// Fetches the snapshot at `url`, a static file, at most `MAX_SNAPSHOT` bytes.
pub fn fetch_snapshot(url: &str, wait: Duration) -> Result<Vec<u8>, String> {
    crate::served::blocking("cli::fetch_snapshot");
    let reply = ureq::get(url)
        .timeout(wait.clamp(Duration::from_secs(1), Duration::from_secs(30)))
        .call()
        .map_err(|error| format!("could not fetch the list of names from the earlier chain: {error}"))?;
    let mut body = Vec::new();
    Read::read_to_end(&mut Read::take(reply.into_reader(), MAX_SNAPSHOT + 1), &mut body)
        .map_err(|error| format!("the list of names broke off: {error}"))?;
    if body.len() as u64 > MAX_SNAPSHOT {
        return Err("the list of names is larger than any snapshot".to_owned());
    }
    Ok(body)
}

/// Words that say a wallet could not be read, as the CLI puts it (`OLD_WALLET`).
pub(crate) const OLD_WALLET: &str = "does not load on 0.4";

/// Whether the wallet is one from before LEZ 0.4, which the CLI can't open.
pub fn wallet_is_old(setup: &Setup) -> bool {
    run_capture(setup, vec!["module".to_owned(), "accounts".to_owned()], VERSION_PATIENCE)
        .is_ok_and(|(code, _, err)| code != Some(0) && err.contains(OLD_WALLET))
}

/// Brings a wallet that no longer opens back from its recovery phrase: `{public:
/// [..], private, moved: [..]}`. The old files stay beside the new ones. The phrase
/// goes over standard input, and neither it nor anything printed reaches a log.
pub fn run_restore_wallet(setup: &Setup, phrase: &str) -> Result<Value, String> {
    let phrase = phrase.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = phrase.split(' ').count();
    if !(12..=24).contains(&words) || !phrase.bytes().all(|b| b.is_ascii_lowercase() || b == b' ') {
        return Err("a recovery phrase is 12 to 24 words".to_owned());
    }
    let output = run_with_input(setup, vec!["module".to_owned(), "restore".to_owned()], &format!("{phrase}\n"), SETUP_PATIENCE)?;
    // The tool's prompt ("Input recovery phrase: ") has no line end, so its answer follows on the
    // same line.
    let line = last_line(&output);
    let answer = line.find('{').map_or(line, |at| &line[at..]);
    serde_json::from_str(answer).map_err(|_| "the names CLI restored the wallet but didn't say its accounts".to_owned())
}

pub fn run_create_wallet(setup: &Setup) -> Result<Value, String> {
    let (code, out, err) = run_capture(setup, setup_args("0")?, SETUP_PATIENCE)?;
    let mut made = parse_setup(&out);
    // Only stderr explains a failure: stdout may end with the phrase.
    let why = || {
        let first = err.lines().map(str::trim).find(|line| line.starts_with("Error:")).unwrap_or_else(|| last_line(&err));
        let first = first.trim_start_matches("Error:").trim();
        if first.is_empty() { "the names CLI stopped without saying why".to_owned() } else { format!("the names CLI failed: {first}") }
    };
    if code != Some(0) {
        if made["phrase"].is_string() {
            made["problem"] = Value::from(why());
            return Ok(made);
        }
        return Err(why());
    }
    if made["public"].is_null() || made["private"].is_null() {
        return Err("the names CLI made the wallet but didn't say its accounts; open the wallet again in a moment".to_owned());
    }
    Ok(made)
}

/// How a `names setup` job that moves tokens to private ended, from its log:
/// `{moved, problem}`. The CLI exits 0 without moving anything when the
/// public account holds too little, and says so.
pub fn shield_outcome(log: &str, done: bool) -> Value {
    if let Some(line) = log.lines().find(|line| line.contains("send it at least")) {
        // The CLI groups these figures (5,000,000) since 0.15.x; older ones wrote 5000000.
        let word_after = |key: &str| {
            let (_, rest) = line.split_once(key)?;
            let figure: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(char::is_ascii_digit).collect();
            (!figure.is_empty()).then_some(figure)
        };
        let (holds, needs) = (word_after(" holds "), word_after("at least "));
        let problem = match (holds, needs) {
            (Some(holds), Some(needs)) => format!(
                "Your public account holds {}, and moving to private needs at least {}. Get more tokens, then try again.",
                group(&holds),
                group(&needs)
            ),
            _ => "Your public account doesn't hold enough yet. Get more tokens, then try again.".to_owned(),
        };
        return json!({ "moved": false, "problem": problem });
    }
    if done {
        // The "moving ..." line can scroll out of the log's tail behind the wallet's
        // "Stored persistent accounts" lines; "ready:" ends a setup that moved.
        return json!({ "moved": log.contains("moving ") || log.contains("ready: "), "problem": null });
    }
    json!({ "moved": false, "problem": job_problem("shield", log) })
}

/// Digits grouped in threes: 5000000 is 5,000,000.
fn group(digits: &str) -> String {
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The CLI wallet's default private account, as `names setup` saved it.
pub fn default_private(setup: &Setup) -> Result<String, String> {
    saved_account(&setup.wallet, "private").ok_or_else(|| "your wallet has no private account yet; create your wallet first (Create my wallet)".to_owned())
}

/// An account `names setup` saved in the wallet's `names.json`, checked.
pub fn saved_account(wallet: &Path, which: &str) -> Option<String> {
    let saved: Value = std::fs::read_to_string(wallet.join("names.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    saved[which]
        .as_str()
        .and_then(|account| registry::parse_account(account).ok())
        .map(|account| registry::account_text(&account))
}

/// What the person calls the wallet's accounts (`names.json` `labels`), by `Public/<id>`.
pub fn account_labels(wallet: &Path) -> std::collections::BTreeMap<String, String> {
    let saved: Value = std::fs::read_to_string(wallet.join("names.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null);
    let labels = saved["labels"].as_object().cloned().unwrap_or_default();
    labels.into_iter().filter_map(|(account, label)| Some((account, account_label(label.as_str()?).ok()?))).collect()
}

/// The wallet's per-token public accounts saved in `names.json` (`token_accounts`), checked:
/// `{ "<definition>": "Public/<account>" }`. Empty when none are recorded.
pub fn token_accounts(wallet: &Path) -> serde_json::Map<String, Value> {
    let saved: Value = std::fs::read_to_string(wallet.join("names.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let mut out = serde_json::Map::new();
    if let Some(entries) = saved["token_accounts"].as_object() {
        for (def, account) in entries {
            if let (Ok(def_id), Some(acct_text)) = (registry::parse_account(def), account.as_str()) {
                let bare = acct_text.trim().strip_prefix("Public/").unwrap_or(acct_text.trim());
                if let Ok(acct_id) = registry::parse_account(bare) {
                    out.insert(
                        registry::account_text(&def_id),
                        Value::from(format!("Public/{}", registry::account_text(&acct_id))),
                    );
                }
            }
        }
    }
    out
}

// ── Paying an account ───────────────────────────────────────────────────

/// Who a payment goes to: a name, a public account written `Public/<account id>`,
/// a bare 66-hex initial key, or a legacy `lezpay:<id>+<66-hex>` address. Delegates to the
/// shared [`crate::pay_address::parse_recipient`] parser.
#[derive(Debug, PartialEq, Eq)]
pub enum PayTo {
    Name(String),
    Account(String),
    InitialKey { account: String, key: String },
    PayAddress { account: String, key: String },
}

pub fn pay_to(to: &str) -> Result<PayTo, String> {
    match crate::pay_address::parse_recipient(to)? {
        crate::pay_address::Recipient::Name(name) => Ok(PayTo::Name(name)),
        crate::pay_address::Recipient::PublicAccount(id) => Ok(PayTo::Account(registry::account_text(&id))),
        crate::pay_address::Recipient::InitialKey(addr) => Ok(PayTo::InitialKey {
            account: addr.account_id_text(),
            key: addr.initial_key_hex(),
        }),
        crate::pay_address::Recipient::PayAddress(addr) => Ok(PayTo::PayAddress {
            account: addr.account_id_text(),
            key: addr.initial_key_hex(),
        }),
    }
}

/// `names wallet auth-transfer send` from the explicit account `from_account` (bare base58 ID)
/// to the public account `to` (`Public/<id>`, a bare 66-hex initial key, or legacy `lezpay:<id>+<66-hex>`).
/// A bare initial key always pays by `--to-initial-key` alone (LEZ v0.4.1 refuses `--to` with `--to-initial-key`).
/// `seen`: whether the chain has seen the account (for legacy `lezpay:`, a seen account is named by `--to`).
pub fn pay_account_args_from(from_account: &str, to: &str, amount: &str, from_private: bool, seen: bool) -> Result<Vec<String>, String> {
    let (to, initial_key, always_key) = match pay_to(to)? {
        PayTo::Account(to) => (to, None, false),
        PayTo::InitialKey { account, key } => (account, Some(key), true),
        PayTo::PayAddress { account, key } => (account, Some(key), false),
        PayTo::Name(_) => return Err("that is a name; pay it as a name".to_owned()),
    };
    let amount = amount_text(amount)?;
    let from = if from_private {
        format!("Private/{from_account}")
    } else {
        if from_account == to {
            return Err("that's your own public account".to_owned());
        }
        format!("Public/{from_account}")
    };
    let mut args = vec!["wallet".to_owned(), "auth-transfer".to_owned(), "send".to_owned(), format!("--from={from}")];
    args.extend(crate::pay_address::transfer_recipient_args(&to, initial_key.as_deref().filter(|_| always_key || !seen)));
    args.push(format!("--amount={amount}"));
    Ok(args)
}

/// `names wallet auth-transfer send` to the public account `to` (written
/// `Public/<id>` or `lezpay:<id>+<66-hex>`) from the wallet's default public
/// account, or with `from_private` its private one. When a payment address is
/// given, `--to-initial-key=<key>` is included so an unseen LEZ v0.4.1 account
/// can be credited on its first payment.
/// `seen`: whether the chain has seen the account (then it is named by `--to`, even when a
/// payment address was given; LEZ v0.4.1 refuses `--to` with `--to-initial-key`).
pub fn pay_account_args(setup: &Setup, to: &str, amount: &str, from_private: bool, seen: bool) -> Result<Vec<String>, String> {
    pay_to(to)?;
    amount_text(amount)?;
    let from = if from_private { default_private(setup)? } else { default_public(setup)? };
    pay_account_args_from(&from, to, amount, from_private, seen)
}

// ── Tokens (`names token`, docs/wallet/TOKENS.md) ───────────────────────

/// `names token list` catches the wallet up with the chain first, for its
/// private accounts' notes, then reads each public account and definition.
const TOKEN_LIST_PATIENCE: Duration = Duration::from_secs(150);
/// `names module token info` reads one account from the chain.
const TOKEN_INFO_PATIENCE: Duration = Duration::from_secs(30);
/// The longest token name shown; the prototype program allows 64 bytes.
const MAX_TOKEN_NAME: usize = 64;
/// Most rows of holdings or pending credits believed from one answer.
const MAX_TOKEN_ROWS: usize = 256;

/// The flag naming the token program. `names token` has none built in, and
/// the module passes its own, so the app never shows one program and sends
/// with another.
fn token_program_arg(program: &registry::AccountId) -> String {
    format!("--token-program={}", registry::account_text(program))
}

/// A token's definition, written as its account ID.
pub fn token_definition(definition: &str) -> Result<registry::AccountId, String> {
    let definition = definition.trim();
    let id = registry::parse_account(definition).map_err(|_| "that isn't a token: a token is written as its definition's account ID".to_owned())?;
    if id == registry::NATIVE_TOKEN {
        return Err("that is the native token, LEZ; pay it from Pay".to_owned());
    }
    Ok(id)
}

/// Who a token goes to, written as `names token send --to` takes it: a name,
/// `Public/<id>`, or one of this wallet's own `Private/<id>`. A bare ID is
/// refused, as for a payment, so an ID is never taken for a name.
pub fn token_to(to: &str) -> Result<String, String> {
    let to = to.trim();
    if let Some(id) = to.strip_prefix("Private/") {
        return registry::parse_account(id)
            .ok()
            .filter(|_| !id.contains('/') && !id.contains(char::is_whitespace))
            .map(|id| format!("Private/{}", registry::account_text(&id)))
            .ok_or_else(|| "that isn't a private account; it's Private/ and then the account ID".to_owned());
    }
    match pay_to(to)? {
        PayTo::Name(name) => Ok(name),
        PayTo::Account(id) => Ok(format!("Public/{id}")),
        // A token goes to the derived account (its initial key is native LEZ's concern).
        PayTo::InitialKey { account, .. } | PayTo::PayAddress { account, .. } => Ok(format!("Public/{account}")),
    }
}

/// Which account a `names token send` spends from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSendFrom {
    /// The wallet's main private account (`--from=private`).
    Private,
    /// The wallet's main public account (`--from=public`), used on non-official / legacy programs.
    SetupPublic,
    /// Official token program automatic path (omit `--from`): spends from the wallet's
    /// per-token account and tops it up from the main account's receive address (ATA).
    OfficialAuto,
    /// One specific public account (`--from=Public/<id>`): spends strictly from that account.
    PublicAccount(registry::AccountId),
}

/// What `cli_token_send`'s `definition` parameter names: either a plain definition
/// (`"<def>"` or `"<program>/<def>"`) or a JSON object `{"definition", "program"?, "from"?}`
/// where `from` is `"auto"` (official token account + ATA top-up) or `"Public/<id>"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSendTarget {
    pub program: Option<registry::AccountId>,
    pub definition: String,
    pub from_auto: bool,
    pub from_public: Option<registry::AccountId>,
}

pub fn parse_token_send_target(input: &str) -> Result<TokenSendTarget, String> {
    let trimmed = input.trim();
    if trimmed.starts_with('{') {
        let asked: Value = serde_json::from_str(trimmed).map_err(|_| "that token send request couldn't be read".to_owned())?;
        let def_raw = asked["definition"].as_str().ok_or("a token definition is required")?.trim();
        let (from_def_program, def_part) = crate::provider::transfer_asset_program(def_raw)?;
        let explicit_program = match asked["program"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            Some(text) => Some(registry::parse_account(text).map_err(|_| {
                format!("the token program is a program ID (base58); {} is not", crate::provider::clean_text(text, 40))
            })?),
            None => from_def_program,
        };
        let (from_auto, from_public) = match asked["from"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            None => (false, None),
            Some(s) if s.eq_ignore_ascii_case("auto") => (true, None),
            Some(s) => {
                let (private, id) = crate::provider::account_ref(s)?;
                if private {
                    return Err("choose a public account here, or send privately with from_private".to_owned());
                }
                (false, Some(id))
            }
        };
        return Ok(TokenSendTarget {
            program: explicit_program,
            definition: def_part.trim().to_owned(),
            from_auto,
            from_public,
        });
    }
    let (program, def_part) = crate::provider::transfer_asset_program(input)?;
    Ok(TokenSendTarget {
        program,
        definition: def_part.trim().to_owned(),
        from_auto: false,
        from_public: None,
    })
}

/// Chooses [`TokenSendFrom`] for a token send given the parsed target, whether it is private,
/// and whether the token program is the network's official one (`call_token_program`).
pub fn choose_token_send_from(target: &TokenSendTarget, from_private: bool, official: bool) -> Result<TokenSendFrom, String> {
    if from_private {
        if target.from_auto || target.from_public.is_some() {
            return Err("a private token send can't also name a public source account".to_owned());
        }
        return Ok(TokenSendFrom::Private);
    }
    if let Some(account) = target.from_public {
        return Ok(TokenSendFrom::PublicAccount(account));
    }
    if target.from_auto {
        if !official {
            return Err("receive-address top-up is only on the network's own token program".to_owned());
        }
        return Ok(TokenSendFrom::OfficialAuto);
    }
    if official {
        Ok(TokenSendFrom::OfficialAuto)
    } else {
        Ok(TokenSendFrom::SetupPublic)
    }
}

/// `names token send`: `amount` of `definition` to `to`, from an explicit [`TokenSendFrom`].
pub fn token_send_args_from(
    program: &registry::AccountId,
    definition: &str,
    amount: &str,
    to: &str,
    from: TokenSendFrom,
    to_public: bool,
) -> Result<Vec<String>, String> {
    let definition = token_definition(definition)?;
    let amount = amount_text(amount)?;
    let to = token_to(to)?;
    let mut args = vec![
        token_program_arg(program),
        "token".to_owned(),
        "send".to_owned(),
        format!("--to={to}"),
    ];
    match from {
        TokenSendFrom::Private => args.push("--from=private".to_owned()),
        TokenSendFrom::SetupPublic => args.push("--from=public".to_owned()),
        TokenSendFrom::OfficialAuto => {}
        TokenSendFrom::PublicAccount(id) => args.push(format!("--from=Public/{}", registry::account_text(&id))),
    }
    if to_public && !to.contains('/') {
        args.push("--public".to_owned());
    }
    args.extend(["--".to_owned(), registry::account_text(&definition), amount]);
    Ok(args)
}

/// `names token send`: `amount` of `definition` to `to`, from the wallet's
/// main private account (`from_private`) or its main public one. To a name it
/// goes to the name's private receiving keys unless `to_public` (or the name
/// has only a public account). Everything is checked here first.
pub fn token_send_args(
    program: &registry::AccountId,
    definition: &str,
    amount: &str,
    to: &str,
    from_private: bool,
    to_public: bool,
) -> Result<Vec<String>, String> {
    token_send_args_from(
        program,
        definition,
        amount,
        to,
        if from_private { TokenSendFrom::Private } else { TokenSendFrom::SetupPublic },
        to_public,
    )
}

/// `names token receive`: takes every token credit waiting for this wallet's
/// private keys, one proven transaction each.
pub fn token_receive_args(program: &registry::AccountId) -> Vec<String> {
    vec![token_program_arg(program), "token".to_owned(), "receive".to_owned()]
}

/// Text from a token's definition, which whoever made the token wrote:
/// control and direction-changing characters can't reorder what the person reads.
fn token_text(value: &Value) -> Value {
    value.as_str().map_or(Value::Null, |text| Value::from(crate::provider::clean_text(text, MAX_TOKEN_NAME)))
}

/// A decimal amount as the CLI printed it, or None.
fn token_digits(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty() && text.len() <= 39 && text.bytes().all(|b| b.is_ascii_digit())).map(str::to_owned)
}

/// `names token list --json` read back: `{holdings: [{account, account_kind,
/// definition, name, balance}], by_definition: [{definition, name, token_account,
/// token_account_balance, ata, ata_balance, other}], pending: [{position, definition,
/// name, amount, to}]}`, each row checked, accounts written `Public/<id>` or `Private/<id>`.
pub fn parse_token_list(output: &str) -> Result<Value, String> {
    let answer: Value = serde_json::from_str(last_line(output)).map_err(|_| "the names CLI's token list did not decode".to_owned())?;
    let rows = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default().iter().take(MAX_TOKEN_ROWS).cloned().collect::<Vec<_>>();
    let id = |value: &Value| value.as_str().and_then(|text| registry::parse_account(text).ok()).map(|id| registry::account_text(&id));
    let parse_holding = |row: &Value| -> Option<Value> {
        let (private, account) = crate::provider::account_ref(row["account"].as_str()?).ok()?;
        Some(json!({
            "account": crate::provider::account_written(private, &account),
            "account_kind": if private { "private" } else { "public" },
            "definition": id(&row["definition"])?,
            "name": token_text(&row["name"]),
            "balance": token_digits(&row["balance"])?,
        }))
    };
    let holdings: Vec<Value> = rows("holdings").iter().filter_map(&parse_holding).collect();
    let by_definition: Vec<Value> = rows("by_definition")
        .iter()
        .filter_map(|row| {
            let definition = id(&row["definition"])?;
            let token_account = row["token_account"]
                .as_str()
                .and_then(|text| crate::provider::account_ref(text).ok())
                .filter(|(private, _)| !*private)
                .map(|(_, account)| crate::provider::account_written(false, &account));
            let token_account_balance = token_digits(&row["token_account_balance"]).unwrap_or_else(|| "0".to_owned());
            let ata = row["ata"]
                .as_str()
                .map(|text| text.trim().strip_prefix("Public/").unwrap_or(text.trim()))
                .and_then(|text| registry::parse_account(text).ok())
                .map(|account| format!("Public/{}", registry::account_text(&account)));
            let ata_balance = token_digits(&row["ata_balance"]).unwrap_or_else(|| "0".to_owned());
            let other: Vec<Value> = row["other"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .take(MAX_TOKEN_ROWS)
                .filter_map(&parse_holding)
                .collect();
            Some(json!({
                "definition": definition,
                "name": token_text(&row["name"]),
                "token_account": token_account,
                "token_account_balance": token_account_balance,
                "ata": ata,
                "ata_balance": ata_balance,
                "other": other,
            }))
        })
        .collect();
    let pending: Vec<Value> = rows("pending")
        .iter()
        .filter_map(|row| {
            Some(json!({
                "position": row["position"].as_u64()?,
                "definition": id(&row["definition"])?,
                "name": token_text(&row["name"]),
                "amount": token_digits(&row["amount"])?,
                "to": format!("Private/{}", id(&row["to"])?),
            }))
        })
        .collect();
    Ok(json!({ "holdings": holdings, "by_definition": by_definition, "pending": pending }))
}

/// Runs `names token list --json`: what every account of the wallet holds,
/// and the credits waiting to be received.
pub fn run_token_list(setup: &Setup, program: &registry::AccountId) -> Result<Value, String> {
    setup.wallet_ready()?;
    let args = vec![token_program_arg(program), "token".to_owned(), "list".to_owned(), "--json".to_owned()];
    parse_token_list(&run_text(setup, args, TOKEN_LIST_PATIENCE)?)
}

/// Runs `names module token info`: `{definition, name, supply, authority}`.
pub fn run_token_info(setup: &Setup, program: &registry::AccountId, definition: &registry::AccountId) -> Result<Value, String> {
    let args = vec![
        token_program_arg(program),
        "module".to_owned(),
        "token".to_owned(),
        "info".to_owned(),
        "--".to_owned(),
        registry::account_text(definition),
    ];
    let answer: Value = serde_json::from_str(last_line(&run_text(setup, args, TOKEN_INFO_PATIENCE)?))
        .map_err(|_| "the names CLI's token info did not decode".to_owned())?;
    let supply = token_digits(&answer["supply"]).ok_or("the names CLI gave no token supply")?;
    let authority = answer["authority"].as_str().and_then(|text| registry::parse_account(text).ok()).map(|id| registry::account_text(&id));
    Ok(json!({
        "definition": registry::account_text(definition),
        "name": token_text(&answer["name"]),
        "supply": supply,
        "authority": authority,
    }))
}

/// What a finished token job printed: the last transaction it sent and the
/// block it was applied in, how many were applied, and whether there was
/// nothing to receive.
pub fn token_outcome(log: &str) -> Value {
    let tx = log.lines().rev().find_map(|line| line.trim().strip_prefix("submitted ")).map(str::trim);
    let blocks: Vec<u64> = log.lines().filter_map(|line| line.trim().strip_prefix("applied in block ")?.trim().parse().ok()).collect();
    json!({
        "tx": tx,
        "block": blocks.last(),
        "applied": blocks.len(),
        "nothing": log.lines().any(|line| line.trim() == "nothing to receive"),
    })
}

/// The block a job's last transaction landed in, from the tool's "applied in block N",
/// "paid in block N" or the LEZ wallet's "Transaction is included in block N".
pub fn landed_block(log: &str) -> Option<u64> {
    log.lines().rev().find_map(|line| {
        let line = line.trim();
        ["applied in block ", "paid in block ", "Transaction is included in block "]
            .iter()
            .find_map(|lead| line.strip_prefix(lead))
            .and_then(|rest| rest.trim().trim_end_matches('.').parse().ok())
    })
}

/// Where a send of several steps stands, from its whole log (the names tool's `step i/N: …`,
/// `submitted <hash>` and `applied in block B` lines). None for a one-step send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendSteps {
    pub steps: u32,
    /// The step it is at (1-based).
    pub step: u32,
    /// That step in plain words.
    pub doing: String,
    /// How many steps are in a block.
    pub landed: u32,
    /// Whether the last step (the transfer itself) was sent. False: nothing went to the recipient.
    pub transfer_sent: bool,
    /// The hash sent in the current step that is in no block yet.
    pub waiting: Option<String>,
    /// Plain split explanation when the token account already held part of the send (0.23.9 R2 H-b).
    pub split: Option<String>,
}

pub fn send_steps(log: &str) -> Option<SendSteps> {
    let mut found: Option<SendSteps> = None;
    let mut split: Option<String> = None;
    for line in log.lines().map(str::trim) {
        if line.starts_with("Your token account holds ") {
            let clean = crate::text::clean_remote(line, 200);
            if !clean.is_empty() {
                split = Some(clean.clone());
                if let Some(at) = found.as_mut() {
                    at.split = Some(clean);
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("step ") {
            let Some((count, what)) = rest.split_once(": ") else { continue };
            let Some((step, steps)) = count.split_once('/') else { continue };
            let (Ok(step), Ok(steps)) = (step.parse::<u32>(), steps.parse::<u32>()) else { continue };
            if steps < 2 || step == 0 || step > steps {
                continue;
            }
            let landed = found.as_ref().map_or(0, |at| at.landed);
            found = Some(SendSteps {
                steps,
                step,
                doing: send_step_words(what),
                landed,
                transfer_sent: false,
                waiting: None,
                split: split.clone(),
            });
        } else if let Some(at) = found.as_mut() {
            if let Some(hash) = line.strip_prefix("submitted ") {
                at.waiting = Some(hash.trim().to_owned());
                if at.step == at.steps {
                    at.transfer_sent = true;
                }
            } else if line.starts_with("applied in block ") {
                at.landed = at.landed.saturating_add(1);
                at.waiting = None;
            }
        }
    }
    found
}

/// Inserts thousands separators into a leading ungrouped integer (`"999800 NAMES"` -> `"999,800 NAMES"`,
/// `"10000.5 TKNA"` -> `"10,000.5 TKNA"`), leaving already-grouped or non-numeric strings as is.
fn group_leading_amount(text: &str) -> String {
    let trimmed = text.trim();
    let end = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if end < 4 {
        return trimmed.to_owned();
    }
    let (head, tail) = trimmed.split_at(end);
    if tail.starts_with(',') {
        return trimmed.to_owned();
    }
    let Ok(value) = head.parse::<u128>() else { return trimmed.to_owned() };
    format!("{}{tail}", crate::provider_private::grouped(value))
}

/// A send step in plain words, from the names tool's description of it (`describe_send_step`).
pub fn send_step_words(what: &str) -> String {
    let what = what.trim();
    if let Some(rest) = what.strip_prefix("move ") {
        let amount = rest.split(" from ATA").next().unwrap_or("").split(" (").next().unwrap_or("").trim();
        let amount = group_leading_amount(&crate::text::clean_remote(amount, 60));
        return format!("moving {amount} from your receive address into your token account");
    }
    if what.starts_with("initialize token account") {
        return "setting up your token account".to_owned();
    }
    if what.starts_with("create recipient ATA") {
        return "setting up the recipient's receive address".to_owned();
    }
    if what.starts_with("transfer ") {
        return "the transfer".to_owned();
    }
    "a preparing step".to_owned()
}

/// [`send_steps`] as the job's `send` field, or null.
pub fn send_steps_json(log: &str) -> Value {
    send_steps(log).map_or(Value::Null, |at| {
        json!({
            "steps": at.steps,
            "step": at.step,
            "doing": at.doing,
            "landed": at.landed,
            "transfer_sent": at.transfer_sent,
            "waiting": at.waiting,
            "split": at.split,
        })
    })
}

/// The accounts a send changed, from the names tool's `touches Public/<id> …` lines.
pub fn touched_accounts(log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in log.lines().map(str::trim) {
        let Some(rest) = line.strip_prefix("touches ") else { continue };
        for word in rest.split_whitespace() {
            let known = word.strip_prefix("Public/").is_some_and(|id| registry::parse_account(id).is_ok());
            if known && !out.iter().any(|had| had == word) {
                out.push(word.to_owned());
            }
        }
    }
    out
}

/// Whether a `names receive` run claimed nothing: it said so ("nothing to receive", or
/// "nothing worth claiming" when every credit was worth less than claiming it).
pub fn claimed_nothing(log: &str) -> bool {
    log.lines().map(str::trim).any(|line| line == "nothing to receive" || line == "nothing worth claiming")
}

/// What a `names receive` run claimed, from its log: the private account that paid the fee
/// (`fee paid from Private/<id>`) and each claim that landed, `(Private/<id>, amount)`, from
/// `receiving N into Private/<id>` followed by `received in block …`.
pub fn parse_claims(log: &str) -> (Option<String>, Vec<(String, u128)>) {
    let mut payer = None;
    let mut claims = Vec::new();
    let mut going: Option<(String, u128)> = None;
    for line in log.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("receiving ") {
            let mut words = rest.split_whitespace();
            let amount = words.next().and_then(|amount| amount.parse::<u128>().ok());
            let into = words.nth(1).map(|to| to.trim_end_matches(';'));
            going = amount.zip(into.filter(|to| to.starts_with("Private/") && registry::parse_account(to).is_ok())).map(|(amount, to)| (to.to_owned(), amount));
        } else if line.starts_with("received in block ") {
            claims.extend(going.take());
        } else if let Some(account) = line.strip_prefix("fee paid from ") {
            if account.starts_with("Private/") && registry::parse_account(account).is_ok() {
                payer = Some(account.to_owned());
            }
        }
    }
    (payer, claims)
}

/// What a `names receive` run left waiting, from its log: `(Private/<id>, amount)` for each
/// `left waiting: N to Private/<id>: …` line, whether it was worth less than claiming it, its
/// payer couldn't also pay for it, or the run stopped before it. A fee's refund is not a
/// payment left waiting: the claims' payer sweeps its own refunds into its next proof, so
/// one listed before the claims may be spent by them (`names balance` tells refunds apart).
pub fn parse_left(log: &str) -> Vec<(String, u128)> {
    log.lines()
        .map(str::trim)
        .filter_map(|line| {
            let rest = line.strip_prefix("left waiting: ")?;
            if rest.contains(", a fee's refund") {
                return None;
            }
            let mut words = rest.split_whitespace();
            let amount = words.next()?.parse::<u128>().ok()?;
            let to = words.nth(1)?.trim_end_matches([':', ',']);
            (to.starts_with("Private/") && registry::parse_account(to).is_ok()).then(|| (to.to_owned(), amount))
        })
        .collect()
}

/// The transaction a finished job sent, from its log: the last `submitted <hash>` (names CLI) or
/// `Transaction hash is <hash>` (the LEZ wallet's transfer) line whose hash is 64 hex characters,
/// lower case. Not `submitted deposit …` (a Logos Blockchain deposit, told on its own).
pub fn job_tx_hash(log: &str) -> Option<String> {
    log.lines().rev().find_map(|line| {
        let line = line.trim();
        let hash = line.strip_prefix("submitted ").or_else(|| line.strip_prefix("Transaction hash is "))?.trim();
        let hash = hash.strip_prefix("0x").unwrap_or(hash);
        (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    })
}

/// Whether a job's log says the names tool (or the LEZ wallet inside it) stopped waiting for a
/// change it had sent, which may still land: 0.21.20's "not seen yet", an older tool's "was not
/// applied: it was not in a block" / "in no block" (the proving tool Basecamp downloads is 0.21.0),
/// or the LEZ wallet's "not found in preconfigured amount of blocks". A revert ran and was
/// charged: never this.
pub fn not_seen_yet(log: &str) -> bool {
    !log.contains("reverted")
        && ["not seen yet", "still checking", "not found in preconfigured amount of blocks", "not in a block", "in no block", "was not included", "not found in a block"]
            .iter()
            .any(|mark| log.contains(mark))
}

/// The fee lines a CLI run printed (`cli/src/fees.rs` in the names CLI): `{about, at_most,
/// paid}`, decimal text, or null if it printed none. A run that sent several changes
/// prints one estimate and one fee paid for each; they are added up. `paid` is null
/// until a change has applied, and when the CLI could not tell it.
pub fn parse_fee(log: &str) -> Value {
    let mut about: Option<u128> = None;
    let mut at_most: Option<u128> = None;
    let mut paid: Option<u128> = None;
    let add = |sum: &mut Option<u128>, text: &str| {
        if let Ok(amount) = text.trim().parse::<u128>() {
            *sum = Some(sum.unwrap_or(0).saturating_add(amount));
        }
    };
    for line in log.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("fee paid: ") {
            add(&mut paid, rest);
        } else if let Some(rest) = line.strip_prefix("fee: about ") {
            let Some((first, rest)) = rest.split_once(", at most ") else { continue };
            let most = rest.split_whitespace().next().unwrap_or_default();
            if first.trim().parse::<u128>().is_ok() && most.parse::<u128>().is_ok() {
                add(&mut about, first);
                add(&mut at_most, most);
            }
        }
    }
    if about.is_none() && paid.is_none() {
        return Value::Null;
    }
    let text = |amount: Option<u128>| amount.map_or(Value::Null, |amount| Value::from(amount.to_string()));
    json!({ "about": text(about), "at_most": text(at_most), "paid": text(paid) })
}

/// A nickname for an account, trimmed: at most [`MAX_LABEL`] characters on one line.
pub fn account_label(label: &str) -> Result<String, String> {
    let label = label.trim();
    if label.chars().count() > MAX_LABEL {
        return Err(format!("a nickname is at most {MAX_LABEL} characters"));
    }
    if label.chars().any(char::is_control) {
        return Err("a nickname is one line of text".to_owned());
    }
    Ok(label.to_owned())
}

/// The CLI's JSON answer: its last line.
fn answer(output: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(last_line(output)).map_err(|_| format!("the names CLI's {what} did not decode"))
}

/// An `account-list` entry as the CLI gave it, checked: `{account, kind, label, balance,
/// default, public_key, npk}`. `npk` (hex, private accounts only, null from a CLI too old to
/// give it) is the key a name's profile publishes to be paid there.
fn account_entry(entry: &Value) -> Result<Value, String> {
    let account = entry["account"].as_str().ok_or("an account without an ID")?;
    let (private, id) = crate::provider::account_ref(account)?;
    let digits = |value: &Value| value.as_str().filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).map(str::to_owned);
    let hex64 = |value: &Value| value.as_str().filter(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_ascii_lowercase);
    let hex66 = |value: &Value| value.as_str().filter(|key| key.len() == 66 && key.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_ascii_lowercase);
    let key = if private { None } else { hex66(&entry["public_key"]) };
    let payment_address = key
        .as_deref()
        .and_then(|k| crate::pay_address::encode_from_key_hex(k, Some(&id)).ok());
    let npk = hex64(&entry["npk"]);
    Ok(json!({
        "account": crate::provider::account_written(private, &id),
        "kind": if private { "private" } else { "public" },
        "label": entry["label"].as_str().and_then(|label| account_label(label).ok()).filter(|label| !label.is_empty()),
        "balance": digits(&entry["balance"]),
        "default": entry["default"] == true,
        "public_key": key,
        "payment_address": payment_address,
        "npk": if private { npk } else { None },
    }))
}

/// How long a call waits for a slow read (the CLI catching the wallet up with the chain)
/// before it answers that the read goes on: the host gives a call 20 s.
#[cfg(not(test))]
const CALL_WAIT: Duration = Duration::from_secs(12);
#[cfg(test)]
const CALL_WAIT: Duration = Duration::from_secs(5);
/// A call's whole time for one wallet read: the CLI's run and the module's own checks of
/// what it printed, inside the host's 20 s (balance-probe-after-12s-wait-exceeds-host-timeout).
#[cfg(not(test))]
pub const CALL_BUDGET: Duration = Duration::from_secs(16);
#[cfg(test)]
pub const CALL_BUDGET: Duration = Duration::from_secs(8);
/// How long a slow read's result, nobody having taken it, still answers the next call.
const SLOW_RESULT_FRESH: Duration = Duration::from_secs(120);

/// What a call that waited `CALL_WAIT` for a slow read answers while the sequencer answers.
pub const STILL_READING: &str = "The wallet is still catching up with the chain; this answers in a moment. Try again shortly.";

/// What the CLI said: its exit code, what it printed, and what it wrote to stderr.
type CliOutput = (Option<i32>, String, String);

/// A health check of the sequencer (`getLastBlockId`) on its own thread, started with a
/// wallet read. A read that can't finish within a call is told apart by it: a wallet
/// catching up with a sequencer that answers, or a sequencer that doesn't answer
/// (still-reading-message-wrong-for-a-hung-sequencer).
pub struct Probe(std::sync::Arc<(Mutex<Option<Result<(), String>>>, std::sync::Condvar)>);

impl Probe {
    #[cfg(not(test))]
    pub fn start(sequencer: &str) -> Self {
        let probe = Probe(std::sync::Arc::new((Mutex::new(None), std::sync::Condvar::new())));
        let (slot, sequencer) = (probe.0.clone(), sequencer.to_owned());
        std::thread::spawn(move || {
            let answer = registry::sequencer_reachable(&sequencer);
            *slot.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(answer);
            slot.1.notify_all();
        });
        probe
    }

    /// Tests' sequencer is a stand-in on the test's own thread: asked there, at once.
    #[cfg(test)]
    pub fn start(sequencer: &str) -> Self {
        Probe(std::sync::Arc::new((Mutex::new(Some(registry::sequencer_reachable(sequencer))), std::sync::Condvar::new())))
    }

    /// The check's answer, waiting for it until `until` at most; None if it hasn't come.
    pub fn answer(&self, until: Instant) -> Option<Result<(), String>> {
        let (slot, ended) = &*self.0;
        let guard = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let wait = until.saturating_duration_since(Instant::now());
        let (guard, _) = ended.wait_timeout_while(guard, wait, |answer| answer.is_none()).unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.clone()
    }

    /// Why the sequencer didn't answer the check, if it didn't (waiting until `until`).
    pub fn problem(&self, until: Instant) -> Option<String> {
        self.answer(until).and_then(Result::err)
    }
}

/// A wallet read on its own thread: its result once it ends, and when; and whether a call
/// asked it to stop (the sequencer doesn't answer, so it can only hang or read wrong).
struct SlowRead {
    /// `balance_gen` of its wallet when it started: a run started before the wallet changed is
    /// never adopted after it (it finishes, and its result is dropped).
    generation: (u64, u64),
    result: Mutex<Option<(Instant, Result<CliOutput, String>)>>,
    ended: std::sync::Condvar,
    stop: std::sync::atomic::AtomicBool,
}

/// The slow reads under way or ended and not yet taken, by wallet, sequencer and command.
static SLOW_READS: Mutex<std::collections::BTreeMap<String, std::sync::Arc<SlowRead>>> = Mutex::new(std::collections::BTreeMap::new());

/// Runs the CLI with `command` for a wallet read (the first `names balance` of a wallet
/// behind the chain can take minutes) on its own thread. A call waits for it until
/// `CALL_WAIT` or `deadline`, whichever comes first. Past that it answers without it:
/// `STILL_READING` while the sequencer answers `probe`, and the read goes on, its result
/// kept for the next call; "could not reach the sequencer" when it doesn't, and the read
/// is stopped. A read that ended in an error or a failed exit is never kept for a later
/// call, which reads afresh (slow-read-error-survives-recovery).
fn run_bounded(setup: &Setup, command: Vec<String>, patience: Duration, deadline: registry::Deadline, probe: &Probe) -> Result<CliOutput, String> {
    crate::served::blocking("cli::run_bounded");
    let key = format!("{}\u{0}{}\u{0}{}\u{0}{}", setup.program.display(), setup.wallet.display(), setup.sequencer, command.join("\u{0}"));
    let read = {
        let mut reads = SLOW_READS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let generation = balance_gen(&setup.wallet);
        let unusable = reads.get(&key).is_some_and(|read| {
            read.generation != generation
                || read.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().is_some_and(|(at, result)| {
                    at.elapsed() > SLOW_RESULT_FRESH || !matches!(result, Ok((Some(0), _, _)))
                })
        });
        if unusable {
            reads.remove(&key);
        }
        reads
            .entry(key.clone())
            .or_insert_with(|| {
                let read = std::sync::Arc::new(SlowRead {
                    generation,
                    result: Mutex::new(None),
                    ended: std::sync::Condvar::new(),
                    stop: std::sync::atomic::AtomicBool::new(false),
                });
                let (setup, command, slot) = (setup.clone(), command, read.clone());
                std::thread::spawn(move || {
                    let result = feed(setup.command(command), &setup.program, "", patience, Some(&slot.stop));
                    *slot.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((Instant::now(), result));
                    slot.ended.notify_all();
                });
                read
            })
            .clone()
    };
    let forget = || {
        let mut reads = SLOW_READS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if reads.get(&key).is_some_and(|kept| std::sync::Arc::ptr_eq(kept, &read)) {
            reads.remove(&key);
        }
    };
    let wait = (Instant::now() + CALL_WAIT).min(deadline.at).saturating_duration_since(Instant::now());
    let guard = read.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (mut guard, _) = read.ended.wait_timeout_while(guard, wait, |result| result.is_none()).unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, result)) = guard.take() {
        drop(guard);
        forget();
        return result;
    }
    drop(guard);
    // The check started with the read and waits `PROBE_WAIT` at most: it has answered.
    match probe.answer(Instant::now() + Duration::from_secs(1)) {
        Some(Err(why)) => {
            read.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            forget();
            Err(why)
        }
        _ => Err(STILL_READING.to_owned()),
    }
}

/// An account as a sentence names it: `Public/CCVd…pKnk`.
pub fn short_account(account: &str) -> String {
    let (prefix, id) = account.split_once('/').unwrap_or(("", account));
    let chars: Vec<char> = id.chars().collect();
    let id = if chars.len() > 10 {
        format!("{}…{}", chars[..4].iter().collect::<String>(), chars[chars.len() - 4..].iter().collect::<String>())
    } else {
        id.to_owned()
    };
    if prefix.is_empty() { id } else { format!("{prefix}/{id}") }
}

/// Up to three accounts or names in a sentence, then how many more.
fn listed(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(3).map(String::as_str).collect();
    match items.len() {
        0..=3 => shown.join(", "),
        more => format!("{} and {} more", shown.join(", "), more - 3),
    }
}

/// A reason without its closing full stop, to go inside a sentence.
fn clause(why: &str) -> &str {
    why.trim().trim_end_matches(['.', ' '])
}

/// The public accounts among `rows` (account-list entries) whose balance is unknown: the
/// sequencer didn't give it.
fn unread_public(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .filter(|row| row["kind"] == "public" && row["balance"].is_null())
        .filter_map(|row| row["account"].as_str().map(str::to_owned))
        .collect()
}

/// What a read in which some accounts' balances are unknown says beside them.
fn unread_warning(unread: &[String], why: Option<&str>) -> Option<String> {
    if unread.is_empty() {
        return None;
    }
    let shown: Vec<String> = unread.iter().map(|account| short_account(account)).collect();
    let what = if unread.len() == 1 { "its balance shows" } else { "their balances show" };
    Some(format!(
        "The sequencer didn't give the balance of {} ({}), so {what} as unknown. Try again shortly.",
        listed(&shown),
        clause(why.unwrap_or("it didn't answer"))
    ))
}

/// The public rows that read 0 or unknown (null), read again from the sequencer by the
/// module itself, a few at a time, before `deadline`. The October CLI prints 0 for a
/// balance it could not read and exits 0, so its 0 is believed only when the sequencer says
/// so too; a row the sequencer doesn't give becomes unknown (null), and the read's own
/// reason is returned (selective-degradation-cold-read-false-arrivals,
/// balance-accounts-zeroed-with-success-on-partial-failure). An unknown row is read too, so
/// it says why in the sequencer's words, never a bare "it didn't answer", and holds what the
/// sequencer gives once it answers (cli-balance-bare-it-didnt-answer).
fn recheck_zeros(rows: &mut [Value], sequencer: &str, deadline: registry::Deadline) -> Option<String> {
    recheck_public(rows, sequencer, deadline, true)
}

/// `recheck_zeros`, for the unknown rows only (`zeros` false: a CLI whose 0 is a reading).
fn recheck_public(rows: &mut [Value], sequencer: &str, deadline: registry::Deadline, zeros: bool) -> Option<String> {
    let zeros: Vec<usize> = (0..rows.len())
        .filter(|at| rows[*at]["kind"] == "public" && (rows[*at]["balance"].is_null() || (zeros && rows[*at]["balance"] == "0")))
        .collect();
    let reader = registry::Registry::by(sequencer, registry::NATIVE_TOKEN, deadline);
    let mut why = None;
    for batch in zeros.chunks(8) {
        let answers: Vec<Result<u128, String>> = std::thread::scope(|scope| {
            let readers: Vec<_> = batch
                .iter()
                .map(|at| {
                    let account = rows[*at]["account"].as_str().and_then(|text| crate::provider::account_ref(text).ok()).map(|(_, id)| id);
                    let reader = &reader;
                    scope.spawn(move || account.ok_or_else(|| "not an account".to_owned()).and_then(|id| reader.balance(&id)))
                })
                .collect();
            readers.into_iter().map(|reader| reader.join().unwrap_or_else(|_| Err("a read failed".to_owned()))).collect()
        });
        for (at, answer) in batch.iter().zip(answers) {
            match answer {
                Ok(balance) => rows[*at]["balance"] = Value::from(balance.to_string()),
                Err(problem) => {
                    rows[*at]["balance"] = Value::Null;
                    why.get_or_insert(problem);
                }
            }
        }
    }
    why
}

/// Every account of a wallet as read now: the rows (`account-list` entries, a balance null
/// where the sequencer didn't give it), which accounts those are, and why.
#[derive(Debug, Clone)]
pub struct AccountsRead {
    pub rows: Vec<Value>,
    pub unread: Vec<String>,
    pub why: Option<String>,
}

impl AccountsRead {
    /// What goes beside the rows in a reply: nothing when every account was read, else
    /// `{partial, unread, warning}`.
    pub fn marks(&self) -> Value {
        match unread_warning(&self.unread, self.why.as_deref()) {
            None => Value::Null,
            Some(warning) => json!({ "partial": true, "unread": self.unread, "warning": warning }),
        }
    }
}

/// `names module account-list`: every account of the wallet, the public ones' balances as
/// the sequencer gave them (null where it didn't), and which those are.
pub fn run_account_list(setup: &Setup) -> Result<AccountsRead, String> {
    setup.wallet_ready()?;
    let deadline = registry::Deadline::after(CALL_BUDGET);
    let probe = Probe::start(&setup.sequencer);
    // 0.21.18: no public balance read here (`--no-public-balances`): shown as last read.
    let ((code, out, err), split) =
        run_split(setup, vec!["module".to_owned(), "account-list".to_owned()], "--no-public-balances", ACCOUNTS_PATIENCE, deadline, &probe)?;
    if code != Some(0) {
        let problem = failure(&err, &out);
        return Err(if problem == OLDER_CLI { problem } else { probe.problem(deadline.at).unwrap_or(problem) });
    }
    let list = answer(&out, "account list")?;
    let mut rows: Vec<Value> = list.as_array().ok_or("the names CLI's account list is not a list")?.iter().map(account_entry).collect::<Result<_, _>>()?;
    // A tool that took the flag gives no public balance; one that gave them anyway is read as before.
    if split && rows.iter().filter(|row| row["kind"] == "public").all(|row| row["balance"].is_null()) {
        for row in rows.iter_mut().filter(|row| row["kind"] == "public") {
            row["not_read"] = Value::Bool(true);
        }
        fill_from_book(&mut rows, setup);
        return Ok(AccountsRead { rows, unread: Vec::new(), why: None });
    }
    // A balance the CLI couldn't read is read again here: the sequencer's own answer, or its
    // own reason, never a bare "it didn't answer".
    let mut why = None;
    if !unread_public(&rows).is_empty() {
        why = probe.problem(deadline.at);
        if let Some(problem) = recheck_public(&mut rows, &setup.sequencer, deadline, false) {
            why.get_or_insert(problem);
        }
    }
    let unread = unread_public(&rows);
    let why = if unread.is_empty() { None } else { why };
    Ok(AccountsRead { rows, unread, why })
}

/// `names module account-new`: a new `public` or `private` account.
pub fn run_account_new(setup: &Setup, kind: &str, label: &str) -> Result<Value, String> {
    setup.wallet_ready()?;
    if kind != "public" && kind != "private" {
        return Err("an account is public or private".to_owned());
    }
    let label = account_label(label)?;
    // `--label=` keeps a nickname that starts with `-` from reading as an option.
    let args = vec!["module".to_owned(), "account-new".to_owned(), format!("--label={label}"), kind.to_owned()];
    account_entry(&answer(&run_text(setup, args, QUICK_PATIENCE)?, "new account")?)
}

/// `names module account-label`: gives `account` a nickname, or clears it.
pub fn run_account_label(setup: &Setup, account: &str, label: &str) -> Result<Value, String> {
    setup.wallet_ready()?;
    let (private, id) = crate::provider::account_ref(account)?;
    let label = account_label(label)?;
    let args = vec![
        "module".to_owned(),
        "account-label".to_owned(),
        "--".to_owned(),
        crate::provider::account_written(private, &id),
        label,
    ];
    answer(&run_text(setup, args, QUICK_PATIENCE)?, "nickname")
}

/// `names module account-use`: pays and registers from `account` from now on.
pub fn run_account_use(setup: &Setup, account: &str) -> Result<Value, String> {
    setup.wallet_ready()?;
    let (private, id) = crate::provider::account_ref(account)?;
    let args = vec!["module".to_owned(), "account-use".to_owned(), "--".to_owned(), crate::provider::account_written(private, &id)];
    account_entry(&answer(&run_text(setup, args, QUICK_PATIENCE)?, "account switch")?)
}

/// `names module length-proof <id>`: where the name identifier `id` sits relative to the
/// locked-name list, as the CLI's JSON. Needs no wallet; the CLI builds the list's tree, a
/// couple of seconds.
#[cfg_attr(test, allow(dead_code))]
pub fn run_length_proof(setup: &Setup, id: &[u8; 32]) -> Result<Value, String> {
    let args = vec!["module".to_owned(), "length-proof".to_owned(), crate::registry::hex(id)];
    // The first one downloads the list (about 61 MB), once.
    answer(&run_text(setup, args, SHORTLIST_PATIENCE)?, "length proof")
}

/// `names module fee`: the chain's fee market and what a transfer costs at it.
pub fn run_fee(setup: &Setup) -> Result<Value, String> {
    let quote = answer(&run_text(setup, vec!["module".to_owned(), "fee".to_owned()], QUICK_PATIENCE)?, "fee quote")?;
    let digits = |value: &Value| value.as_str().filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).map(str::to_owned);
    let estimate = |value: &Value| -> Result<Value, String> {
        Ok(json!({
            "about": digits(&value["about"]).ok_or("the fee quote has no estimate")?,
            "at_most": digits(&value["at_most"]).ok_or("the fee quote has no estimate")?,
        }))
    };
    Ok(json!({
        "height": quote["height"].as_u64(),
        "base_fee_exec": quote["base_fee_exec"].as_u64(),
        "base_fee_stor": quote["base_fee_stor"].as_u64(),
        "next_base_fee_exec_ceiling": quote["next_base_fee_exec_ceiling"].as_u64(),
        "next_base_fee_stor_ceiling": quote["next_base_fee_stor_ceiling"].as_u64(),
        "public_transfer": estimate(&quote["public_transfer"])?,
        "private_transfer": estimate(&quote["private_transfer"])?,
    }))
}

/// Runs `names swap quote --json` (`crate::swap::quote_args`): the names tool's quote as it gave it.
/// How long a pool list or a pool dry run may take: it reads every pair's pool, and the
/// accounts a deposit comes from.
const POOL_PATIENCE: Duration = Duration::from_secs(90);

/// Names 0.23.3: `names swap pools --json`, or a pool action's dry run (`--dry-run --json`).
pub fn run_pools(setup: &Setup, args: Vec<String>) -> Result<Value, String> {
    answer(&run_text(setup, args, POOL_PATIENCE)?, "swap pools")
}

pub fn run_swap_quote(setup: &Setup, args: Vec<String>) -> Result<Value, String> {
    answer(&run_text(setup, args, QUICK_PATIENCE)?, "swap quote")
}

/// `names hide`, and the name whose job it is (`board` for a post given by ID).
pub fn hide_args(post: &str) -> Result<(String, Vec<String>), String> {
    let post = post_ref(post)?;
    let name = post.rsplit_once('/').map_or_else(|| "board".to_owned(), |(name, _)| name.to_owned());
    Ok((name, vec!["hide".to_owned(), "--".to_owned(), post]))
}

/// Runs `names feed --json`, for the names in `following` or, if none, everyone.
pub fn run_feed(setup: &Setup, following: &[String]) -> Result<Value, String> {
    setup.wallet_ready()?;
    let mut args = vec!["feed".to_owned(), "--json".to_owned()];
    if !following.is_empty() {
        args.push(format!("--following={}", following.join(",")));
    }
    serde_json::from_str(last_line(&run_text(setup, args, FEED_PATIENCE)?)).map_err(|_| "the names CLI's feed did not decode".to_owned())
}

/// Runs `names posts-of --json`: `{total, posts}`, the name's posts newest first
/// below post number `before` (its newest when `before` is negative).
pub fn run_posts_of(setup: &Setup, name: &str, before: i64) -> Result<Value, String> {
    setup.wallet_ready()?;
    let mut args = vec!["posts-of".to_owned(), "--json".to_owned(), "--count=10".to_owned()];
    if before >= 0 {
        args.push(format!("--before={before}"));
    }
    args.extend(["--".to_owned(), registry::parse_name(name)?]);
    serde_json::from_str(last_line(&run_text(setup, args, FEED_PATIENCE)?)).map_err(|_| "the names CLI's posts did not decode".to_owned())
}

/// Runs `names thread --json` for `post`.
pub fn run_thread(setup: &Setup, post: &str) -> Result<Value, String> {
    setup.wallet_ready()?;
    let args = vec!["thread".to_owned(), "--json".to_owned(), "--".to_owned(), post_ref(post)?];
    serde_json::from_str(last_line(&run_text(setup, args, FEED_PATIENCE)?)).map_err(|_| "the names CLI's thread did not decode".to_owned())
}

pub fn mine_args() -> Vec<String> {
    vec!["mine".to_owned()]
}

/// `names mine --add=<name>`: the CLI lists a name this wallet holds but doesn't list yet, once
/// it has checked on chain that the wallet holds it (one it doesn't hold is refused, not added).
pub fn add_name_args(name: &str) -> Vec<String> {
    vec!["mine".to_owned(), format!("--add={name}")]
}

/// Adds each of `names` to the CLI's own list (`add_name_args`), at most 8, each bounded like a
/// `mine` read. Best effort: one the wallet doesn't hold, or a read that fails, is left out.
pub fn add_held(setup: &Setup, names: &[String]) {
    for name in names.iter().take(8) {
        let deadline = registry::Deadline::after(CALL_BUDGET);
        let probe = Probe::start(&setup.sequencer);
        let _ = run_bounded(setup, add_name_args(name), MINE_PATIENCE, deadline, &probe);
    }
}

/// The names the CLI's own list (`names.json` beside its wallet) holds.
pub fn listed_names(setup: &Setup) -> Vec<String> {
    let saved: Value = std::fs::read_to_string(setup.wallet.join("names.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null);
    saved["names"].as_array().map(|names| names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// Removes `name` from the `"pending"` map in the wallet's `names.json` only, leaving every other
/// entry in `"pending"`, held `"names"`, accounts, and wallet key files untouched.
/// Returns `Ok(true)` if an entry was removed, `Ok(false)` if `names.json` does not exist or has
/// no pending entry for `name`.
pub fn dismiss_pending(wallet: &Path, name: &str) -> Result<bool, String> {
    let path = wallet.join("names.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("could not read the wallet's pending list: {error}")),
    };
    let mut saved: Value = serde_json::from_str(&text)
        .map_err(|error| format!("could not read the wallet's pending list: {error}"))?;
    let Some(root) = saved.as_object_mut() else {
        return Err("the wallet's pending list has an unexpected format".to_owned());
    };
    let removed = root
        .get_mut("pending")
        .and_then(Value::as_object_mut)
        .is_some_and(|pending| pending.remove(name).is_some());
    if !removed {
        return Ok(false);
    }
    let bytes = serde_json::to_vec_pretty(&saved)
        .map_err(|error| format!("could not save the wallet's pending list: {error}"))?;
    write_private(&path, &bytes)
        .map_err(|error| format!("could not save the wallet's pending list: {error}"))?;
    Ok(true)
}

/// `names transfer <name> <new holder>`: the new holder is a LEZ account, `Public/…` or
/// `Private/…` and its ID, written once. Only a tag of it reaches the chain, and a
/// hand-over can't be undone, so a bare ID (public or private?), the empty account and
/// an ID re-typed in one case are refused.
pub fn transfer_args(name: &str, new_owner: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_name(name)?;
    let owner = new_owner.trim();
    let (kind, id) = match (owner.strip_prefix("Public/"), owner.strip_prefix("Private/")) {
        (Some(id), _) => ("Public", id),
        (_, Some(id)) => ("Private", id),
        _ if registry::parse_account(owner).is_ok() => {
            return Err("write Public/ or Private/ before the new holder's ID, so it is clear which kind of account gets the name".to_owned())
        }
        _ => return Err("the new holder is a LEZ account: Public/ or Private/ and its ID".to_owned()),
    };
    let account = registry::bare_account(id).map_err(|error| {
        if id.contains('/') { error } else { "the new holder is a LEZ account: Public/ or Private/ and its ID".to_owned() }
    })?;
    registry::plausible_holder(id, &account)?;
    Ok(vec!["transfer".to_owned(), "--".to_owned(), name, format!("{kind}/{}", registry::account_text(&account))])
}

/// `names receive-privately <name>`: payments to a name this wallet holds (one handed
/// to it, say) start arriving at new receiving keys of its own.
pub fn receive_privately_args(name: &str) -> Result<Vec<String>, String> {
    Ok(vec!["receive-privately".to_owned(), "--".to_owned(), registry::parse_name(name)?])
}

/// `names set-text`: an empty value removes the entry.
pub fn set_text_args(name: &str, key: &str, value: &str) -> Result<Vec<String>, String> {
    let name = registry::parse_name(name)?;
    let key = key.trim();
    check_text(key, value)?;
    plain_text(value, "an entry")?;
    Ok(vec!["set-text".to_owned(), "--".to_owned(), name, key.to_owned(), value.to_owned()])
}

/// `names set-page` with the body in `file`, or `names clear-page` without one.
pub fn set_page_args(name: &str, content_type: &str, file: Option<&Path>) -> Result<Vec<String>, String> {
    let name = registry::parse_name(name)?;
    let Some(file) = file else {
        return Ok(vec!["clear-page".to_owned(), "--".to_owned(), name]);
    };
    let content_type = content_type.trim();
    if content_type.chars().any(char::is_control) || content_type.len() > 128 {
        return Err("a content type is one line of at most 128 characters".to_owned());
    }
    let mut args = vec!["set-page".to_owned()];
    if !content_type.is_empty() {
        args.push(format!("--content-type={content_type}"));
    }
    args.extend(["--".to_owned(), name, file.to_string_lossy().into_owned()]);
    Ok(args)
}

/// What `names profile` is given for a set of entries, and the entries left out.
#[derive(Debug, PartialEq, Eq)]
pub struct ProfileArgs {
    pub args: Vec<String>,
    pub skipped: Vec<String>,
}

/// Whether `value` is the absolute path of a PNG file on this machine.
fn is_png_file(value: &str) -> bool {
    let path = Path::new(value);
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    let mut start = [0_u8; 8];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok_and(|()| start == *b"\x89PNG\r\n\x1a\n")
}

/// `names profile` for `entries` (key to value; an empty value removes the
/// key). The card keys go to their own options, any other key to `--set`. The
/// CLI reads an avatar from a file, so `avatar` is passed only when its value
/// is the path of a PNG file here; with `replace`, a `data:image/` URL is kept
/// as it is. Any other avatar value is left out and listed in `skipped`.
pub fn profile_args(name: &str, entries: &[(String, String)], replace: bool) -> Result<ProfileArgs, String> {
    let name = registry::parse_name(name)?;
    let mut args = vec!["profile".to_owned()];
    let mut skipped = Vec::new();
    let mut changes = 0;
    for (key, value) in entries {
        let key = key.as_str();
        check_text(key, value)?;
        if value.is_empty() {
            args.push(format!("--clear={key}"));
            changes += 1;
            continue;
        }
        let one_of = |allowed: &[&str]| {
            if allowed.contains(&value.as_str()) {
                Ok(format!("--{key}={value}"))
            } else {
                Err(format!("{key} is one of {}", allowed.join(", ")))
            }
        };
        let arg = match key {
            "avatar" if is_png_file(value) => format!("--avatar={value}"),
            // A picture the app made (`prepare_picture`), or one kept as it is.
            "avatar" | "banner" if value.starts_with("data:image/png;base64,") || value.starts_with("data:image/jpeg;base64,") => format!("--set={key}={value}"),
            "avatar" if replace && value.starts_with("data:image/") => format!("--set=avatar={value}"),
            "banner" => return Err("a banner is a PNG or JPEG picture".to_owned()),
            "avatar" => {
                skipped.push(key.to_owned());
                continue;
            }
            "display" | "bio" | "cid" => format!("--{key}={value}"),
            "theme" => one_of(&["light", "dark", "auto"])?,
            "font" => one_of(&["sans", "serif", "mono", "rounded"])?,
            "color" => {
                let ok = value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit());
                if !ok {
                    return Err("color is #rrggbb".to_owned());
                }
                format!("--color={value}")
            }
            _ => format!("--set={key}={value}"),
        };
        args.push(arg);
        changes += 1;
    }
    if replace {
        args.push("--replace".to_owned());
    } else if changes == 0 {
        return Err(if skipped.is_empty() {
            "nothing to change".to_owned()
        } else {
            "the names CLI takes an avatar as a PNG file: give the file's full path".to_owned()
        });
    }
    args.extend(["--".to_owned(), name]);
    Ok(ProfileArgs { args, skipped })
}

/// The names `names mine` lists as held by its wallet. Its output is text:
/// `jef.lez  held by a deposit (no expiry)`, `jef.lez  held until ...` or
/// `jef.lez  lapsed until ...`. A registration under way (`jef.lez  registering, ...`)
/// or stopped (`jef.lez  NOT registered: ...`) is listed with `registering` or
/// `failed` true; every other line (a name no longer held, `no names yet`) is skipped.
pub fn parse_mine(output: &str) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    // A name asked to be public that is still private: why, by name (`<name>  not public yet: …`).
    let mut not_public = std::collections::BTreeMap::new();
    for line in output.lines() {
        let Some((shown, state)) = line.trim().split_once("  ") else { continue };
        // Older CLIs write `jef.lez`, newer ones `jef`.
        let bare = shown.strip_suffix(registry::LEGACY_SUFFIX).unwrap_or(shown);
        // The CLI's output is checked like anything typed.
        let Ok(name) = registry::parse_name(bare) else { continue };
        if name != bare {
            continue;
        }
        let state = state.trim();
        if let Some(why) = state.strip_prefix("not public yet: ") {
            not_public.insert(name, why.to_owned());
            continue;
        }
        let (lapsed, registering, failed) = if state.starts_with("held ")
            || state.starts_with("permanent")
            || state.starts_with("revocable")
        {
            (false, false, false)
        } else if state.starts_with("lapsed ") {
            (true, false, false)
        } else if state.starts_with("registering") {
            (false, true, false)
        } else if state.starts_with("NOT registered") {
            (false, false, true)
        } else {
            continue;
        };
        // The log path the CLI adds is of no use to an app.
        let state = state.split(" (log: ").next().unwrap_or(state);
        // Newer CLIs say what holds the name; older ones don't (null).
        let private = if state.ends_with("; held privately") {
            json!(true)
        } else if state.ends_with("; held by a public account") {
            json!(false)
        } else {
            Value::Null
        };
        let state = state.split("; held ").next().unwrap_or(state);
        if seen.insert(name.clone()) {
            names.push(json!({
                "name": name,
                "display": format!("{name}{}", registry::NAME_SUFFIX),
                "signer": "cli",
                "state": state,
                "lapsed": lapsed,
                "registering": registering,
                "failed": failed,
                "private": private,
                "not_public": null,
            }));
        }
    }
    // Registered and held privately though asked to be public (register-as-public-silently-
    // stays-private): `not_public` says why, in the CLI's words; null for every other name.
    for entry in &mut names {
        if let Some(why) = entry["name"].as_str().and_then(|name| not_public.get(name)) {
            entry["not_public"] = Value::from(why.clone());
        }
    }
    names
}

/// Why a CLI run that failed failed, in one line built from its error: the `Error:` line
/// (the CLI's own words), never the last line of its cause chain ("2: Connection refused
/// (os error 61)"). When the causes show the sequencer couldn't be reached at all, that is
/// what it says, with what to do (transfer-failure-text-is-last-cause-line).
pub fn failure_cause(log: &str) -> String {
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let error = lines.iter().position(|line| line.starts_with("Error:"));
    // The error and the causes under it; without one, the last thing said.
    let told = match error {
        Some(at) => &lines[at..],
        None => &lines[lines.len().saturating_sub(1)..],
    };
    const UNREACHABLE: [&str; 6] = ["Connection refused", "tcp connect error", "client error (Connect)", "dns error", "cannot reach the sequencer", "Network is unreachable"];
    if told.iter().any(|line| UNREACHABLE.iter().any(|mark| line.contains(mark))) {
        return "couldn't reach the sequencer. Check that it is running and reachable, then try again".to_owned();
    }
    // What the CLI printed carries the sequencer's and the chain's words: cleaned once classified.
    let mut head = told.first().map_or("", |line| line.trim_start_matches("Error:").trim()).to_owned();
    // A bare label ("manifest") says where, not why: add the first cause under it.
    if !head.is_empty() && !head.contains(' ') {
        let cause = told
            .iter()
            .skip_while(|line| **line != "Caused by:")
            .nth(1)
            .map(|line| line.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(':').trim());
        if let Some(cause) = cause.filter(|c| !c.is_empty()) {
            head = format!("{head}: {cause}");
        }
    }
    let first = crate::text::clean_remote(&head, 300);
    if first.is_empty() { "it stopped without saying why".to_owned() } else { first }
}

/// What a CLI job of `kind` that failed says: what didn't happen, then why
/// ([`failure_cause`]). Every job kind fails the same way.
pub fn job_problem(kind: &str, log: &str) -> String {
    if send_reply_lost(log) {
        return REPLY_LOST_LINE.to_owned();
    }
    let what = match kind {
        "pay" | "pay_account" => "The payment didn't go through",
        "token_send" => "The token transfer didn't go through",
        "swap" => "The swap didn't go through",
        "token_receive" => "Receiving didn't finish",
        "receive" => "Claiming didn't finish",
        "shield" => "Moving to private didn't go through",
        "transfer" | "transfer_via_nft" => "Giving the name away didn't go through",
        "handover" => "Pointing the old name at your new account didn't go through",
        "register" => "Registering the name didn't finish",
        "renew" => "Renewing the name didn't finish",
        "list" => "Listing the name for sale didn't finish",
        "cancel" => "Cancelling the listing didn't finish",
        "buy" => "Buying the name didn't go through",
        "subname_create" => "Creating the subname didn't finish",
        "subname_revoke" => "Revoking the subname didn't finish",
        "subname_sale" => "Saving subname sales didn't finish",
        "subname_buy" => "Buying the subname didn't finish",
        "set_discover" => "Updating site directory listing didn't finish",
        "claim" => "Taking the name back didn't finish",
        "receive_privately" => "Setting up private payments didn't finish",
        "profile" | "set_text" => "Saving the profile didn't finish",
        "set_page" => "Publishing the page didn't finish",
        "add_name" => "Adding the name didn't finish",
        "make_public" => "Making it public didn't finish",
        "post" => "Posting didn't go through",
        "like" | "hide" => "It didn't go through",
        "calls" => "The batch of calls didn't finish",
        _ => "It didn't go through",
    };
    format!("{what}: {}", failure_cause(log))
}

/// Whether the accounts in the wallet file in `wallet` changed since this asked last for that
/// folder; true the first time. Only the list of accounts counts (`backup::accounts_of`, which reads
/// no key): a read that catches the wallet up rewrites the file without changing it, and must not
/// count. An account the names tool imported shows on the next read, with no Refresh and no polling
/// (test of 2026-11-18).
pub fn wallet_changed(wallet: &Path) -> bool {
    static SEEN: std::sync::Mutex<Vec<(PathBuf, Vec<String>)>> = std::sync::Mutex::new(Vec::new());
    let now: Vec<String> = std::fs::read(wallet.join(STORAGE_FILE))
        .map(|bytes| crate::backup::accounts_of(&bytes).iter().map(|a| a.to_string()).collect())
        .unwrap_or_default();
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match seen.iter_mut().find(|(dir, _)| dir == wallet) {
        Some((_, last)) if *last == now => false,
        Some((_, last)) => {
            *last = now;
            true
        }
        None => {
            if seen.len() >= 16 {
                seen.remove(0);
            }
            seen.push((wallet.to_owned(), now));
            true
        }
    }
}

/// Whether a payment's whole job log proves that nothing was sent: its one `Error:` line is, word for
/// word, one the names CLI or the LEZ wallet stops with before it sends. Everything else is false:
/// a reply lost on the way back ("the sequencer did not accept the transfer"), words of a chain or
/// of a later tool, a log cut short, or one that names a transaction. `to` is what was to be paid.
pub fn never_sent(log: &str, to: &str) -> bool {
    // `whole_log` keeps the end of a longer one: its start, where a hash may be, isn't known.
    if log.len() as u64 >= FEE_LOG_BYTES {
        return false;
    }
    let lines: Vec<&str> = log.lines().map(str::trim).collect();
    if lines.iter().any(|line| line.starts_with("submitted ") || line.starts_with("Transaction ")) {
        return false;
    }
    let mut errors = lines.iter().filter_map(|line| line.strip_prefix("Error:"));
    let (Some(error), None) = (errors.next(), errors.next()) else { return false };
    let error = error.trim();
    if error == crate::pay_address::UNSEEN_ACCOUNT_MSG || error == "this wallet is encrypted; set LEE_WALLET_PASSWORD or run in a terminal to unlock it" {
        return true;
    }
    // The name asked for, and no other text: a name can't fake one of these.
    if let Some(name) = error.strip_suffix(" is not registered").or_else(|| error.strip_suffix(" has no public account set")) {
        return registry::normalize_name(name) == registry::normalize_name(to);
    }
    // `Public/<account> holds 5; sending 7 needs …`, with its numbers as `#`.
    let Some((account, rest)) = error.strip_prefix("Public/").and_then(|rest| rest.split_once(" holds ")) else { return false };
    let mut shape = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' | ',' if shape.ends_with('#') => {}
            '0'..='9' | ',' => shape.push('#'),
            _ => shape.push(c),
        }
    }
    registry::parse_account(account).is_ok()
        && [
            "#; sending # needs about # more for the fee",
            "# less than #. Nothing was sent.",
            "#; sending # also needs up to # held for the fee while it runs. Send a little less. Nothing was sent.",
        ]
        .contains(&shape.as_str())
}

/// The last line of `text` that says something.
pub fn last_line(text: &str) -> &str {
    text.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

/// Waits for `child`, stopping it after `patience`. The exit code, or why there is none.
pub(crate) fn wait(child: &mut Child, patience: Duration) -> Result<Option<i32>, String> {
    wait_or_stop(child, patience, None)
}

/// What waiting for a child process ended with.
enum WaitOutcome {
    Exited(Option<i32>),
    TimedOut(String),
}

/// `wait`, also stopping the child as soon as `stop` is set (a read whose sequencer
/// stopped answering).
fn wait_or_stop(child: &mut Child, patience: Duration, stop: Option<&std::sync::atomic::AtomicBool>) -> Result<Option<i32>, String> {
    match wait_or_stop_outcome(child, patience, stop)? {
        WaitOutcome::Exited(code) => Ok(code),
        WaitOutcome::TimedOut(message) => Err(message),
    }
}

/// Like [`wait_or_stop`], returning [`WaitOutcome::TimedOut`] instead of an error so callers
/// that need whatever the process printed before it timed out can still read it.
fn wait_or_stop_outcome(
    child: &mut Child,
    patience: Duration,
    stop: Option<&std::sync::atomic::AtomicBool>,
) -> Result<WaitOutcome, String> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(WaitOutcome::Exited(status.code())),
            Ok(None) if stop.is_some_and(|stop| stop.load(std::sync::atomic::Ordering::SeqCst)) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the read was stopped: the sequencer didn't answer".to_owned());
            }
            Ok(None) if started.elapsed() >= patience => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(WaitOutcome::TimedOut(format!("the names CLI took more than {} s and was stopped", patience.as_secs())));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(error) => return Err(format!("lost track of the names CLI: {error}")),
        }
    }
}

/// The names `names mine` printed it could not read (`unknown`, from a CLI that says so)
/// and those it called gone (`no longer held by this wallet`), in that order.
pub fn mine_doubts(output: &str) -> (Vec<String>, Vec<String>) {
    let (mut unknown, mut gone) = (Vec::new(), Vec::new());
    for line in output.lines() {
        let Some((shown, state)) = line.trim().split_once("  ") else { continue };
        let bare = shown.strip_suffix(registry::LEGACY_SUFFIX).unwrap_or(shown);
        let Ok(name) = registry::parse_name(bare) else { continue };
        if name != bare {
            continue;
        }
        let state = state.trim();
        if state.starts_with("unknown") {
            unknown.push(name);
        } else if state.starts_with("no longer held by this wallet") {
            gone.push(name);
        }
    }
    (unknown, gone)
}

/// The accounts `names wallet account list` names, as `Public/<id>` or `Private/<id>`, in order.
pub fn listed_accounts(output: &str) -> Vec<String> {
    output
        .split_whitespace()
        .filter_map(|word| {
            let word = word.trim_end_matches([',', ')']);
            let (kind, id) = word.split_once('/')?;
            (matches!(kind, "Public" | "Private") && registry::parse_account(id).is_ok()).then(|| word.to_owned())
        })
        .collect()
}

/// The wallet's accounts, as `names wallet account list` names them (`Public/…`, `Private/…`),
/// asked by `deadline`. The list is the wallet's own: no read of the sequencer.
pub fn wallet_accounts(setup: &Setup, deadline: registry::Deadline) -> Result<Vec<String>, String> {
    let patience = deadline.left().clamp(Duration::from_secs(1), QUICK_PATIENCE);
    let listed = run_text(setup, vec!["wallet".to_owned(), "account".to_owned(), "list".to_owned()], patience)?;
    Ok(listed_accounts(&listed))
}

/// A time in milliseconds since the Unix epoch as the CLI writes it: `2026-11-09 17:05:00Z`.
pub fn readable(time: u64) -> String {
    let seconds = time / 1000;
    // Days to a civil date, counting from 0000-03-01 so leap days fall at a year's end.
    let days = seconds / 86_400 + 719_468;
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}Z")
}

/// A name the wallet holds as `names mine` lists it, made by the module from the record it
/// read itself: `holder` is the account (`Public/…` or `Private/…`) whose tag the record holds.
pub fn held_entry(name: &str, record: &registry::Resolved, holder: &str, now: u64) -> Value {
    let lapsed = record.expires != registry::NEVER && now >= record.expires;
    let state = if record.expires == registry::NEVER {
        "held by a deposit (no expiry)".to_owned()
    } else {
        format!("{} until {}", if lapsed { "lapsed" } else { "held" }, readable(record.expires))
    };
    json!({
        "name": name,
        "display": format!("{name}{}", registry::NAME_SUFFIX),
        "signer": "cli",
        "state": state,
        "lapsed": lapsed,
        "registering": false,
        "failed": false,
        "private": holder.starts_with("Private/"),
        "not_public": null,
    })
}

/// What the module makes of the names the CLI couldn't vouch for (`unknown`, or "no longer
/// held by this wallet"), from their records as the sequencer gives them to the module itself.
#[derive(Debug, Default)]
struct Confirmed {
    /// The names the wallet does hold, as `names mine` lists them.
    held: Vec<Value>,
    /// The names whose record the sequencer didn't give, and why.
    unread: Vec<String>,
    why: Option<String>,
}

/// Reads the record of each of `doubts` by `deadline`. A name with no record, or held by
/// another account, is gone; one held by an account of this wallet is listed from its record:
/// the October CLI calls every name it couldn't read or decode "no longer held by this wallet"
/// and exits 0, so that word alone is never taken (cli-mine-empty-list-when-account-views-fail),
/// and a record the module reads is never blamed on the sequencer
/// (october-cli-mine-blames-the-sequencer). Fails only when the wallet's accounts can't be listed.
fn confirm_names(setup: &Setup, doubts: &[String], deadline: registry::Deadline) -> Result<Confirmed, String> {
    let mut confirmed = Confirmed::default();
    if doubts.is_empty() {
        return Ok(confirmed);
    }
    let Some(program) = setup.registry.as_deref().and_then(|program| registry::parse_account(program).ok()) else {
        confirmed.unread = doubts.to_vec();
        confirmed.why = Some("no registry is set to read them from".to_owned());
        return Ok(confirmed);
    };
    let reader = registry::Registry::by(&setup.sequencer, program, deadline);
    let mut accounts: Option<Vec<String>> = None;
    for name in doubts {
        let derived = registry::derive(name);
        match reader.record(name, &derived) {
            Ok(None) => {}
            Ok(Some(record)) if record.gone(registry::local_now()) => {}
            Ok(Some(record)) => {
                if accounts.is_none() {
                    accounts = Some(wallet_accounts(setup, deadline).map_err(|problem| format!("the names CLI couldn't list this wallet's accounts: {}", clause(&problem)))?);
                }
                let holder = accounts.iter().flatten().find(|account| {
                    account.split_once('/').and_then(|(_, id)| registry::parse_account(id).ok()).is_some_and(|id| record.is_held_by_name(name, &derived, &id))
                });
                if let Some(holder) = holder {
                    confirmed.held.push(held_entry(name, &record, holder, registry::local_now()));
                }
            }
            Err(problem) => {
                confirmed.unread.push(name.clone());
                confirmed.why.get_or_insert(problem);
            }
        }
    }
    Ok(confirmed)
}

/// Runs `names mine` and returns the names it holds. A wallet directory with no wallet in
/// it holds none, and is left as it is. Each name the CLI couldn't vouch for is read by the
/// module itself (`confirm_names`); one the sequencer doesn't give is no answer, not a name
/// gone: the read fails, naming them, and the last list stays.
pub fn run_mine(setup: &Setup) -> Result<Vec<Value>, String> {
    if setup.wallet_ready().is_err() {
        return Ok(Vec::new());
    }
    let deadline = registry::Deadline::after(CALL_BUDGET);
    let probe = Probe::start(&setup.sequencer);
    let (code, out, err) = run_bounded(setup, mine_args(), MINE_PATIENCE, deadline, &probe)?;
    let (unknown, gone) = mine_doubts(&out);
    if code != Some(0) && unknown.is_empty() {
        return Err(probe.problem(deadline.at).unwrap_or_else(|| failure(&err, &out)));
    }
    let doubts: Vec<String> = unknown.into_iter().chain(gone).collect();
    let confirmed = confirm_names(setup, &doubts, deadline).map_err(|why| format!("Your names couldn't be read now: {why}. Try again shortly"))?;
    if !confirmed.unread.is_empty() {
        let why = confirmed.why.or_else(|| probe.problem(deadline.at));
        return Err(format!(
            "The sequencer didn't give the record of {} ({}), so your names couldn't be read now. Try again shortly",
            listed(&confirmed.unread),
            clause(why.as_deref().unwrap_or("it didn't answer"))
        ));
    }
    let mut names = parse_mine(&out);
    for entry in confirmed.held {
        if !names.iter().any(|known| known["name"] == entry["name"]) {
            names.push(entry);
        }
    }
    Ok(names)
}

/// Runs `names balance` and returns the default private account and its balance:
/// `{account, balance, public}` (decimal text), or null if there is none. `public` is the
/// default public account the same way, or null. A balance the sequencer didn't give is null.
pub fn run_balance(setup: &Setup) -> Result<Value, String> {
    setup.wallet_ready()?;
    Ok(balance_read(setup, registry::Deadline::after(CALL_BUDGET))?.reply())
}

/// `run_balance`'s answer from `names balance` output: `{account, balance, public,
/// waiting, small, accounts}`. With no default private account, `account` and `balance` are
/// null and the rest are still told (they were all null: cli-balance-null-without-default-private).
/// `small` is what waits but is worth less than claiming it costs, `{count, total, claim}`.
pub fn balance_reply(output: &str) -> Value {
    balance_reply_of(output, &parse_all_balances(output))
}

/// The same, with each account's balance from `rows` (as the module checked them).
fn balance_reply_of(output: &str, rows: &[Value]) -> Value {
    let mut balance = default_of(rows, "private");
    if !balance.is_object() {
        balance = json!({ "account": null, "balance": null });
    }
    balance["public"] = default_of(rows, "public");
    balance["waiting"] = parse_waiting(output);
    balance["small"] = parse_small_credits(output);
    // Every account it lists, `{account, kind, balance, default}`, default or not.
    let accounts: Vec<Value> = rows
        .iter()
        .map(|row| json!({ "account": row["account"], "kind": row["kind"], "balance": row["balance"], "default": row["default"] }))
        .collect();
    // Nothing at all to tell (no accounts yet): null, as before.
    if accounts.is_empty() && ["account", "public", "waiting", "small"].iter().all(|field| balance[*field].is_null()) {
        return Value::Null;
    }
    balance["accounts"] = Value::from(accounts);
    balance
}

/// The line `also waiting, worth less than claiming costs (about C): N credit(s), T in all`
/// as `{count, total, claim}`, or null.
pub fn parse_small_credits(output: &str) -> Value {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("also waiting, worth less than claiming costs (about "))
        .and_then(|rest| {
            let (claim, rest) = rest.split_once("): ")?;
            let mut words = rest.split_whitespace();
            let count = words.next()?;
            let total = words.nth(1)?;
            [claim, count, total]
                .iter()
                .all(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
                .then(|| json!({ "count": count, "total": total, "claim": claim }))
        })
        .unwrap_or(Value::Null)
}

/// The payments `names balance` says wait to be claimed, `{count, total}`, from its line
/// `waiting to be claimed: N payment(s), T in all; ...`; null when none wait (or the CLI
/// is older and doesn't say).
pub fn parse_waiting(output: &str) -> Value {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("waiting to be claimed: "))
        .and_then(|rest| {
            let mut words = rest.split_whitespace();
            let count = words.next()?;
            let total = words.nth(1)?;
            (count.bytes().all(|b| b.is_ascii_digit()) && total.bytes().all(|b| b.is_ascii_digit()))
                .then(|| json!({ "count": count, "total": total }))
        })
        .unwrap_or(Value::Null)
}

/// The default account of `kind` (`private` or `public`) among `rows`, `{account (its bare
/// ID), balance}`, or null if there is none.
fn default_of(rows: &[Value], kind: &str) -> Value {
    rows.iter().find(|row| row["kind"] == kind && row["default"] == true).map_or(Value::Null, |row| {
        let account = row["account"].as_str().unwrap_or_default();
        json!({ "account": account.split_once('/').map_or(account, |(_, id)| id), "balance": row["balance"] })
    })
}

/// Every account in `names balance` output, as `account-list` entries: the way an
/// older CLI (the October testnet build, with no `module account-list`) tells them.
/// It gives no nicknames and no keys, so those are null. A balance the CLI printed as
/// `unknown` (it could not read it) is null.
pub fn parse_all_balances(output: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        let (private, rest) = match (line.strip_prefix("Private/"), line.strip_prefix("Public/")) {
            (Some(rest), _) => (true, rest),
            (_, Some(rest)) => (false, rest),
            _ => continue,
        };
        let mut parts = rest.split_whitespace();
        let (Some(account), Some(balance)) = (parts.next(), parts.next()) else { continue };
        let not_read = balance == NOT_READ && !private;
        let balance = if balance.bytes().all(|b| b.is_ascii_digit()) {
            Value::from(balance)
        } else if (balance == "unknown" || not_read) && !private {
            Value::Null
        } else {
            continue;
        };
        if registry::parse_account(account).is_err() {
            continue;
        }
        let mut row = json!({
            "account": format!("{}/{account}", if private { "Private" } else { "Public" }),
            "kind": if private { "private" } else { "public" },
            "label": null,
            "balance": balance,
            "default": line.ends_with("(default)"),
            "public_key": null,
            "npk": null,
        });
        if not_read {
            row["not_read"] = Value::Bool(true);
        }
        rows.push(row);
    }
    rows
}

/// What `names balance --no-public` (0.21.18) prints for a public account it didn't read.
pub const NOT_READ: &str = "not-read";

/// The names tools known not to take `balance --no-public` / `module account-list
/// --no-public-balances` (older than 0.21.18): asked once, then the whole read as before.
static NO_SPLIT: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Whether `program` is known to be too old for the split reads.
pub fn no_split(program: &Path) -> bool {
    NO_SPLIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(program)
}

/// Runs `command` with `flag`, unless `program` is known not to take it; a tool that refuses
/// the flag (clap's "unexpected argument", exit 2) is remembered and asked again without it.
/// Returns what ran and whether the flag was taken.
fn run_split(setup: &Setup, command: Vec<String>, flag: &str, patience: Duration, deadline: registry::Deadline, probe: &Probe) -> Result<(CliOutput, bool), String> {
    if !no_split(&setup.program) {
        let mut with = command.clone();
        with.push(flag.to_owned());
        let (code, out, err) = run_bounded(setup, with, patience, deadline, probe)?;
        if !(code == Some(2) && err.contains(flag)) {
            return Ok(((code, out, err), true));
        }
        NO_SPLIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(setup.program.clone());
    }
    Ok((run_bounded(setup, command, patience, deadline, probe)?, false))
}

/// The public rows of a split read (`not_read`) given what the balance book last read of each
/// (0.21.18): `balance` (null if never read), `known_at` (seconds) and `from_book`. Their
/// balances are shown, never noted in the History: that happened when each was read.
fn fill_from_book(rows: &mut [Value], setup: &Setup) {
    let Some(dir) = crate::config_dir() else { return };
    let known = crate::balance_book::known(&dir, &crate::balance_book::scope_of(&setup.wallet, &setup.sequencer));
    for row in rows.iter_mut().filter(|row| row["not_read"] == true) {
        let Some(account) = row["account"].as_str().map(str::to_owned) else { continue };
        row["from_book"] = Value::Bool(true);
        if let Some(found) = known.get(&account) {
            row["balance"] = Value::from(found.balance.clone());
            row["known_at"] = Value::from(found.at);
        }
    }
}

/// The public balances of a kept reply (`cli_accounts`' rows, or `cli_balance`'s value of a split
/// read) as the balance book has them now (0.26.10): an account read since, because the person
/// asked, shows at once and not when the whole list is next made. Only what came from the book.
pub fn refill_from_book(value: &mut Value, known: &std::collections::BTreeMap<String, crate::balance_book::Known>) {
    let fill = |row: &mut Value| {
        let Some(account) = row["account"].as_str() else { return };
        if let Some(found) = known.get(&format!("Public/{}", account.trim_start_matches("Public/"))) {
            row["balance"] = Value::from(found.balance.clone());
            if row["from_book"] == true {
                row["known_at"] = Value::from(found.at);
            }
        }
    };
    if let Some(rows) = value.as_array_mut() {
        rows.iter_mut().filter(|row| row["from_book"] == true).for_each(fill);
    } else if value.is_object() {
        value["accounts"].as_array_mut().into_iter().flatten().filter(|row| row["kind"] == "public").for_each(fill);
        if value["public"].is_object() {
            fill(&mut value["public"]);
        }
    }
}

/// One `names balance` read, checked: what the CLI printed, every account with its balance
/// (null where the sequencer didn't give it), which accounts those are and why, and
/// whether the sequencer answered its health check during the read.
#[derive(Debug, Clone)]
pub struct BalanceRead {
    output: String,
    pub rows: Vec<Value>,
    pub unread: Vec<String>,
    pub why: Option<String>,
    pub healthy: bool,
}

impl BalanceRead {
    /// Every balance read and the sequencer answering all along: only such a read moves the
    /// History's balance marks (selective-degradation-cold-read-false-arrivals).
    pub fn complete(&self) -> bool {
        self.unread.is_empty() && self.healthy
    }

    /// The reply's value, as `balance_reply` gives it.
    pub fn reply(&self) -> Value {
        balance_reply_of(&self.output, &self.rows)
    }

    /// Every account this read read and what it holds, `(Public/… or Private/…, balance)`. A
    /// public account shown as last read (`from_book`, 0.21.18) is left out: it was noted when it
    /// was read, and noting an old balance again would take a later change for money that arrived.
    pub fn balances(&self) -> Vec<(String, u128)> {
        self.rows
            .iter()
            .filter(|row| row["from_book"] != true)
            .filter_map(|row| Some((row["account"].as_str()?.to_owned(), row["balance"].as_str()?.parse::<u128>().ok()?)))
            .collect()
    }

    /// Whether this read left the public accounts to the balance book (0.21.18).
    pub fn split(&self) -> bool {
        self.rows.iter().any(|row| row["from_book"] == true)
    }

    /// What goes beside the balances in a reply: nothing for a complete read; else
    /// `{partial, unread, warning}`, or a warning that the sequencer stopped answering.
    pub fn marks(&self) -> Value {
        if let Some(warning) = unread_warning(&self.unread, self.why.as_deref()) {
            return json!({ "partial": true, "unread": self.unread, "warning": warning });
        }
        if !self.healthy {
            return json!({ "warning": "The sequencer didn't answer a health check during this read, so these balances may be out of date. They update once it answers." });
        }
        Value::Null
    }
}

/// The last `names balance` read, per wallet and sequencer: the app asks for the balance,
/// the wallet and the accounts at once, and each would run the CLI (and catch the wallet
/// up with the chain, seconds) otherwise. The module answers one call at a time, so three
/// of those in a row held every other call (the node's, the app grants) past its timeout.
static BALANCE_SEEN: Mutex<Option<((PathBuf, PathBuf, String), Instant, BalanceRead)>> = Mutex::new(None);

/// Bumped by `forget_balance_of` (under `BALANCE_SEEN`'s lock), for every wallet (None) or one:
/// a balance read, or a slow wallet read (`SlowRead`), started before the wallet changed never
/// fills a cache after it.
static BALANCE_GENS: Mutex<(u64, std::collections::BTreeMap<PathBuf, u64>)> = Mutex::new((0, std::collections::BTreeMap::new()));

/// The generation of `wallet`'s reads: every wallet's, and its own.
pub fn balance_gen(wallet: &Path) -> (u64, u64) {
    let gens = BALANCE_GENS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    (gens.0, gens.1.get(wallet).copied().unwrap_or(0))
}

/// How long one `names balance` answers for.
const BALANCE_FRESH: Duration = Duration::from_secs(15);

/// `names balance`, read and checked (at most `BALANCE_FRESH` old), before `deadline`.
/// The CLI runs while the sequencer's health is checked beside it; each public 0 it prints
/// is read again from the sequencer (the October CLI prints 0 for a balance it could not
/// read), and so is each `unknown`: it stays unknown only when the module can't read it
/// either, and then says why in the sequencer's words. Fails when no public balance could be
/// read, or the CLI failed for another reason.
pub fn balance_read(setup: &Setup, deadline: registry::Deadline) -> Result<BalanceRead, String> {
    let key = (setup.program.clone(), setup.wallet.clone(), setup.sequencer.clone());
    let generation = {
        let seen = BALANCE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((seen_key, at, read)) = seen.as_ref() {
            if *seen_key == key && at.elapsed() < BALANCE_FRESH {
                return Ok(read.clone());
            }
        }
        balance_gen(&setup.wallet)
    };
    let probe = Probe::start(&setup.sequencer);
    // 0.21.18: no public account is read here (`--no-public`); each is read on its own, spaced
    // (`balance_book`), and shown here as last read. A tool older than that reads them all.
    let ((code, output, err), split) = run_split(setup, vec!["balance".to_owned()], "--no-public", BALANCE_PATIENCE, deadline, &probe)?;
    let mut rows = parse_all_balances(&output);
    // A tool that took the flag prints `not-read` for every public account; one that printed
    // balances anyway (a stand-in in tests) is read as before.
    let split = split && rows.iter().filter(|row| row["kind"] == "public").all(|row| row["not_read"] == true);
    if split {
        if code != Some(0) {
            return Err(probe.problem(deadline.at).unwrap_or_else(|| failure(&err, &output)));
        }
        fill_from_book(&mut rows, setup);
        let healthy = matches!(probe.answer(deadline.at), Some(Ok(())));
        let read = BalanceRead { output, rows, unread: Vec::new(), why: None, healthy };
        let mut seen = BALANCE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if balance_gen(&setup.wallet) == generation {
            *seen = Some((key, Instant::now(), read.clone()));
        }
        return Ok(read);
    }
    // A CLI that says it couldn't read some public balances exits 1 and still lists the
    // rest; any other failure is the read's.
    let some_unknown = rows.iter().any(|row| row["kind"] == "public" && row["balance"].is_null());
    if code != Some(0) && !(some_unknown && err.contains("public balance(s) are unknown")) {
        return Err(probe.problem(deadline.at).unwrap_or_else(|| failure(&err, &output)));
    }
    let mut why = if some_unknown { probe.problem(deadline.at) } else { None };
    if let Some(problem) = recheck_zeros(&mut rows, &setup.sequencer, deadline) {
        why.get_or_insert(problem);
    }
    let unread = unread_public(&rows);
    let why = if unread.is_empty() { None } else { why };
    let public = rows.iter().filter(|row| row["kind"] == "public").count();
    if public > 0 && unread.len() == public {
        return Err(why.unwrap_or_else(|| "could not reach the sequencer".to_owned()));
    }
    let healthy = matches!(probe.answer(deadline.at), Some(Ok(())));
    let read = BalanceRead { output, rows, unread, why, healthy };
    let mut seen = BALANCE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if balance_gen(&setup.wallet) == generation {
        *seen = Some((key, Instant::now(), read.clone()));
    }
    Ok(read)
}

/// Every account `names balance` lists and what it holds, `(Public/… or Private/…, balance)`,
/// from the shared read (at most `BALANCE_FRESH` old), and only from a complete one: a
/// balance the sequencer didn't give is never taken for anything.
/// Read by `deadline`: the asking call's, which all its reads share.
#[allow(dead_code)] // 0.21.18: membership is read from the wallet's own list (`holds_public`)
pub fn balances_by(setup: &Setup, deadline: registry::Deadline) -> Result<Vec<(String, u128)>, String> {
    let read = balance_read(setup, deadline)?;
    if !read.complete() {
        return Err(read.marks()["warning"].as_str().unwrap_or("the sequencer didn't answer").to_owned());
    }
    Ok(read.balances())
}

/// After the CLI changed the wallet, the next balance is read afresh.
pub fn forget_balance() {
    *BALANCE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// The wallet changed (a send, a job's end, an account made, another default, another network):
/// the next balance is read afresh, and a read of `wallet` (None: of any) already under way
/// never fills a cache after this, nor is a slow one adopted.
pub fn forget_balance_of(wallet: Option<&Path>) {
    let mut seen = BALANCE_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    {
        let mut gens = BALANCE_GENS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match wallet {
            Some(wallet) => *gens.1.entry(wallet.to_path_buf()).or_insert(0) += 1,
            None => gens.0 += 1,
        }
    }
    *seen = None;
}

/// Private accounts' npks, as an older CLI's `wallet account get --keys` prints them:
/// they never change, so each is asked once.
static NPKS: Mutex<std::collections::BTreeMap<String, String>> = Mutex::new(std::collections::BTreeMap::new());

/// The private accounts `names wallet account list` names (`/1/0 Private/<id>`), in order.
pub fn listed_private(output: &str) -> Vec<String> {
    output
        .split_whitespace()
        .filter_map(|word| word.strip_prefix("Private/"))
        .filter(|id| registry::parse_account(id).is_ok())
        .map(|id| format!("Private/{id}"))
        .collect()
}

/// The `npk <hex>` line of `names wallet account get --keys`.
pub fn parse_npk(output: &str) -> Option<String> {
    output.lines().find_map(|line| line.trim().strip_prefix("npk ")).map(str::trim)
        .filter(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_ascii_lowercase)
}

/// Every account of the wallet: `module account-list`, or, from a CLI too old for
/// it, what `names balance` lists, with each private account's npk from
/// `wallet account get --keys` (so names still find the account they're paid into).
/// A balance the sequencer didn't give is null, and the read names those accounts.
pub fn run_accounts_any(setup: &Setup) -> Result<AccountsRead, String> {
    match run_account_list(setup) {
        Err(problem) if problem == OLDER_CLI => {
            let read = balance_read(setup, registry::Deadline::after(CALL_BUDGET))?;
            let mut rows = read.rows.clone();
            // `names balance` leaves out private accounts that hold nothing, a name's new
            // receiving account among them; `wallet account list` has every one.
            let listed = run_text(setup, vec!["wallet".to_owned(), "account".to_owned(), "list".to_owned()], QUICK_PATIENCE).unwrap_or_default();
            for account in listed_private(&listed) {
                if !rows.iter().any(|row| row["account"] == account.as_str()) {
                    rows.push(json!({ "account": account, "kind": "private", "label": null, "balance": "0", "default": false, "public_key": null, "npk": null }));
                }
            }
            for row in rows.iter_mut().filter(|row| row["kind"] == "private") {
                let account = row["account"].as_str().unwrap_or_default().to_owned();
                let known = NPKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&account).cloned();
                let npk = known.or_else(|| {
                    let args = vec!["wallet".to_owned(), "account".to_owned(), "get".to_owned(), format!("--account-id={account}"), "--keys".to_owned()];
                    let npk = run_text(setup, args, QUICK_PATIENCE).ok().as_deref().and_then(parse_npk)?;
                    NPKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(account.clone(), npk.clone());
                    Some(npk)
                });
                row["npk"] = npk.map_or(Value::Null, Value::from);
            }
            Ok(AccountsRead { rows, unread: read.unread, why: read.why })
        }
        other => other,
    }
}

/// Runs the CLI with `command` and returns what it printed, or why it failed.
pub fn run_text(setup: &Setup, command: Vec<String>, patience: Duration) -> Result<String, String> {
    let (code, out, err) = run_capture(setup, command, patience)?;
    if code != Some(0) {
        return Err(failure(&err, &out));
    }
    Ok(out)
}

/// Runs the CLI with `command`: its exit code, what it printed, and what it
/// wrote to stderr.
fn run_capture(setup: &Setup, command: Vec<String>, patience: Duration) -> Result<(Option<i32>, String, String), String> {
    capture(setup.command(command), &setup.program, patience)
}

/// Runs the CLI with `command`: what it printed, or why it failed.
pub fn run_capture_text(setup: &Setup, command: Vec<String>, patience: Duration) -> Result<String, String> {
    let (code, out, err) = run_capture(setup, command, patience)?;
    if code != Some(0) {
        return Err(failure(&err, &out));
    }
    Ok(out)
}

/// What running a CLI command with stdin produced, even when it timed out after printing
/// part of its output (e.g. `submitted <hash>` before waiting for its block).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
    pub timed_out: bool,
    pub timeout_message: Option<String>,
}

/// Runs the CLI with `command`, giving it `input` on standard input: what it
/// printed, or why it failed. Nothing on standard input shows in the process list,
/// or in a log.
pub fn run_with_input(setup: &Setup, command: Vec<String>, input: &str, patience: Duration) -> Result<String, String> {
    let (code, out, err) = feed(setup.command(command), &setup.program, input, patience, None)?;
    if code != Some(0) {
        return Err(failure(&err, &out));
    }
    Ok(out)
}

/// Like [`run_with_input`], keeping whatever the CLI printed before a timeout or non-zero
/// exit so callers can tell whether a transaction was already submitted.
pub fn run_with_input_outcome(setup: &Setup, command: Vec<String>, input: &str, patience: Duration) -> Result<RunOutcome, String> {
    feed_outcome(setup.command(command), &setup.program, input, patience, None)
}

/// [`run_with_input_outcome`] for `names module send` of an app's approved call (Names 0.21.2,
/// round 8 C6): it stops waiting `after` once the CLI has printed `submitted <hash>` (the
/// transaction is with the sequencer; the caller follows it on the chain), and at most
/// `patience` in all. Nothing is stopped before it is submitted, short of `patience`. Stopped
/// after submitting, the outcome is `timed_out` with the hash in `out`.
pub fn run_send_outcome(setup: &Setup, command: Vec<String>, input: &str, patience: Duration, after: Duration) -> Result<RunOutcome, String> {
    crate::served::blocking("cli::feed");
    let mut process = setup.command(command);
    if !input.is_empty() {
        process.stdin(Stdio::piped());
    }
    process.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut tries = 0;
    let mut child = loop {
        match process.spawn() {
            Ok(child) => break child,
            Err(error) if error.raw_os_error() == Some(26) && tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("could not run the names CLI at {}: {error}", setup.program.display())),
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_owned();
        std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin, input.as_bytes());
        });
    }
    // Standard output is read line by line, to see `submitted <hash>` as it comes.
    let submitted: std::sync::Arc<Mutex<Option<Instant>>> = std::sync::Arc::new(Mutex::new(None));
    let seen = std::sync::Arc::clone(&submitted);
    let out = child.stdout.take().map(|stream| {
        std::thread::spawn(move || {
            use std::io::BufRead;
            let mut reader = std::io::BufReader::new(stream);
            let (mut text, mut line) = (String::new(), String::new());
            while reader.read_line(&mut line).is_ok_and(|read| read > 0) {
                if line.trim().starts_with("submitted ") {
                    if let Ok(mut at) = seen.lock() {
                        at.get_or_insert_with(Instant::now);
                    }
                }
                text.push_str(&line);
                line.clear();
            }
            text
        })
    });
    let err = child.stderr.take().map(|mut stream| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stream.read_to_string(&mut text);
            text
        })
    });
    let started = Instant::now();
    let waited = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(WaitOutcome::Exited(status.code())),
            Ok(None) => {
                let sent_at = submitted.lock().ok().and_then(|at| *at);
                if sent_at.is_some_and(|at| at.elapsed() >= after) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Ok(WaitOutcome::TimedOut("sent; the wallet stopped waiting for its block and follows it on the chain".to_owned()));
                }
                if started.elapsed() >= patience {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Ok(WaitOutcome::TimedOut(format!("the names CLI took more than {} s and was stopped", patience.as_secs())));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(error) => break Err(format!("lost track of the names CLI: {error}")),
        }
    };
    let out = out.map(|thread| thread.join().unwrap_or_default()).unwrap_or_default();
    let err = err.map(|thread| thread.join().unwrap_or_default()).unwrap_or_default();
    match waited? {
        WaitOutcome::Exited(code) => Ok(RunOutcome { code, out, err, timed_out: false, timeout_message: None }),
        WaitOutcome::TimedOut(message) => Ok(RunOutcome { code: None, out, err, timed_out: true, timeout_message: Some(message) }),
    }
}

/// Why the CLI failed, in its own words; a CLI older than the command asked of it
/// (clap's "unrecognized subcommand", whose last line only points at --help) says so.
pub fn failure(err: &str, out: &str) -> String {
    if err.contains("unrecognized subcommand") {
        return OLDER_CLI.to_owned();
    }
    let why = if last_line(err).is_empty() { last_line(out) } else { last_line(err) };
    format!("the names CLI failed: {}", crate::text::clean_remote(why, 300))
}

/// Whether the names CLI's error shows a request that went out and whose answer never came: what
/// it sent may have reached the chain. A connection that was never made sent nothing.
pub fn reply_lost(err: &str) -> bool {
    let err = err.to_ascii_lowercase();
    !["client error (connect)", "tcp connect error", "dns error"].iter().any(|mark| err.contains(mark))
        && [
            "client error (sendrequest)",
            "connection closed before message completed",
            "connection reset",
            "broken pipe",
            "operation timed out",
            // The client's own limit for an answer, and a proxy in front that gave up on one.
            "request timeout",
            "request rejected `5",
        ]
        .iter()
        .any(|mark| err.contains(mark))
}

/// Whether a job's log ends with a send whose answer never came: it may have gone through, and
/// nobody knows its hash. Never "didn't go through": the person would pay twice.
pub fn send_reply_lost(log: &str) -> bool {
    log.lines().any(|line| line.trim_start().starts_with("Error:") && line.contains("the sequencer did not accept"))
        && !log.lines().any(|line| line.trim_start().starts_with("submitted "))
        && reply_lost(log)
}

/// What is said of a send whose answer was lost ([`send_reply_lost`]).
pub const REPLY_LOST_LINE: &str = "The network gave no answer while this was being sent, so it may have gone through. Look at the balance in a few minutes before you send it again.";

/// What a names CLI too old for the command asked of it means to the person.
pub const OLDER_CLI: &str = "The names tool set for this network is older than this app and can't do this. The rest of the app still works.";

/// Runs `process` (the program at `program`) and waits for it, at most
/// `patience`: its exit code, what it printed, and what it wrote to stderr.
fn capture(process: Command, program: &Path, patience: Duration) -> Result<(Option<i32>, String, String), String> {
    feed(process, program, "", patience, None)
}

/// The same, with `input` on its standard input when there is any.
fn feed(process: Command, program: &Path, input: &str, patience: Duration, stop: Option<&std::sync::atomic::AtomicBool>) -> Result<CliOutput, String> {
    let outcome = feed_outcome(process, program, input, patience, stop)?;
    if outcome.timed_out {
        return Err(outcome.timeout_message.unwrap_or_else(|| format!("the names CLI took more than {} s and was stopped", patience.as_secs())));
    }
    Ok((outcome.code, outcome.out, outcome.err))
}

/// Like [`feed`], always joining stdout/stderr even when `patience` runs out so output
/// printed before the timeout (such as `submitted <hash>`) is never discarded.
fn feed_outcome(
    mut process: Command,
    program: &Path,
    input: &str,
    patience: Duration,
    stop: Option<&std::sync::atomic::AtomicBool>,
) -> Result<RunOutcome, String> {
    crate::served::blocking("cli::feed");
    if !input.is_empty() {
        process.stdin(Stdio::piped());
    }
    process.stdout(Stdio::piped()).stderr(Stdio::piped());
    // A program file another thread has just written can be held open for a moment by a fork
    // made at that instant ("Text file busy"): tried again shortly, a few times.
    let mut tries = 0;
    let mut child = loop {
        match process.spawn() {
            Ok(child) => break child,
            Err(error) if error.raw_os_error() == Some(26) && tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("could not run the names CLI at {}: {error}", program.display())),
        }
    };
    // Written from a thread: a large page can fill the pipe before the CLI reads it.
    if let Some(mut stdin) = child.stdin.take() {
        let mut input = input.to_owned();
        std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin, input.as_bytes());
            // The copy is overwritten once written (an import's request holds a signing key).
            // SAFETY: zero bytes are valid UTF-8, and the string is dropped right after.
            unsafe { input.as_bytes_mut() }.fill(0);
        });
    }
    let drain = |stream: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut stream) = stream {
                let _ = stream.read_to_string(&mut text);
            }
            text
        })
    };
    let out = drain(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let waited = wait_or_stop_outcome(&mut child, patience, stop);
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    match waited? {
        WaitOutcome::Exited(code) => Ok(RunOutcome { code, out, err, timed_out: false, timeout_message: None }),
        WaitOutcome::TimedOut(message) => Ok(RunOutcome { code: None, out, err, timed_out: true, timeout_message: Some(message) }),
    }
}

// ── Installing the CLI ──────────────────────────────────────────────────

/// The official installer, `gateway/public/install.sh`, as it was when this
/// module was built (`rust-lib/install.sh` is a copy; a test checks they
/// match). Running the copy built in, rather than one downloaded now, means a
/// swapped download can't change what runs or the release key it checks
/// against: the installer verifies each file's ed25519 signature with
/// `ssh-keygen -Y verify` against the key embedded in it, and its SHA-256.
pub const INSTALLER: &str = include_str!("../install.sh");
/// The job name for installing. A name never starts with `-`.
pub const INSTALL_JOB: &str = "-install";
/// The job name for installing the LEZ 0.4 names tool.
pub const INSTALL04_JOB: &str = "-install04";
/// The LEZ 0.4 names tool's installer: downloads `$NAMES04_URL` to a file of its own beside the
/// destination, checks its SHA-256 against `$NAMES04_SHA256` BEFORE it is made executable or run,
/// then moves it to `$NAMES_INSTALL_DIR/names-lez04`. A file that fails the check is deleted.
pub const INSTALLER04: &str = r#"set -eu
case "$(uname -s)/$(uname -m)" in
  Darwin/arm64) ;;
  *) echo "no build for $(uname -s)/$(uname -m): the LEZ 0.4 names tool is built for Apple silicon Macs only"; exit 3 ;;
esac
dest="$NAMES_INSTALL_DIR/names-lez04"
part="$NAMES_INSTALL_DIR/.names-lez04.download"
rm -f "$part"
echo "Downloading the LEZ 0.4 names tool…"
if ! curl -fL --retry 2 --connect-timeout 20 -o "$part" "$NAMES04_URL"; then
  rm -f "$part"; echo "could not download the LEZ 0.4 names tool: no network, or the release isn't there"; exit 4
fi
echo "Checking it…"
got=$(shasum -a 256 "$part" | cut -d' ' -f1)
if [ "$got" != "$NAMES04_SHA256" ]; then
  rm -f "$part"; echo "the download's SHA-256 is $got, not $NAMES04_SHA256: deleted, nothing installed"; exit 5
fi
chmod 755 "$part"
mv -f "$part" "$dest"
echo "installed $dest"
"#;
/// `names --version` answers at once.
const VERSION_PATIENCE: Duration = Duration::from_secs(20);

/// What a LEZ 0.4 names tool can do on this computer (`names prover-status`): `{run, prove, bare,
/// unchecked_max_fee}`. `bare`: it can't try a public call first (no r0vm, no in-process
/// prover), so it sends registry calls with their measured caps and makes no proofs. Err for a
/// tool too old to say (it has no such command).
pub fn prover_status(program: &Path) -> Result<Value, String> {
    if !is_executable(program) {
        return Err(format!("there is no program at {}", program.display()));
    }
    let mut process = Command::new(program);
    process.arg("prover-status").stdin(Stdio::null());
    let (code, out, _) = capture(process, program, VERSION_PATIENCE)?;
    let status: Value = serde_json::from_str(last_line(&out)).map_err(|_| "this names tool doesn't say what it can do".to_owned())?;
    if code != Some(0) || !status["bare"].is_boolean() {
        return Err("this names tool doesn't say what it can do".to_owned());
    }
    Ok(status)
}
/// Settings a person's network may need, passed on to the installer's curl.
const PROXY_VARS: [&str; 8] = ["http_proxy", "https_proxy", "all_proxy", "no_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"];

/// `<program> --version`, if it runs and says it is the names CLI: `names 0.5.0`.
pub fn version(program: &Path) -> Result<String, String> {
    if !is_executable(program) {
        return Err(format!("there is no program at {}", program.display()));
    }
    let mut process = Command::new(program);
    process.arg("--version").stdin(Stdio::null());
    let (code, out, err) = crate::served::local(|| capture(process, program, VERSION_PATIENCE))?;
    let line = last_line(&out);
    if code == Some(0) && line.starts_with("names ") {
        return Ok(line.to_owned());
    }
    let said = if last_line(&err).is_empty() { line } else { last_line(&err) };
    Err(format!("{} does not start: {said}", program.display()))
}

/// Whether RISC Zero's prover is where the CLI looks for it: next to it, or
/// wherever `RISC0_SERVER_PATH` says.
pub fn has_prover(program: &Path) -> bool {
    if std::env::var_os("RISC0_SERVER_PATH").is_some_and(|path| is_executable(Path::new(&path))) {
        return true;
    }
    let program = program.canonicalize().unwrap_or_else(|_| program.to_path_buf());
    program.parent().is_some_and(|dir| is_executable(&dir.join("r0vm")))
}

/// Whether this CLI can sign for the module: one from before LEZ 0.4 can't, and
/// can't talk to the chain either.
/// Whether the CLI at `program` has the command `command` (`<program> <command> --help`
/// answers). The October testnet build has no `receive`: run anyway, it failed as a job
/// with clap's "For more information, try '--help'." (receive-on-october-cli-starts-failing-job).
pub fn has_command(program: &Path, command: &str) -> bool {
    let mut process = Command::new(program);
    process.args([command, "--help"]).stdin(Stdio::null());
    capture(process, program, VERSION_PATIENCE).is_ok_and(|(code, _, _)| code == Some(0))
}

pub fn speaks_module(program: &Path) -> bool {
    let mut process = Command::new(program);
    process.args(["module", "--help"]).stdin(Stdio::null());
    capture(process, program, VERSION_PATIENCE).is_ok_and(|(code, _, _)| code == Some(0))
}

/// Whether the tool at `program` plainly lacks the `module` command: it ran and refused it.
/// A tool that could not be asked (slow first start, killed, busy disk) is not called too old
/// (0.19.5: Welcome said a good tool was too old after a slow first run).
pub fn refuses_module(program: &Path) -> bool {
    let mut process = Command::new(program);
    process.args(["module", "--help"]).stdin(Stdio::null());
    capture(process, program, VERSION_PATIENCE).is_ok_and(|(code, _, _)| code.is_some_and(|code| code != 0))
}

/// The installer's process: `/bin/sh <script>`, putting the CLI and the
/// prover in `bin` and the man pages in `man`. Nothing typed reaches it: its
/// environment is cleared and given only these folders, `HOME`, `TMPDIR` and
/// any proxy settings, so a stray `NAMES_DOWNLOAD_BASE` can't redirect it. `bin`
/// is put first on its `PATH`, which also keeps the installer from adding a
/// line to the person's shell startup file (it only does that when its folder
/// isn't on `PATH`).
pub fn install_process(script: &Path, bin: &Path, man: &Path) -> Command {
    let mut process = Command::new("/bin/sh");
    process
        .arg(script)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display()))
        .env("NAMES_INSTALL_DIR", bin)
        .env("NAMES_MAN_DIR", man)
        .stdin(Stdio::null());
    for var in ["HOME", "TMPDIR"].into_iter().chain(PROXY_VARS) {
        if let Some(value) = std::env::var_os(var) {
            process.env(var, value);
        }
    }
    process
}

/// Why an install failed, in plain words, from its log.
pub fn install_problem(log: &str) -> String {
    let has = |text: &str| log.contains(text);
    if has("no build for") {
        return "The names program doesn't run on this computer yet. It runs on Macs with Apple silicon and on Linux (x86_64).".to_owned();
    }
    if has("bad signature") || has("no signature published") {
        return "The download didn't pass the signature check, so nothing was installed. Try again later.".to_owned();
    }
    if has("checksum mismatch") {
        return "The download was damaged on the way, so nothing was installed. Try again.".to_owned();
    }
    if has("Could not resolve host") || has("Failed to connect") || has("Couldn't connect") || has("curl: (6)") || has("curl: (7)") || has("curl: (28)") || has("curl: (35)") {
        return "Couldn't reach the internet. Check your connection, then try again.".to_owned();
    }
    if has("curl: (22)") {
        return "The download isn't available right now. Try again later.".to_owned();
    }
    if has("libpcsclite") {
        return "It installed, but it needs the PC/SC library to start. On Debian or Ubuntu: sudo apt install libpcsclite1. On Fedora: sudo dnf install pcsc-lite-libs.".to_owned();
    }
    if let Some(line) = log.lines().find(|line| line.contains("does not start")) {
        return format!("It installed, but it doesn't start: {}", line.split_once("does not start:").map_or("", |(_, why)| why).trim());
    }
    if has("No space left") {
        return "There isn't enough free disk space. Free some up, then try again.".to_owned();
    }
    format!("The install stopped: {}", last_line(log))
}

/// What went wrong that the install survived, from its log: the prover
/// couldn't be fetched, so private changes can't be made yet.
pub fn install_warning(log: &str) -> Option<String> {
    log.contains("Could not install r0vm")
        .then(|| "The prover didn't download, so private changes can't be made yet. Press Install again to retry.".to_owned())
}

impl Jobs {
    /// Starts the installer `script` as a job, putting the CLI and the prover
    /// in `bin` and the man pages in `man`: `{id, name, kind, state, started}`.
    /// The script is written to the jobs folder and removed once it ends.
    /// Starts the LEZ 0.4 names tool's install (`INSTALLER04`) from `url`, checked against `sha256`.
    pub fn start_install04(&self, bin: &Path, url: &str, sha256: &str) -> Result<Value, String> {
        let id = self.prepare(INSTALL04_JOB)?;
        std::fs::create_dir_all(bin).map_err(|error| format!("cannot make {}: {error}", bin.display()))?;
        let file = self.scratch(&id, "sh");
        write_private(&file, INSTALLER04.as_bytes()).map_err(|error| format!("cannot write the installer: {error}"))?;
        let mut process = install_process(&file, bin, bin);
        process.env("NAMES04_URL", url).env("NAMES04_SHA256", sha256);
        self.start_process(&id, INSTALL04_JOB, "install04", process, "the installer", Some(file), None)
    }

    pub fn start_install(&self, script: &str, bin: &Path, man: &Path) -> Result<Value, String> {
        let id = self.prepare(INSTALL_JOB)?;
        for dir in [bin, man] {
            std::fs::create_dir_all(dir).map_err(|error| format!("cannot make {}: {error}", dir.display()))?;
        }
        let file = self.scratch(&id, "sh");
        write_private(&file, script.as_bytes()).map_err(|error| format!("cannot write the installer: {error}"))?;
        self.start_process(&id, INSTALL_JOB, "install", install_process(&file, bin, man), "the installer", Some(file), None)
    }
}

// ── Jobs ────────────────────────────────────────────────────────────────

/// A job's id: the name, then when it started. Only these characters reach a path.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 96 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The registrations the names CLI is finishing in the background for the wallet in `wallet`
/// (`names register` without `--wait` leaves one running, which proves and saves the wallet):
/// each as a running job, `{id, name, kind: "register", state: "running", started, background:
/// true}`. Only a process that still runs and is a `names register` counts, so one that died
/// (the computer was switched off) never holds the wallet.
pub fn background_registrations(wallet: &Path) -> Vec<Value> {
    let saved: Value = std::fs::read_to_string(wallet.join("names.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let Some(running) = saved["background"].as_object() else { return Vec::new() };
    running
        .iter()
        .filter_map(|(name, pid)| {
            let name = registry::parse_name(name).ok()?;
            let pid = pid.as_u64()?;
            if !alive(pid) || !is_registering(pid, &name) {
                return None;
            }
            Some(json!({
                "id": format!("register-{name}-background"),
                "name": name,
                "kind": "register",
                "state": "running",
                "started": saved["pending"][&name]["made"].clone(),
                "background": true,
            }))
        })
        .collect()
}

/// Whether process `pid` is a `names register <name>`, not some other process that got its id.
fn is_registering(pid: u64, name: &str) -> bool {
    Command::new("/bin/ps")
        .args(["-o", "command=", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| {
            let command = String::from_utf8_lossy(&out.stdout);
            let words: Vec<&str> = command.split_whitespace().collect();
            words.windows(2).any(|pair| pair[0] == "register" && pair[1] == name)
        })
}

/// How far the names tool is catching the wallet in `wallet` up with the chain, `{from, at, to}` in
/// blocks (cli/src/main.rs, `CatchUp`), or None. Only while it is fresh: a tool that was ended
/// leaves the last word behind.
pub fn catching_up(wallet: &Path) -> Option<Value> {
    let file = wallet.join("names-catchup.json");
    let age = std::fs::metadata(&file).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    if age > Duration::from_secs(45) {
        return None;
    }
    let said: Value = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    let (from, at, to) = (said["from"].as_u64()?, said["at"].as_u64()?, said["to"].as_u64()?);
    (from <= at && at <= to).then(|| json!({ "from": from, "at": at, "to": to }))
}

/// What to say when the wallet is busy with `job` (a running job, or a registration finishing
/// in the background), so nothing else that saves the wallet starts meanwhile.
pub fn busy_with(job: &Value) -> String {
    if job["background"] == true {
        return format!(
            "your wallet is busy finishing the registration of {}{}: it proves its last step on this computer and saves the wallet; wait for it to finish (`cli_mine` says when)",
            job["name"].as_str().unwrap_or("a name"),
            registry::NAME_SUFFIX
        );
    }
    format!(
        "your wallet is busy with \"{}\" (job {}); wait for it to finish",
        job["kind"].as_str().unwrap_or("a change"),
        job["id"].as_str().unwrap_or_default()
    )
}

fn alive(pid: u64) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// How a job that ended while no one watched it (the module restarted) went, from its
/// log: `done` when the CLI or the wallet printed that its change is in a block, else
/// `unknown` (it may have landed after the log stopped). With the reason. The LEZ wallet says which
/// block its transfer is in before it reads whether it reverted there, so an error after that
/// isn't a payment made.
pub fn ended_unwatched(log: &str) -> (&'static str, &'static str) {
    let failed = log.lines().any(|line| line.trim().starts_with("Error:"));
    let landed = log.lines().map(str::trim).any(|line| {
        line.starts_with("applied in block ")
            || line.starts_with("paid in block ")
            || line.starts_with("Transaction is included in block ") && !failed
            || line.starts_with("ready: ")
    });
    if landed {
        ("done", "the names module restarted while this ran; its log says it went through")
    } else {
        ("unknown", "the names module restarted while this ran, so how it ended is unknown; read the name or the balance again")
    }
}

/// The jobs directory: `<id>.json` (what the job is and how it ended),
/// `<id>.log` (the CLI's output) and, while it runs, the files it reads.
pub struct Jobs {
    pub dir: PathBuf,
}

/// How long a job may say nothing new before it is taken as stuck and stopped (0.21.16).
pub const STALL_LIMIT: Duration = Duration::from_secs(5 * 60);

/// The error a stalled job ends with.
pub fn stalled_words(limit: Duration) -> String {
    format!(
        "it made no progress for {} minutes, so Names Wallet stopped it and nothing more is sent from it",
        limit.as_secs() / 60
    )
}

/// A running job's note while the names tool waits for a batch from the same account to pause.
pub const WAITING_FOR_UPLOAD: &str = "Waiting for the current batch to pause (up to a minute)…";

/// Whether a running job's log says it waits for an account turn.
pub fn waiting_for_upload(log: &str) -> bool {
    let waiting = log.rfind("waiting for the upload from ");
    let got = log.rfind("the account is free; sending now");
    match (waiting, got) {
        (Some(waiting), Some(got)) => waiting > got,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Job name for a generic `calls` batch (cannot collide with any LNS name).
pub const BATCH_JOB: &str = crate::provider_batch::BATCH_JOB;

fn is_turn_job(name: Option<&str>) -> bool {
    name == Some(BATCH_JOB)
}

/// What a new job may run beside ([`Jobs::prepare_beside`]).
#[derive(Clone, Copy)]
enum Beside<'a> {
    /// Nothing but an install.
    Nothing,
    /// Turn-taking batches paid by another account, or (`true`) by this account when it takes turns.
    UploadsNotFrom(&'a str, bool),
}

/// An account written `Public/<id>` or bare, as the bare id.
fn bare_payer(account: &str) -> &str {
    account.trim().strip_prefix("Public/").unwrap_or(account.trim())
}


impl Jobs {
    fn path(&self, id: &str, extension: &str) -> PathBuf {
        self.dir.join(format!("{id}.{extension}"))
    }

    fn record(&self, id: &str) -> Option<Value> {
        let text = std::fs::read_to_string(self.path(id, "json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn write(&self, id: &str, record: &Value) {
        let _ = write_private(&self.path(id, "json"), record.to_string().as_bytes());
    }

    /// Checks that no job runs for `name`, clears out old jobs, and returns a
    /// fresh job id, with the directory made.
    pub fn prepare(&self, name: &str) -> Result<String, String> {
        self.prepare_with(name, false)
    }

    /// Like [`Self::prepare`] for a job that sends only public transactions from `payer`
    /// (`Public/<id>` or a bare id): it may start beside a turn-taking batch paid by ANOTHER
    /// account, or from the same account when the batch takes turns.
    pub fn prepare_paid_by(&self, name: &str, payer: &str) -> Result<String, String> {
        let payer = bare_payer(payer);
        if let Some(upload) = self.running().into_iter().find(|job| is_turn_job(job["name"].as_str()) && job["account"].as_str().map(bare_payer) == Some(payer)) {
            let id = upload["id"].as_str().unwrap_or_default();
            if !self.takes_turns(id) {
                return Err(format!(
                    "a batch job pays from this same account ({}), and its transactions hold the account's next nonces; send from another account, or once it ends (job {id})",
                    short_account(payer),
                ));
            }
        }
        self.prepare_beside(name, Beside::UploadsNotFrom(payer, true))
    }

    /// Whether job `id` takes its account's turn per step (its start line said `"turns": true`,
    /// 0.21.16 / 0.23): then a send from the same account may start beside it, and the batch
    /// pauses between steps for that send.
    pub fn takes_turns(&self, id: &str) -> bool {
        // The start line is the log's first: read from its head, as a long job's tail no
        // longer holds it (`whole_log` keeps the last FEE_LOG_BYTES).
        self.log_head(id, TURNS_HEAD_BYTES).lines().any(|line| {
            let line = line.trim();
            line.starts_with('{') && serde_json::from_str::<Value>(line).is_ok_and(|event| event["event"] == "start" && event["turns"] == true)
        })
    }

    /// The running batch/upload paid by `account` (`Public/<id>` or bare) that doesn't take
    /// turns, if any: its transactions hold the account's next nonces until it ends.
    pub fn upload_holding(&self, account: &str) -> Option<String> {
        let account = bare_payer(account);
        self.running()
            .into_iter()
            .filter(|job| is_turn_job(job["name"].as_str()) && job["account"].as_str().map(bare_payer) == Some(account))
            .filter_map(|job| job["id"].as_str().map(str::to_owned))
            .find(|id| !self.takes_turns(id))
    }

    fn prepare_with(&self, name: &str, _allow_parallel: bool) -> Result<String, String> {
        self.prepare_beside(name, Beside::Nothing)
    }

    fn prepare_beside(&self, name: &str, beside: Beside<'_>) -> Result<String, String> {
        for job in self.running() {
            if is_turn_job(job["name"].as_str()) {
                if let Some(id) = job["id"].as_str() {
                    self.stop_if_stalled(id, STALL_LIMIT);
                }
            }
        }
        private_dir(&self.dir).map_err(|error| format!("cannot make {}: {error}", self.dir.display()))?;
        if let Some(running) = self.running_for(name) {
            return Err(match name {
                INSTALL_JOB => format!("the names program is still being installed (job {running}); wait for it to finish"),
                WALLET_JOB => format!("your wallet is still busy with something else (job {running}); wait for it to finish"),
                BATCH_JOB => format!("a batch of calls is already running (job {running}); wait for it to finish"),
                _ => format!("a change to {name}{} is still being saved (job {running}); wait for it to finish", registry::NAME_SUFFIX),
            });
        }
        if name != INSTALL_JOB {
            if let Some(job) = self.running().into_iter().find(|job| {
                if job["name"] == INSTALL_JOB {
                    return false;
                }
                if let Beside::UploadsNotFrom(payer, same_if_turns) = beside {
                    if is_turn_job(job["name"].as_str()) && job["account"].as_str().is_some_and(|paid| bare_payer(paid) != payer) {
                        return false;
                    }
                    if same_if_turns && is_turn_job(job["name"].as_str()) && job["account"].as_str().is_some_and(|paid| bare_payer(paid) == payer) {
                        if job["id"].as_str().is_some_and(|id| self.takes_turns(id)) {
                            return false;
                        }
                    }
                }
                true
            }) {
                return Err(format!(
                    "your wallet is busy with \"{}\" (job {}); wait for it to finish",
                    job["kind"].as_str().unwrap_or("a change"),
                    job["id"].as_str().unwrap_or_default()
                ));
            }
        }
        self.forget_old();
        // A subname's dot becomes "--" (banned inside names, so it can't collide).
        let mut id = format!("{}-{}", name.replace('.', "--"), now_ms());
        while self.path(&id, "json").exists() {
            id.push('-');
            id.push('1');
        }
        Ok(id)
    }

    /// Stops job `id` when its log has said nothing new for `limit` (0.21.16): a step stuck
    /// without sending anything held the wallet for good. Its log says why, as its error; the
    /// work it did is kept (an upload's pieces in blocks, a registration's commitment), so
    /// trying it again carries on. A job run on a thread of this process is left alone.
    /// Whether it was stopped.
    pub fn stop_if_stalled(&self, id: &str, limit: Duration) -> bool {
        let Some(record) = self.record(id) else { return false };
        if record["state"] != "running" {
            return false;
        }
        let quiet = std::fs::metadata(self.path(id, "log")).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
        if !quiet.is_some_and(|quiet| quiet >= limit) {
            return false;
        }
        let Some(pid) = record["pid"].as_u64().and_then(|pid| i32::try_from(pid).ok()) else { return false };
        if pid as u32 == std::process::id() || !alive(pid as u64) {
            return false;
        }
        if let Ok(mut log) = std::fs::OpenOptions::new().append(true).open(self.path(id, "log")) {
            use std::io::Write as _;
            let _ = writeln!(log, "Error: {}", stalled_words(limit));
        }
        // Its own process group (`start_process`): the names tool and anything it started.
        // SAFETY: a plain kill of a process group this module started.
        unsafe {
            libc::kill(-pid, libc::SIGTERM);
        }
        true
    }

    /// A job's file for the CLI to read, such as a page's body.
    pub fn scratch(&self, id: &str, extension: &str) -> PathBuf {
        self.path(id, extension)
    }

    fn ids(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        entries
            .filter_map(|entry| {
                let file = entry.ok()?.file_name().into_string().ok()?;
                file.strip_suffix(".json").filter(|id| valid_id(id)).map(str::to_owned)
            })
            .collect()
    }

    /// The running job for `name`, if there is one.
    pub fn running_for(&self, name: &str) -> Option<String> {
        self.ids().into_iter().find(|id| {
            self.record(id).is_some_and(|record| record["name"] == name)
                && self.state(id).is_ok_and(|state| state["state"] == "running")
        })
    }

    /// Every job still running: `{id, name, kind, state, started}` each.
    pub fn running(&self) -> Vec<Value> {
        self.ids()
            .into_iter()
            .filter_map(|id| self.state(&id).ok())
            .filter(|state| state["state"] == "running")
            .collect()
    }

    fn forget_old(&self) {
        let now = now_ms();
        for id in self.ids() {
            let finished = self.record(&id).and_then(|record| record["finished"].as_u64());
            if finished.is_some_and(|at| now.saturating_sub(at) > KEEP_FINISHED_MS) {
                for extension in ["json", "log", "page", "sh"] {
                    let _ = std::fs::remove_file(self.path(&id, extension));
                }
            }
        }
    }

    /// Starts `names <command>` for `name` as job `id` and returns at once:
    /// `{id, name, kind, state, started}`. `scratch` is removed once it ends.
    pub fn start(
        &self,
        setup: &Setup,
        id: &str,
        name: &str,
        kind: &str,
        command: Vec<String>,
        scratch: Option<PathBuf>,
    ) -> Result<Value, String> {
        let what = format!("the names CLI at {}", setup.program.display());
        self.start_process(id, name, kind, setup.command(command), &what, scratch, None)
    }

    /// `start`, with the public account that pays for the job kept in its record (`account`):
    /// a ChunkTech upload's, so a Send from another account may run beside it.
    #[allow(clippy::too_many_arguments)]
    pub fn start_paid(
        &self,
        setup: &Setup,
        id: &str,
        name: &str,
        kind: &str,
        command: Vec<String>,
        scratch: Option<PathBuf>,
        account: &str,
    ) -> Result<Value, String> {
        let what = format!("the names CLI at {}", setup.program.display());
        self.start_process(id, name, kind, setup.command(command), &what, scratch, Some(account))
    }

    /// `start`, with `env` set for the CLI (`LOGOS_NAMES_DRY_RUN` for a check that sends nothing).
    pub fn start_with_env(&self, setup: &Setup, id: &str, name: &str, kind: &str, command: Vec<String>, env: &[(&str, &str)]) -> Result<Value, String> {
        let env: Vec<(&str, Option<&str>)> = env.iter().map(|&(k, v)| (k, Some(v))).collect();
        self.start_with_env_scratch(setup, id, name, kind, command, &env, None)
    }

    /// `start`, with `env` set (`Some`) or removed (`None`) for the CLI and an optional `scratch`
    /// file removed when the job ends.
    pub fn start_with_env_scratch(
        &self,
        setup: &Setup,
        id: &str,
        name: &str,
        kind: &str,
        command: Vec<String>,
        env: &[(&str, Option<&str>)],
        scratch: Option<PathBuf>,
    ) -> Result<Value, String> {
        let what = format!("the names CLI at {}", setup.program.display());
        let mut process = setup.command(command);
        for (key, value) in env {
            match value {
                Some(value) => process.env(key, value),
                None => process.env_remove(key),
            };
        }
        self.start_process(id, name, kind, process, &what, scratch, None)
    }

    /// Starts `process` (`what` says what it runs) as job `id` for `name`, and
    /// returns at once, as `start` does.
    fn start_process(
        &self,
        id: &str,
        name: &str,
        kind: &str,
        mut process: Command,
        what: &str,
        scratch: Option<PathBuf>,
        account: Option<&str>,
    ) -> Result<Value, String> {
        if !valid_id(id) {
            return Err(format!("not a job id: {id}"));
        }
        let log = create_private(&self.path(id, "log"))
            .map_err(|error| format!("cannot write the job's log: {error}"))?;
        let log_err = log.try_clone().map_err(|error| format!("cannot write the job's log: {error}"))?;
        // A job outlives this host (a send under way is never cut off), so it isn't told whose it is.
        process.env_remove(PARENT_ENV);
        // Its own process group: a signal meant for the host leaves it be.
        process.stdout(log).stderr(log_err).process_group(0);
        // "Text file busy" (a program file just written, held for a moment by another thread's
        // fork) is tried again shortly, as for the CLI's own runs.
        let mut spawned = process.spawn();
        for _ in 0..5 {
            match &spawned {
                Err(error) if error.raw_os_error() == Some(26) => {
                    std::thread::sleep(Duration::from_millis(50));
                    spawned = process.spawn();
                }
                _ => break,
            }
        }
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                if let Some(scratch) = &scratch {
                    let _ = std::fs::remove_file(scratch);
                }
                // No job was made, so no log of one is left either.
                let _ = std::fs::remove_file(self.path(id, "log"));
                return Err(format!("could not run {what}: {error}"));
            }
        };
        let started = now_ms();
        let mut record = json!({
            "id": id,
            "name": name,
            "kind": kind,
            "started": started,
            "pid": child.id(),
            "state": "running",
            "exit": null,
            "finished": null,
        });
        if let Some(account) = account {
            record["account"] = Value::from(account);
        }
        self.write(id, &record);
        if let Ok(mut watched) = WATCHED.lock() {
            watched.insert(id.to_owned());
        }
        let jobs = Jobs { dir: self.dir.clone() };
        let job = id.to_owned();
        let patience = if name == BATCH_JOB { UPLOAD_PATIENCE } else { JOB_PATIENCE };
        std::thread::spawn(move || {
            let outcome = wait(&mut child, patience);
            record["finished"] = Value::from(now_ms());
            match outcome {
                Ok(code) => {
                    record["exit"] = code.map_or(Value::Null, Value::from);
                    record["state"] = Value::from(if code == Some(0) { "done" } else { "failed" });
                }
                Err(why) => {
                    record["state"] = Value::from("failed");
                    record["error"] = Value::from(why);
                }
            }
            // Gone before the job reads as ended, so nothing that sees it ended finds the file.
            if let Some(scratch) = scratch {
                let _ = std::fs::remove_file(scratch);
            }
            jobs.write(&job, &record);
            if let Ok(mut watched) = WATCHED.lock() {
                watched.remove(&job);
            }
        });
        Ok(json!({ "id": id, "name": name, "kind": kind, "state": "running", "started": started }))
    }

    /// Runs `work` on a background thread as job `id` for `name` (with its own log file,
    /// private work folder removed on finish, and `WATCHED` tracking, like [`Self::start`]).
    pub fn start_thread_job<F>(
        &self,
        id: &str,
        name: &str,
        kind: &str,
        work: F,
    ) -> Result<Value, String>
    where
        F: FnOnce(&Path, &Path) -> Result<(), String> + Send + 'static,
    {
        self.start_thread_job_paid(id, name, kind, None, work)
    }

    /// `start_thread_job`, with the public account that pays kept in its record, as `start_paid`.
    pub fn start_thread_job_paid<F>(
        &self,
        id: &str,
        name: &str,
        kind: &str,
        account: Option<&str>,
        work: F,
    ) -> Result<Value, String>
    where
        F: FnOnce(&Path, &Path) -> Result<(), String> + Send + 'static,
    {
        if !valid_id(id) {
            return Err(format!("not a job id: {id}"));
        }
        let log_path = self.path(id, "log");
        create_private(&log_path).map_err(|error| format!("cannot write the job's log: {error}"))?;
        let work_dir = self.path(id, "work");
        if let Err(error) = private_dir(&work_dir) {
            let _ = std::fs::remove_file(&log_path);
            return Err(format!("cannot make the job's work folder: {error}"));
        }
        let started = now_ms();
        let mut record = json!({
            "id": id,
            "name": name,
            "kind": kind,
            "started": started,
            "pid": std::process::id(),
            "state": "running",
            "exit": null,
            "finished": null,
        });
        if let Some(account) = account {
            record["account"] = Value::from(account);
        }
        self.write(id, &record);
        if let Ok(mut watched) = WATCHED.lock() {
            watched.insert(id.to_owned());
        }
        let jobs = Jobs { dir: self.dir.clone() };
        let job = id.to_owned();
        std::thread::spawn(move || {
            let outcome = work(&log_path, &work_dir);
            record["finished"] = Value::from(now_ms());
            match outcome {
                Ok(()) => {
                    record["exit"] = Value::from(0);
                    record["state"] = Value::from("done");
                }
                Err(why) => {
                    record["exit"] = Value::from(1);
                    record["state"] = Value::from("failed");
                    record["error"] = Value::from(why);
                }
            }
            let _ = std::fs::remove_dir_all(&work_dir);
            jobs.write(&job, &record);
            if let Ok(mut watched) = WATCHED.lock() {
                watched.remove(&job);
            }
        });
        Ok(json!({ "id": id, "name": name, "kind": kind, "state": "running", "started": started }))
    }

    /// The last lines of a job's log.
    fn tail(&self, id: &str) -> String {
        let Ok(mut file) = std::fs::File::open(self.path(id, "log")) else { return String::new() };
        let length = file.metadata().map_or(0, |meta| meta.len());
        let _ = file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)));
        let mut bytes = Vec::new();
        let _ = file.read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n")
    }

    /// The first `bytes` of a job's output.
    fn log_head(&self, id: &str, bytes: u64) -> String {
        let Ok(file) = std::fs::File::open(self.path(id, "log")) else { return String::new() };
        let mut head = Vec::new();
        let _ = file.take(bytes).read_to_end(&mut head);
        String::from_utf8_lossy(&head).into_owned()
    }

    /// The job's output, its last [`FEE_LOG_BYTES`] if it is longer.
    pub fn whole_log(&self, id: &str) -> String {
        let Ok(mut file) = std::fs::File::open(self.path(id, "log")) else { return String::new() };
        let length = file.metadata().map_or(0, |meta| meta.len());
        let _ = file.seek(SeekFrom::Start(length.saturating_sub(FEE_LOG_BYTES)));
        let mut bytes = Vec::new();
        let _ = file.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// `{id, name, kind, state, started, finished, exit, log_tail}`, where
    /// `state` is `running`, `done` or `failed`.
    pub fn state(&self, id: &str) -> Result<Value, String> {
        if !valid_id(id) {
            return Err(format!("not a job id: {id}"));
        }
        let mut record = self.record(id).ok_or_else(|| format!("there is no job {id}"))?;
        if record["state"] == "running" {
            let watched = WATCHED.lock().is_ok_and(|watched| watched.contains(id));
            if !watched && !record["pid"].as_u64().is_some_and(alive) {
                // The watcher writes the outcome before it lets go of the job, so a job it
                // just finished has its outcome on disk now: read it again before deciding.
                match self.record(id).filter(|again| again["state"] != "running") {
                    Some(ended) => record = ended,
                    // Started before the module last restarted: nothing waits on it, so how
                    // it ended is read from what it printed, or is unknown, never "failed".
                    None => {
                        let log = self.whole_log(id);
                        let (state, why) = ended_unwatched(&log);
                        record["state"] = Value::from(state);
                        record["error"] = Value::from(why);
                    }
                }
            }
        }
        let tail = self.tail(id);
        record["log_tail"] = Value::from(match record["error"].as_str() {
            Some(why) if tail.is_empty() => why.to_owned(),
            Some(why) => format!("{tail}\n{why}"),
            None => tail,
        });
        if let Some(fields) = record.as_object_mut() {
            fields.remove("pid");
        }
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.26.10: a kept list shows a public account as read since; a private one, one the book didn't
    /// give, and the History's own balances are left alone.
    #[test]
    fn a_kept_reply_shows_what_was_read_since() {
        let known: std::collections::BTreeMap<String, crate::balance_book::Known> = [("Public/A".to_owned(), crate::balance_book::Known { balance: "9".into(), name: Value::Null, at: 50 })].into();
        let mut rows = json!([
            { "account": "Public/A", "kind": "public", "balance": "1", "known_at": 10, "from_book": true },
            { "account": "Public/A", "kind": "public", "balance": "1" },
            { "account": "Private/A", "kind": "private", "balance": "1" },
            { "account": "Public/B", "kind": "public", "balance": "1", "from_book": true },
        ]);
        refill_from_book(&mut rows, &known);
        assert_eq!(rows.as_array().unwrap().iter().map(|row| row["balance"].as_str().unwrap()).collect::<Vec<_>>(), ["9", "1", "1", "1"]);
        assert_eq!(rows[0]["known_at"], 50);
        let mut value = json!({ "account": "P", "balance": "3", "public": { "account": "A", "balance": "1" }, "accounts": [{ "account": "Public/A", "kind": "public", "balance": null }, { "account": "Private/A", "kind": "private", "balance": "3" }] });
        refill_from_book(&mut value, &known);
        assert_eq!((value["public"]["balance"].as_str(), value["accounts"][0]["balance"].as_str(), value["accounts"][1]["balance"].as_str(), value["balance"].as_str()), (Some("9"), Some("9"), Some("3"), Some("3")));
        // Never read: unknown, not 0.
        let mut value = json!({ "accounts": [{ "account": "Public/Z", "kind": "public", "balance": null }] });
        refill_from_book(&mut value, &known);
        assert_eq!(value["accounts"][0]["balance"], Value::Null);
        refill_from_book(&mut Value::Null, &known);
    }

    #[test]
    fn a_claims_payer_and_credits_are_read_from_its_log() {
        let a = "Private/DetM9mjtAHfGp4rqpRNVWBkMjUr2rtEdCUGq3T8rNCdQ";
        let b = "Private/9Dk3Yx4ZQnHxAZ2c4pkuDZ7cHKu8M1NC2vWqzTzS2r8q";
        let log = format!(
            "fee: about 5070616, at most 8239751 (each claim, paid from {a} inside the proof)\nreceiving 1000 into {b}; proving it on this computer (several minutes)\nsubmitted ab\nreceived in block 969; {b} now holds 955121\nreceiving 5 into {a}; proving it\nError: the claim was not applied\nfee paid: 5070616\nfee paid from {a}\n"
        );
        let (payer, claims) = parse_claims(&log);
        assert_eq!(payer.as_deref(), Some(a));
        assert_eq!(claims, vec![(b.to_owned(), 1000)], "only the claim that landed");
    }

    #[test]
    fn a_changed_wallet_file_is_noticed_once() {
        let dir = scratch_dir("wallet-changed");
        std::fs::write(dir.join(STORAGE_FILE), "{}").unwrap();
        assert!(wallet_changed(&dir), "the first look");
        assert!(!wallet_changed(&dir), "nothing changed");
        // A catch-up rewrites the file with the same accounts: no change.
        std::fs::write(dir.join(STORAGE_FILE), "{\"key_chain\":{\"accounts\":[]},\"last_synced\":7}").unwrap();
        assert!(!wallet_changed(&dir), "the same (no) accounts");
        // An import adds one.
        std::fs::write(dir.join(STORAGE_FILE), "{\"key_chain\":{\"accounts\":[{\"ImportedPublic\":{\"account_id\":\"7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR\",\"pub_sign_key\":\"MARKER\"}}]}}").unwrap();
        assert!(wallet_changed(&dir), "the import is noticed");
        assert!(!wallet_changed(&dir), "once");
        std::fs::remove_file(dir.join(STORAGE_FILE)).unwrap();
        assert!(wallet_changed(&dir), "a wallet gone is a change too");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 0.21.6: a sent payment's row had no hash (pay/pay_account), so it couldn't be opened.
    #[test]
    fn a_jobs_transaction_is_read_from_either_log_form() {
        let a = "5eac9543579224457bf057d301bf31f54d51a3616c62becacbf89fb4bb12c886";
        let b = "7609691696824aaae33d2282723e4f37d54147540e354593a2c271b9aa790a21";
        assert_eq!(job_tx_hash(&format!("Transaction hash is {a}\nTransaction is included in block 11175\nfee paid: 4432\n")).as_deref(), Some(a));
        assert_eq!(job_tx_hash(&format!("paying 1000000 to jefdiesel\nsubmitted {b}\npaid in block 11179\nfee paid: 4432\n")).as_deref(), Some(b));
        assert_eq!(job_tx_hash(&format!("submitted {}\n", a.to_uppercase())).as_deref(), Some(a));
        assert_eq!(job_tx_hash("submitted deposit 9F3A00\n"), None);
        assert_eq!(job_tx_hash("submitted ab\nError: refused\n"), None);
        assert_eq!(job_tx_hash(""), None);
        // 0.21.20: a send whose wait ended before its block is told apart from a refusal.
        assert!(not_seen_yet(&format!("Transaction hash is {a}\nError: not seen yet, still checking: the transaction was sent\n")));
        assert!(not_seen_yet("Transaction hash is x\nError: Transaction not found in preconfigured amount of blocks\n"));
        assert!(!not_seen_yet("Error: insufficient balance\n"));
        assert!(not_seen_yet("submitted ab\nError: the transfer was not applied\n\nCaused by:\n    ab was not applied: it was not in a block after 120 s.\n"), "an older tool's words");
        assert!(!not_seen_yet("submitted ab\nError: the transfer was not applied\n\nCaused by:\n    ab was included in block 9 but reverted: its fee was charged\n"));
    }

    /// "Nothing was sent" is said only of the exact ways the tools stop before sending.
    #[test]
    fn remote_never_sent_is_only_a_known_refusal_before_sending() {
        let who = "Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";
        let hash = "ab".repeat(32);
        for (log, to) in [
            (format!("paying 7 to jef.lez (x)\nfee: about 5, at most 7 (a public transfer)\nError: {who} holds 5; sending 7 needs about 128000 more for the fee\n"), "jef"),
            (format!("Error: {who} holds 1,200, less than 7,000,000. Nothing was sent."), "jef"),
            (format!("Error: {who} holds 1,200; sending 1,100 also needs up to 64,000 held for the fee while it runs. Send a little less. Nothing was sent."), "x"),
            (format!("Error: {}\n", crate::pay_address::UNSEEN_ACCOUNT_MSG), "Public/x"),
            ("Error: jef is not registered\n".to_owned(), "Jef"),
            ("Error: jef has no public account set\n".to_owned(), "jef"),
            ("Error: this wallet is encrypted; set LEE_WALLET_PASSWORD or run in a terminal to unlock it".to_owned(), "jef"),
        ] {
            assert!(never_sent(&log, to), "{log}");
            assert!(!never_sent(&format!("submitted {hash}\n{log}"), to), "it was sent: {log}");
            assert!(!never_sent(&format!("Transaction hash is {hash}\n{log}"), to), "it was sent: {log}");
            assert!(!never_sent(&format!("{log}\nError: another"), to), "{log}");
            assert!(!never_sent(&format!("{}\n{log}", "x".repeat(FEE_LOG_BYTES as usize)), to), "the start of the log is gone");
        }
        for log in [
            "",
            "paying 7 to jef.lez (x)",
            // The reply was lost, or the sequencer refused: only the chain knows.
            "Error: the sequencer did not accept the transfer\n\nCaused by:\n    0: error sending request\n    1: Connection refused (os error 61)",
            "Error: the sequencer did not accept the transfer\n\nCaused by:\n    jef is not registered",
            "Error: Connection refused (os error 61)",
            "Error: nothing was sent: the transfer of 7 was included in a block but did not run, since the payer could not hold it and the fee together; its fee was still taken",
            // Words in another's name, or around the known ones.
            "Error: reverted is not registered",
            "Error: bob is not registered",
            "Error: transfer x was included in block 5 but jef was not credited",
            "Error: Public/me holds 5; sending 7 needs about 1 more for the fee",
            "Error: it reverted",
            "Nothing was sent.",
        ] {
            assert!(!never_sent(log, "jef"), "{log}");
        }
    }

    #[test]
    fn remote_a_payment_nobody_watched_is_read_from_its_log() {
        let hash = "ab".repeat(32);
        for (log, says) in [
            (format!("paying 7 to jef.lez (x)\nsubmitted {hash}\npaid in block 9\nfee paid: 5\n"), "done"),
            (format!("Transaction hash is {hash}\nTransaction is included in block 9\n"), "done"),
            (format!("Transaction hash is {hash}\nTransaction is included in block 9\nError: {hash} was included in block 9 but reverted"), "unknown"),
            (format!("submitted {hash}\n"), "unknown"),
            ("paying 7 to jef.lez (paid in block 9)\n".to_owned(), "unknown"),
        ] {
            assert_eq!(ended_unwatched(&log).0, says, "{log}");
        }
    }

    #[test]
    fn fee_lines_add_up_and_nothing_else_counts() {
        assert_eq!(parse_fee("submitted x\napplied in block 3"), Value::Null);
        let log = "fee: about 10, at most 20 (gas: 1 cycles, limit 2)\nfee paid: 9\nstep 2\nfee: about 5, at most 7 (paid inside the proof)\nfee: about x, at most 7 (bad)\nfee paid: nope";
        assert_eq!(parse_fee(log), json!({ "about": "15", "at_most": "27", "paid": "9" }));
        assert_eq!(parse_fee("fee: about 5, at most 7 (a public transfer)"), json!({ "about": "5", "at_most": "7", "paid": null }));
    }

    fn scratch_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("logos-names-cli-{label}-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).expect("a temp dir");
        dir
    }

    /// A stand-in CLI: a shell script that prints each argument as `[arg]`,
    /// then the wallet it was given, then runs `tail`.
    fn fake_cli(dir: &Path, tail: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("names");
        let script = format!(
            "#!/bin/sh\nfor arg in \"$@\"; do printf '[%s]\\n' \"$arg\"; done\necho \"wallet=$LEE_WALLET_HOME_DIR\"\n{tail}\n"
        );
        std::fs::write(&path, script).expect("the script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("executable");
        path
    }

    fn setup(dir: &Path, tail: &str) -> Setup {
        let wallet = dir.join("wallet");
        std::fs::create_dir_all(&wallet).expect("a wallet dir");
        std::fs::write(wallet.join(STORAGE_FILE), "{}").expect("a wallet");
        Setup {
            program: fake_cli(dir, tail),
            wallet,
            registry: Some("7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U".into()),
            sequencer: "https://testnet.lez.logos.co".into(),
        }
    }

    fn finished(jobs: &Jobs, id: &str) -> Value {
        for _ in 0..200 {
            let state = jobs.state(id).expect("a job");
            if state["state"] != "running" {
                return state;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("job {id} did not finish");
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    /// 0.21.16: a job that says nothing for longer than any step waits silently is stopped,
    /// and ends failed with why; one still talking is not.
    #[test]
    fn a_job_that_says_nothing_for_long_is_stopped_with_why() {
        let dir = scratch_dir("stalled");
        let setup = setup(&dir, "sleep 30");
        let jobs = Jobs { dir: dir.join("jobs") };
        let id = jobs.prepare(BATCH_JOB).unwrap();
        jobs.start(&setup, &id, BATCH_JOB, "calls", strings(&["calls"]), None).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!jobs.stop_if_stalled(&id, Duration::from_secs(60)), "it spoke a moment ago");
        assert!(jobs.stop_if_stalled(&id, Duration::ZERO));
        let ended = finished(&jobs, &id);
        assert_eq!(ended["state"], "failed", "{ended}");
        assert!(ended["log_tail"].as_str().unwrap().contains("made no progress for 0 minutes, so Names Wallet stopped it"), "{ended}");
        assert!(failure_cause(ended["log_tail"].as_str().unwrap()).contains("made no progress"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn takes_turns_reads_start_line_from_log_head() {
        let dir = scratch_dir("turns-head");
        let jobs = Jobs { dir: dir.join("jobs") };
        private_dir(&jobs.dir).unwrap();
        let start = "{\"event\":\"start\",\"turns\":true,\"total\":900}\n";
        let item = "{\"event\":\"item_done\",\"index\":1,\"tx\":\"aa50da8ea12e745e78e08048b3d5402623dff288621b6f7c8b3ee100d6a2745d\"}\n";
        let long = format!("{start}{}", item.repeat(usize::try_from(FEE_LOG_BYTES).unwrap() / item.len() + 10));
        jobs.write("-batch-1", &json!({ "id": "-batch-1", "name": BATCH_JOB, "kind": "calls", "account": "Public/x", "started": 1, "pid": std::process::id(), "state": "running", "exit": null, "finished": null }));
        std::fs::write(jobs.path("-batch-1", "log"), &long).unwrap();
        assert!(!jobs.whole_log("-batch-1").contains("\"start\""), "the tail lost the start line");
        assert!(jobs.takes_turns("-batch-1"), "read from the head");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn set_text_passes_values_verbatim_after_the_terminator() {
        let hostile = "it's \"quoted\"\n$(rm -rf ~); `id` | --replace";
        assert_eq!(
            set_text_args("Jef.LEZ", " chat ", hostile).unwrap(),
            strings(&["set-text", "--", "jef", "chat", hostile])
        );
        // A value that looks like an option is still a positional after `--`.
        assert_eq!(set_text_args("jef", "bio", "--help").unwrap()[4], "--help");
        assert!(set_text_args("jef", "Bad Key", "x").is_err());
        assert!(set_text_args("jef", "a=b", "x").is_err());
    }

    #[test]
    fn names_with_shell_metacharacters_are_refused() {
        for name in ["jef; rm -rf ~", "$(id)", "jef`id`", "a|b", "jef\nbob", "../jef", "-jef", "jef lez", "\"jef\"", "jef&"] {
            assert!(set_text_args(name, "chat", "x").is_err(), "{name:?}");
            assert!(set_page_args(name, "text/plain", None).is_err(), "{name:?}");
            assert!(profile_args(name, &[("bio".into(), "x".into())], false).is_err(), "{name:?}");
        }
    }

    #[test]
    fn profile_entries_map_to_the_cli_options() {
        let entries = vec![
            ("display".to_owned(), "-Jef \"the\" one\nline two".to_owned()),
            ("bio".to_owned(), String::new()),
            ("theme".to_owned(), "dark".to_owned()),
            ("color".to_owned(), "#96d678".to_owned()),
            ("font".to_owned(), "mono".to_owned()),
            ("cid".to_owned(), "zDv=x".to_owned()),
            ("chat".to_owned(), "a=b; c".to_owned()),
            ("avatar".to_owned(), "data:image/png;base64,AAAA".to_owned()),
        ];
        let made = profile_args("jef.lez", &entries, false).unwrap();
        assert_eq!(
            made.args,
            strings(&[
                "profile",
                "--display=-Jef \"the\" one\nline two",
                "--clear=bio",
                "--theme=dark",
                "--color=#96d678",
                "--font=mono",
                "--cid=zDv=x",
                "--set=chat=a=b; c",
                "--set=avatar=data:image/png;base64,AAAA",
                "--",
                "jef",
            ])
        );
        assert!(made.skipped.is_empty());
        // With replace, an avatar already in the record is kept.
        let kept = profile_args("jef", &entries[7..], true).unwrap();
        assert_eq!(kept.args, strings(&["profile", "--set=avatar=data:image/png;base64,AAAA", "--replace", "--", "jef"]));
        // Pictures as the app makes them, up to their own limit; nothing else is a picture.
        let banner = format!("data:image/jpeg;base64,{}", "A".repeat(4800));
        assert_eq!(profile_args("jef", &[("banner".into(), banner.clone())], false).unwrap().args[1], format!("--set=banner={banner}"));
        assert!(profile_args("jef", &[("banner".into(), "https://example.com/a.png".into())], false).is_err());
        assert!(profile_args("jef", &[("banner".into(), format!("data:image/png;base64,{}", "A".repeat(8200)))], false).is_err());
        assert!(profile_args("jef", &[("bio".into(), "x".repeat(513))], false).is_err());
        // Only an avatar that is neither: nothing for the CLI to do.
        assert!(profile_args("jef", &[("avatar".into(), "https://example.com/a.png".into())], false).unwrap_err().contains("PNG file"));
        assert!(profile_args("jef", &[], false).is_err());
        assert!(profile_args("jef", &[("theme".into(), "neon".into())], false).is_err());
        assert!(profile_args("jef", &[("color".into(), "red".into())], false).is_err());
        assert!(profile_args("jef", &[("Bad".into(), "x".into())], false).is_err());
    }

    #[test]
    fn an_avatar_is_passed_only_as_a_png_file() {
        let dir = scratch_dir("avatar");
        let png = dir.join("me.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let other = dir.join("me.txt");
        std::fs::write(&other, b"not a png").unwrap();
        let png_text = png.to_string_lossy().into_owned();
        let made = profile_args("jef", &[("avatar".into(), png_text.clone())], false).unwrap();
        assert_eq!(made.args, strings(&["profile", &format!("--avatar={png_text}"), "--", "jef"]));
        assert!(made.skipped.is_empty());
        for value in [other.to_string_lossy().into_owned(), "me.png".to_owned(), "/no/such.png".to_owned()] {
            assert!(profile_args("jef", &[("avatar".into(), value)], false).is_err());
        }
        assert_eq!(profile_args("jef", &[("avatar".into(), String::new())], false).unwrap().args[1], "--clear=avatar");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_page_is_set_from_a_file_or_cleared() {
        let file = Path::new("/tmp/jobs/jef-1.page");
        assert_eq!(
            set_page_args("jef", " text/html; charset=utf-8 ", Some(file)).unwrap(),
            strings(&["set-page", "--content-type=text/html; charset=utf-8", "--", "jef", "/tmp/jobs/jef-1.page"])
        );
        assert_eq!(set_page_args("jef", "", None).unwrap(), strings(&["clear-page", "--", "jef"]));
        assert!(set_page_args("jef", "text/html\n--replace", Some(file)).is_err());
    }

    #[test]
    fn the_module_registry_and_sequencer_lead_the_argv() {
        let dir = scratch_dir("argv");
        let setup = setup(&dir, "exit 0");
        assert_eq!(
            setup.argv(mine_args()),
            strings(&["--program=7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U", "--rpc=https://testnet.lez.logos.co", "mine"])
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn board_commands_check_their_input() {
        assert_eq!(
            post_args("Jef", "-hi", &["zDvZ1".into()], "ada/3").unwrap(),
            strings(&["post", "--as=jef", "--cid=zDvZ1", "--reply=ada/3", "--", "-hi"])
        );
        assert!(post_args("jef", "", &[], "").is_err());
        assert!(post_args("jef", &"x".repeat(1025), &[], "").is_err());
        assert!(post_args("jef", "hi", &["a b".into()], "").is_err());
        assert!(post_args("jef", "hi", &[], "ada").is_err());
        assert!(post_args("jef; rm", "hi", &[], "").is_err());
        // nul-in-post-text-raw-error: a NUL reached the spawn (an OS error naming the CLI's path).
        for bad in ["a\u{0}b", "bell\u{7}", "esc\u{1b}[2J"] {
            assert!(post_args("carol", bad, &[], "").unwrap_err().contains("control characters"), "{bad:?}");
            assert!(set_text_args("carol", "bio", bad).unwrap_err().contains("control characters"), "{bad:?}");
        }
        assert!(post_args("carol", "two\nlines\tand a tab", &[], "").is_ok());
        assert_eq!(like_args("jef", "@ada/0", true).unwrap(), strings(&["like", "--as=jef", "--undo", "--", "ada/0"]));
        assert_eq!(hide_args("jef/2").unwrap(), ("jef".to_owned(), strings(&["hide", "--", "jef/2"])));
        assert!(hide_args("jef/x").is_err());
        let id = "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";
        assert_eq!(like_args("jef", id, false).unwrap(), strings(&["like", "--as=jef", "--", id]));
        assert_eq!(hide_args(id).unwrap().0, "board");
        assert!(post_args("jef", "hi", &[], "not-a-post").is_err());
        assert_eq!(pay_args("Ada", "1,000").unwrap(), strings(&["pay", "--", "ada", "1000"]));
        assert!(pay_args("ada", "0").is_err());
        assert!(pay_args("ada", "-5").is_err());
        assert!(pay_args("ada", "1e9").is_err());
        let to = "9uwkVJuXScDwLKVtQMcHFU9Hvb3uZjiEDVvDv4PYjCfM";
        assert_eq!(transfer_args("Ada", &format!("Public/{to}")).unwrap(), strings(&["transfer", "--", "ada", &format!("Public/{to}")]));
        assert_eq!(transfer_args("ada", &format!("Private/{to}")).unwrap()[3], format!("Private/{to}"));
        assert!(transfer_args("ada", "bob").is_err(), "a name is not a holder");
        // account-prefix-double-strip: a second prefix inside was dropped and the rest sent.
        assert_eq!(bridge_to(&format!("Public/{to}")).unwrap(), Some(BridgeTo { account: to.to_owned(), key: None }));
        assert_eq!(bridge_to("  ").unwrap(), None);
        // By the account's public key (what LEZ 0.4 needs for an account the wallet doesn't
        // hold): the account is the key's, and the CLI is given the key.
        let key = "00f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
        let by_key = bridge_to(key).unwrap().unwrap();
        assert_eq!(by_key.account, registry::account_text(&crate::deposit::key_account(&crate::deposit::public_key_text(key).unwrap())));
        assert_eq!(by_key.arg(), key);
        assert_eq!(bridge_args("5", &by_key.arg(), &"39".repeat(32), "", false).unwrap()[1], format!("--to={key}"));
        // A key with an unknown KeyType tag LEZ would not accept is refused before anything runs.
        let off = bridge_to("01eefdea4cdb677750a420fee807eacf21eb9898ae79b9768766e4faa04a2d4a34").unwrap_err();
        assert!(off.contains("isn't a public key LEZ accepts") && off.ends_with("Nothing was sent."), "{off}");
        for bad in [format!("Public/Private/{to}"), format!("Public/Public/{to}"), format!("Private/{to}"), to.to_owned()] {
            assert!(bridge_to(&bad).is_err(), "{bad}");
        }
        assert_eq!(receive_privately_args("Ada").unwrap(), strings(&["receive-privately", "--", "ada"]));
        // A decimal comma or a stray one is refused, not read as more (SC-2, A-2).
        for bad in ["1,5", ",7", "1,,000", "1000,", "12,34", "1,0000", "0,001", "0,100", "00,001", "0_001"] {
            assert!(pay_args("ada", bad).is_err(), "{bad}");
            assert!(amount_text(bad).is_err(), "{bad}");
        }
        assert_eq!(pay_args("ada", "12,345,678").unwrap()[3], "12345678");
        assert_eq!(amount_text("1_000").unwrap(), "1000");
    }

    /// transfer-case-mangled-id-loses-name: a lower-cased ID that still decoded to 32
    /// bytes (9dk3pqd4…) and the all-zero account were sent, and the name ended held by
    /// nobody. account-prefix-double-strip: `Private/Public/<id>` went out as
    /// `Private/<id>`, and a bare ID as `Public/<id>`.
    #[test]
    fn a_hand_over_refuses_mangled_empty_doubled_and_bare_holders() {
        let held = "9Dk3PQD467hXAbsbMzrFYVPu5HFvUqKkU7VdoQD9oirA";
        assert!(transfer_args("xferalpha", &format!("Public/{held}")).is_ok());
        let lower = held.to_ascii_lowercase();
        assert!(registry::parse_account(&lower).is_ok(), "the mangled ID still decodes, so decoding is no check");
        for (bad, why) in [
            (format!("Public/{lower}"), "all one case"),
            (format!("Private/{lower}"), "all one case"),
            ("Public/11111111111111111111111111111111".to_owned(), "empty account"),
            (format!("Private/Public/{held}"), "once"),
            (format!("Public/Private/{held}"), "once"),
            (format!("Public/Public/{held}"), "once"),
            (held.to_owned(), "Public/ or Private/ before"),
        ] {
            let error = transfer_args("xferalpha", &bad).expect_err(&bad);
            assert!(error.contains(why), "{bad}: {error}");
        }
    }

    #[test]
    fn held_names_are_read_from_mine() {
        let output = "carol.lez  registering, ready in 4 min (log: /w/names-register-carol.log)\n\
                      bob.lez  NOT registered: refused; run `names register bob` to try again (log: x)\n\
                      jef.lez  held by a deposit (no expiry)\n\
                      ada.lez  lapsed until 2026-01-01 00:00\n\
                      old.lez  no longer held by this wallet\n\
                      Evil.lez  held by a deposit (no expiry)\n\
                      x;y.lez  held by a deposit (no expiry)\n\
                      jef.lez  held by a deposit (no expiry)\n\
                      no names yet; register one with `names register <name>`\n";
        let names = parse_mine(output);
        let listed: Vec<&str> = names.iter().map(|name| name["name"].as_str().unwrap()).collect();
        assert_eq!(listed, ["carol", "bob", "jef", "ada"]);
        assert_eq!(names[0]["registering"], true);
        assert_eq!(names[0]["state"], "registering, ready in 4 min");
        assert_eq!(names[1]["failed"], true);
        assert_eq!(names[2]["signer"], "cli");
        assert_eq!(names[2]["registering"], false);
        assert_eq!(names[3]["lapsed"], true);
        assert_eq!(register_args("Jef.LEZ", false).unwrap(), strings(&["register", "--", "jef"]));
        assert_eq!(register_args("jef", true).unwrap(), strings(&["register", "--public", "--", "jef"]));
        let newer = parse_mine("a.lez  held by a deposit (no expiry); held privately\nb.lez  held by a deposit (no expiry); held by a public account\n");
        assert_eq!((newer[0]["private"].clone(), newer[1]["private"].clone()), (json!(true), json!(false)));
        assert_eq!(newer[0]["state"], "held by a deposit (no expiry)");
        assert_eq!(names[2]["private"], Value::Null);
        let balance = "public accounts (seen on chain):\n  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  5\nprivate accounts (only this wallet sees them):\n  Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z  250000000  (default)\nprivate total: 250000000\n";
        assert_eq!(parse_balance(balance), json!({ "account": "yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z", "balance": "250000000" }));
        assert_eq!(parse_balance("private total: 0\n"), Value::Null);
        assert!(register_args("--help", false).is_err());
        assert!(parse_mine("no names yet; register one with `names register <name>`\n").is_empty());
    }

    /// register-as-public-silently-stays-private: the name was registered, making it public
    /// stopped, and nothing the app read said so. `cli_mine` now carries the CLI's reason.
    #[test]
    fn a_name_asked_to_be_public_that_stayed_private_says_why() {
        let output = "r4pubrace  held by a deposit (no expiry); held privately\n\
                      r4pubrace  not public yet: making it public stopped: the wallet refused this change before sending it; `names make-public r4pubrace` tries again\n\
                      other  held by a deposit (no expiry); held privately\n";
        let names = parse_mine(output);
        assert_eq!(names.len(), 2);
        assert_eq!(names[0]["private"], true);
        assert!(names[0]["not_public"].as_str().unwrap().starts_with("making it public stopped: the wallet refused"), "{}", names[0]);
        assert_eq!(names[1]["not_public"], Value::Null);
    }

    /// partial-claim-job-and-pages-say-nothing-true: what a claim left waiting is read from its
    /// log, so the waiting account's page shows it.
    #[test]
    fn what_a_claim_left_waiting_is_read_from_its_log() {
        let r2 = &format!("Private/{PUBLIC}");
        let log = format!(
            "left waiting: 3169135 to Private/9Dk3Yx4ZQnHxAZ2c4pkuDZ7cHKu8M1NC2vWqzTzS2r8q, a fee's refund: claiming it costs about 5070616\n\
             left waiting: 1000000 to {r2}: not claimed\n\
             left waiting: junk to {r2}: not claimed\n\
             left waiting: 5 to Public/{PUBLIC}: no\n"
        );
        // The fee's refund is not a payment waiting: the payer's next proof may sweep it.
        assert_eq!(parse_left(&log), vec![(r2.to_owned(), 1_000_000)]);
    }

    /// wallet-job-allowed-while-detached-registration-pending: a registration the CLI finishes
    /// in the background holds the wallet while its process runs, and only then.
    #[test]
    fn a_registration_finishing_in_the_background_holds_the_wallet_while_it_runs() {
        let dir = scratch_dir("background");
        // A script run as `names register racea --wait`: ps shows it with those words.
        let script = dir.join("names");
        std::fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        // Retried on "Text file busy": another test thread's fork may hold the just-written script.
        let mut sleeper = (0..20)
            .find_map(|_| match Command::new(&script).args(["register", "racea", "--wait"]).spawn() {
                Err(error) if error.raw_os_error() == Some(26) => {
                    std::thread::sleep(Duration::from_millis(50));
                    None
                }
                other => Some(other),
            })
            .expect("not busy for a second")
            .unwrap();
        let write = |pid: u32| {
            let saved = json!({ "pending": { "racea": { "made": 7 } }, "background": { "racea": pid, "Bad Name": pid } });
            std::fs::write(dir.join("names.json"), saved.to_string()).unwrap();
        };
        write(sleeper.id());
        std::thread::sleep(Duration::from_millis(200));
        let running = background_registrations(&dir);
        let shown = is_registering(u64::from(sleeper.id()), "racea");
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        // Some systems show `sleep` for the process whatever it was started as: then only the
        // liveness half is checked here.
        if shown {
            assert_eq!(running.len(), 1, "{running:?}");
            assert_eq!((running[0]["name"].as_str(), running[0]["kind"].as_str(), running[0]["started"].as_u64()), (Some("racea"), Some("register"), Some(7)));
            assert!(busy_with(&running[0]).contains("finishing the registration of racea"));
        }
        // Once the process is gone, the wallet is free again.
        assert!(background_registrations(&dir).is_empty());
        // Another process that got the id is not taken for it.
        write(std::process::id());
        assert!(background_registrations(&dir).is_empty());
        assert!(busy_with(&json!({ "kind": "shield", "id": "-wallet-1" })).contains("busy with \"shield\" (job -wallet-1)"));
    }

    const KEY: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
    const PUBLIC: &str = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";

    /// The default private account `names balance` printed, as the reply gives it.
    fn parse_balance(output: &str) -> Value {
        default_of(&parse_all_balances(output), "private")
    }

    /// The default public account the same way.
    fn parse_public_balance(output: &str) -> Value {
        default_of(&parse_all_balances(output), "public")
    }

    /// The 0.4 CLI's `unknown` is a balance not read (null), never a number; the October
    /// CLI's `no longer held` and the 0.4 CLI's `unknown` lines are told apart for mine.
    #[test]
    fn an_unknown_balance_and_an_unread_name_are_told_apart() {
        let rows = parse_all_balances("  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  unknown  (default)\n  Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z  unknown\n");
        assert_eq!(rows.len(), 1, "a private balance is never unknown: {rows:?}");
        assert_eq!(rows[0]["balance"], Value::Null);
        assert_eq!(unread_public(&rows), vec![format!("Public/{PUBLIC}")]);
        let warning = unread_warning(&unread_public(&rows), Some("could not reach the sequencer: it answered HTTP 503 instead of a reading.")).expect("a warning");
        assert_eq!(warning, "The sequencer didn't give the balance of Public/CCVd…pKnk (could not reach the sequencer: it answered HTTP 503 instead of a reading), so its balance shows as unknown. Try again shortly.");
        let (unknown, gone) = mine_doubts("jef  unknown: the sequencer didn't answer\nanon  no longer held by this wallet\nkept  held by a deposit (no expiry)\n");
        assert_eq!((unknown, gone), (vec!["jef".to_owned()], vec!["anon".to_owned()]));
        assert!(parse_mine("jef  unknown: the sequencer didn't answer\n").is_empty(), "an unread name is not listed as held");
        assert_eq!(listed(&["a".into(), "b".into(), "c".into(), "d".into(), "e".into()]), "a, b, c and 2 more");
    }

    #[test]
    fn the_default_public_account_is_read_from_balance() {
        let balance = "public accounts (seen on chain):\n  Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR  9\n  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  5000  (default)\nprivate accounts (only this wallet sees them):\n  Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z  250000000  (default)\nprivate total: 250000000\n";
        assert_eq!(parse_public_balance(balance), json!({ "account": PUBLIC, "balance": "5000" }));
        // The private one is unchanged by it.
        assert_eq!(parse_balance(balance), json!({ "account": "yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z", "balance": "250000000" }));
        // No default public account, or a malformed one: null.
        assert_eq!(parse_public_balance("public accounts (seen on chain):\n  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  5\n"), Value::Null);
        assert_eq!(parse_public_balance("  Public/not-an-id  5  (default)\n"), Value::Null);
        assert_eq!(parse_public_balance("  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  -5  (default)\n"), Value::Null);
        // A private line is never taken for the public one.
        assert_eq!(parse_public_balance("  Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z  1  (default)\n"), Value::Null);
    }

    /// 0.20.5: a wallet not set up by Names (`"public": null`, as a script-made wallet has)
    /// pays a ChunkTech upload from its only public account; several: a plain refusal.
    #[test]
    fn chunktech_pays_from_the_only_public_account_when_none_is_saved() {
        let dir = scratch_dir("paying-public");
        let one = setup(&dir, "echo 'Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk (key 02ab…)'; echo 'Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z'");
        std::fs::write(one.wallet.join("names.json"), r#"{"public":null,"private":null,"names":[]}"#).unwrap();
        assert!(default_public(&one).is_err());
        assert_eq!(paying_public(&one).unwrap(), "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk");
        // The saved one wins, without asking the CLI.
        std::fs::write(one.wallet.join("names.json"), r#"{"public":"7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR"}"#).unwrap();
        assert_eq!(paying_public(&one).unwrap(), "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR");
        let dir2 = scratch_dir("paying-public-two");
        let two = setup(&dir2, "echo 'Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk'; echo 'Public/7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR'");
        assert!(paying_public(&two).unwrap_err().contains("several public accounts"));
        let dir3 = scratch_dir("paying-public-none");
        let none = setup(&dir3, "echo 'Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z'");
        assert!(paying_public(&none).unwrap_err().contains("create your wallet first"));
    }

    #[test]
    fn balance_runs_the_cli_and_adds_the_public_account() {
        let dir = scratch_dir("balance");
        let setup = setup(&dir, "echo '  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  70  (default)'; echo '  Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z  250  (default)'");
        assert_eq!(
            run_balance(&setup).unwrap(),
            json!({ "account": "yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z", "balance": "250", "public": { "account": PUBLIC, "balance": "70" }, "waiting": null, "small": null,
                    "accounts": [{ "account": format!("Public/{PUBLIC}"), "kind": "public", "balance": "70", "default": true },
                                 { "account": "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z", "kind": "private", "balance": "250", "default": true }] })
        );
        // A new CLI at the same path answers within BALANCE_FRESH from the last read; afresh after.
        let none = Setup { program: fake_cli(&dir, "echo 'private total: 0'"), ..setup };
        forget_balance();
        assert_eq!(run_balance(&none).unwrap(), Value::Null);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Puts a new stand-in CLI at `dir`'s `names`, as an update would: a new file renamed over
    /// the old (a run of the old one keeps reading its own).
    fn replace_cli(dir: &Path, tail: &str) {
        let fresh = dir.join("fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        let path = fake_cli(&fresh, tail);
        std::fs::rename(path, dir.join("names")).unwrap();
    }

    /// Review (3): a balance read under way when the wallet changed (a send, a job's end:
    /// `forget_balance`) never fills the 15 s balance cache after it, so the next read is the
    /// new balance, not the one from before the change.
    #[test]
    fn review_a_balance_read_from_before_a_change_never_fills_the_cache_after_it() {
        let dir = scratch_dir("balance-gen");
        let started = dir.join("started");
        let setup = setup(&dir, &format!("touch '{}'; sleep 1; echo '  Public/{PUBLIC}  70  (default)'", started.display()));
        let reader = setup.clone();
        let before = std::thread::spawn(move || run_balance(&reader));
        let until = Instant::now() + Duration::from_secs(10);
        while !started.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        // A send changed the wallet while the read ran.
        forget_balance_of(Some(&setup.wallet));
        replace_cli(&dir, &format!("echo '  Public/{PUBLIC}  30  (default)'"));
        assert_eq!(before.join().unwrap().unwrap()["public"]["balance"], "70", "the read under way ends as it was");
        assert_eq!(run_balance(&setup).unwrap()["public"]["balance"], "30", "the next read is the new balance");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review (3): the same for a slow read still running after its call answered (`SLOW_READS`):
    /// after a change it is never adopted by the next call, which reads afresh.
    #[test]
    fn review_a_slow_wallet_read_from_before_a_change_is_never_adopted_after_it() {
        let dir = scratch_dir("balance-slow-gen");
        let setup = setup(&dir, &format!("sleep 7; echo '  Public/{PUBLIC}  70  (default)'"));
        assert_eq!(run_balance(&setup), Err(STILL_READING.to_owned()), "still reading after the call's wait");
        forget_balance_of(Some(&setup.wallet));
        replace_cli(&dir, &format!("echo '  Public/{PUBLIC}  30  (default)'"));
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(run_balance(&setup).unwrap()["public"]["balance"], "30", "a read from before the change isn't adopted");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bridge_arguments_are_checked_strictly() {
        let made = bridge_args("1000", &format!("Public/{PUBLIC}"), &KEY.to_uppercase(), "", false).unwrap();
        assert_eq!(
            made,
            strings(&["bridge", &format!("--to=Public/{PUBLIC}"), &format!("--from-key={KEY}"), "--node=http://127.0.0.1:8080", "--", "1000"])
        );
        // Only a send carries --yes.
        assert!(!made.iter().any(|arg| arg == "--yes"));
        let sent = bridge_args(" 5 ", PUBLIC, KEY, "http://localhost:18080/", true).unwrap();
        assert_eq!(
            sent,
            strings(&["bridge", &format!("--to=Public/{PUBLIC}"), &format!("--from-key={KEY}"), "--node=http://localhost:18080", "--yes", "--", "5"])
        );
        // Grouped like every other amount (cli-bridge-refuses-grouped-amount): 1,000 is 1000, 1,5 is refused.
        assert_eq!(bridge_args("1,000", PUBLIC, KEY, "", false).unwrap().last().map(String::as_str), Some("1000"));
        for amount in ["", "0", "000", "-5", "1e9", "1,5", "1.5", "5 5", "--yes", &"9".repeat(40)] {
            assert!(bridge_args(amount, PUBLIC, KEY, "", false).is_err(), "{amount:?}");
        }
        for key in ["", &KEY[1..], &format!("{KEY}0"), &KEY.replace('a', "g"), &format!("{} ", &KEY[..63]), "--yes", &format!("../{}", &KEY[3..])] {
            assert!(bridge_args("5", PUBLIC, key, "", false).is_err(), "{key:?}");
        }
        for to in ["", "jef", "Public/x", "--yes", "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk; id"] {
            assert!(bridge_args("5", to, KEY, "", false).is_err(), "{to:?}");
        }
        for node in [
            "http://127.0.0.1",
            "http://127.0.0.1:",
            "http://127.0.0.1:8080/x",
            "http://127.0.0.1:8080//",
            "http://127.0.0.1:8080@evil.com",
            "http://127.0.0.1:8080?x=1",
            "http://127.0.0.1:8080#x",
            "http://127.0.0.1.evil.com:80",
            "http://evil.com:8080",
            "http://user@127.0.0.1:8080",
            "http://[::1]:8080",
            "http://0.0.0.0:8080",
            "file://127.0.0.1:8080",
            "ftp://localhost:21",
            "127.0.0.1:8080",
            "http://localhost:0",
            "http://localhost:65536",
            "http://localhost:99999",
            "http://localhost:+80",
            "http://LOCALHOST:8080",
            "http://localhost:8080\n--yes",
        ] {
            assert!(bridge_node(node).is_err(), "{node:?}");
        }
        assert_eq!(bridge_node(" https://127.0.0.1:443 ").unwrap(), "https://127.0.0.1:443");
        assert_eq!(bridge_node("http://localhost:65535").unwrap(), "http://localhost:65535");
    }

    #[test]
    fn bridge_output_is_read_into_plain_parts() {
        let plan = format!(
            "deposit 1200 from 3 note(s) of {KEY}\n  into LEZ channel {}, credited to Public/{PUBLIC}\n  through http://127.0.0.1:8080, fee at most 100000\nnothing sent; run again with --yes to deposit (it cannot be undone)\n",
            "ab".repeat(32)
        );
        let read = parse_bridge(&plan, false);
        assert_eq!(read["sent"], false);
        assert_eq!((read["total"].clone(), read["notes"].clone(), read["fee"].clone()), (json!("1200"), json!("3"), json!("100000")));
        assert_eq!(read["to"], PUBLIC);
        assert_eq!(read["channel"], "ab".repeat(32));
        assert_eq!(read["hash"], Value::Null);
        assert_eq!(read["lines"].as_array().unwrap().len(), 4);
        let note_a = "11".repeat(32);
        let note_b = "22".repeat(32);
        let sent = parse_bridge(&format!("{plan}submitted deposit 9F3A00\n  notes {note_a},{note_b}\n  metadata 0100aa\nLEZ credits Public/{PUBLIC} once ...\n"), true);
        assert_eq!(sent["hash"], "9f3a00");
        assert_eq!(sent["note_ids"], json!([note_a, note_b]));
        assert_eq!(sent["metadata"], "0100aa");
        assert_eq!(parse_bridge("submitted deposit 0xAB12\n", true)["hash"], "ab12");
        // A reply that is not a hash is not shown as one.
        assert_eq!(parse_bridge("submitted deposit {\"error\":1}\n", true)["hash"], Value::Null);
    }

    #[test]
    fn bridge_failures_are_said_plainly() {
        let node = "http://127.0.0.1:8080";
        assert!(bridge_problem("Error: cannot reach your Logos Blockchain node at http://127.0.0.1:8080\n\nCaused by:\n    Connection refused (os error 61)\n", node).contains("isn't answering"));
        // As the real CLI writes them, against a node that is up.
        let status = |code: &str| bridge_problem(&format!("Error: cannot reach your Logos Blockchain node at {node}\n\nCaused by:\n    http status: {code}\n"), node);
        assert!(status("404").contains("doesn't have that key"));
        assert!(status("400").contains("isn't a valid key"));
        assert!(status("500").contains("HTTP 500"));
        let short = format!("Error: 30 note(s) of {KEY} hold 900, less than 5000; one deposit spends at most 30 notes, so bridge in smaller steps\n");
        assert!(bridge_problem(&short, node).contains("smaller steps"));
        let poor = format!("Error: 2 note(s) of {KEY} hold 900, less than 5000; one deposit spends at most 30 notes, so bridge in smaller steps\n");
        assert_eq!(bridge_problem(&poor, node), "That key holds only 900. Bridge 900 or less.");
        assert!(bridge_problem(&format!("Error: the node lists no notes for {KEY}\n"), node).contains("nothing under that key"));
        assert!(bridge_problem("Error: cannot reach the sequencer at https://testnet.lez.logos.co\n", node).contains("LEZ isn't answering"));
        assert_eq!(bridge_problem("Error: the node refused the deposit (HTTP 400): bad fee\n", node), "Your node refused the deposit: (HTTP 400): bad fee");
        assert_eq!(bridge_problem("Error: something new\n\nCaused by:\n    deep\n", node), "the names CLI failed: something new");
        // The CLI's refusals from the deposit's metadata are said as it said them.
        assert_eq!(bridge_problem(&format!("Error: {}\n", crate::deposit::UNKNOWN_LEZ), node), crate::deposit::UNKNOWN_LEZ);
        let needs = crate::deposit::Refusal::NeedsKey { account: [5; 32] }.words(&registry::account_text);
        assert_eq!(bridge_problem(&format!("Error: {needs}\n"), node), needs);
        // A CLI without the command (the October testnet build has no `module`) says it's older.
        let clap = "error: unrecognized subcommand 'module'\n\nUsage: names [OPTIONS] <COMMAND>\n\nFor more information, try '--help'.\n";
        assert_eq!(failure(clap, ""), OLDER_CLI);
        // That CLI's `names balance`, as it prints it, read as every account.
        let balance = "Latest block is 77650\npublic accounts (seen on chain):\n  Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk  38858810170  (default)\n  Public/FaPur3x8Y4YQ2t5x9KhV3F4cTn8u2Ym1Wq6Lr7Zs9Pd  44317823\nprivate accounts (only this wallet sees them):\n  Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z  40599000  (default)\n  Private/Z1NuMj9vQ3wK8mR5tY2pL6hX4cB7nF1dS3gA9eJ2uV5  777\nprivate total: 40600777\n";
        assert_eq!(parse_npk("Balance 1000, nonce 2\nnpk 11CFF86C4bbd8f5d1e0e2b7c3a9f6d4e2c1b0a99887766554433221100ffeedd\nvpk d1c1\n").as_deref(),
                   Some("11cff86c4bbd8f5d1e0e2b7c3a9f6d4e2c1b0a99887766554433221100ffeedd"));
        assert_eq!(parse_npk("Balance 1000\n"), None);
        let listed = "/ Private/52QsitjhXQF2KpNBTBqxLSz9XR6ofZVAsdwprxx9HHNR\n/0 Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z\n/2 Private/not-an-id\n";
        assert_eq!(listed_private(listed), vec!["Private/52QsitjhXQF2KpNBTBqxLSz9XR6ofZVAsdwprxx9HHNR", "Private/yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z"]);
        let rows = parse_all_balances(balance);
        assert_eq!(rows.len(), 4, "{rows:?}");
        assert_eq!(rows[0]["account"], "Public/CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk");
        assert_eq!((rows[0]["default"].as_bool(), rows[1]["default"].as_bool()), (Some(true), Some(false)));
        assert_eq!((rows[2]["kind"].as_str(), rows[2]["balance"].as_str(), rows[3]["balance"].as_str()), (Some("private"), Some("40599000"), Some("777")));
        assert_eq!(failure("Error: no such name\n", ""), "the names CLI failed: Error: no such name");
    }

    #[test]
    fn bridge_runs_the_cli_to_the_default_public_account() {
        let dir = scratch_dir("bridge");
        let plan = format!("echo 'deposit 1200 from 3 note(s) of {KEY}'; echo '  into LEZ channel abc, credited to Public/{PUBLIC}'; echo '  through http://127.0.0.1:8080, fee at most 100000'");
        let setup = setup(&dir, &plan);
        // No public account saved yet: refused before the CLI runs.
        assert!(run_bridge(&setup, "1000", KEY, "", false).unwrap_err().contains("create your wallet"));
        std::fs::write(setup.wallet.join("names.json"), format!("{{\"public\":\"{PUBLIC}\",\"private\":null}}")).unwrap();
        let read = run_bridge(&setup, "1000", KEY, "", false).unwrap();
        let lines: Vec<&str> = read["lines"].as_array().unwrap().iter().map(|line| line.as_str().unwrap()).collect();
        let at = lines.iter().position(|line| *line == "[bridge]").expect("the bridge command");
        assert_eq!(
            &lines[at..at + 6],
            [
                "[bridge]",
                &format!("[--to=Public/{PUBLIC}]") as &str,
                &format!("[--from-key={KEY}]"),
                "[--node=http://127.0.0.1:8080]",
                "[--]",
                "[1000]",
            ]
        );
        assert!(!lines.contains(&"[--yes]"));
        // Another public account picked as the destination; never a private one.
        let other = "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";
        let picked = run_bridge_to(&setup, "1000", KEY, &format!("Public/{other}"), "", false).unwrap();
        assert!(picked["lines"].as_array().unwrap().contains(&json!(format!("[--to=Public/{other}]"))), "{picked}");
        assert!(run_bridge_to(&setup, "1000", KEY, &format!("Private/{other}"), "", false).unwrap_err().contains("public LEZ account"));
        assert_eq!(read["total"], "1200");
        assert_eq!(read["sent"], false);
        // The stand-in CLI is the only one ever given --yes in a test.
        let sent = Setup { program: fake_cli(&dir, "echo 'submitted deposit 00ff'"), ..setup.clone() };
        let done = run_bridge(&sent, "1000", KEY, "http://localhost:9000", true).unwrap();
        assert!(done["lines"].as_array().unwrap().contains(&json!("[--yes]")));
        assert!(done["lines"].as_array().unwrap().contains(&json!("[--node=http://localhost:9000]")));
        assert_eq!(done["hash"], "00ff");
        let down = Setup {
            program: fake_cli(&dir, "echo 'Error: cannot reach your Logos Blockchain node at http://127.0.0.1:8080' >&2; echo '' >&2; echo 'Caused by:' >&2; echo '    refused' >&2; exit 1"),
            ..setup.clone()
        };
        assert!(run_bridge(&down, "1000", KEY, "", false).unwrap_err().contains("isn't answering"));
        // Bad input never reaches the CLI.
        let never = Setup { program: dir.join("not-run"), ..setup };
        assert!(run_bridge(&never, "1000", KEY, "http://evil.com:80", false).unwrap_err().contains("this computer"));
        assert!(run_bridge(&never, "0", KEY, "", false).is_err());
        assert!(run_bridge(&never, "5", "zz", "", false).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mine_runs_the_cli_and_an_empty_wallet_dir_holds_nothing() {
        let dir = scratch_dir("mine");
        let setup = setup(&dir, "echo 'jef.lez  held by a deposit (no expiry)'; echo 'x.lez  no longer held by this wallet'");
        let names = run_mine(&setup).unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0]["name"], "jef");
        let failing = Setup { program: fake_cli(&dir, "echo 'Error: the sequencer is down' >&2; exit 1"), ..setup };
        assert!(run_mine(&failing).unwrap_err().contains("the sequencer is down"));
        // No wallet in the directory: the CLI is not run, so none is made.
        let empty = Setup { wallet: dir.join("empty"), program: dir.join("not-run"), ..failing };
        assert_eq!(run_mine(&empty).unwrap(), Vec::<Value>::new());
        assert!(empty.wallet_ready().unwrap_err().contains("create your wallet"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_job_runs_in_the_background_and_reports_how_it_ended() {
        let dir = scratch_dir("jobs");
        let jobs = Jobs { dir: dir.join("jobs") };
        let hostile = "a \"b\" 'c'\n$(touch /tmp/pwned) ;|&";

        let ok = setup(&dir, "exit 0");
        let id = jobs.prepare("jef").unwrap();
        let started = jobs.start(&ok, &id, "jef", "set_text", set_text_args("jef", "chat", hostile).unwrap(), None).unwrap();
        assert_eq!(started["state"], "running");
        let done = finished(&jobs, &id);
        assert_eq!(done["state"], "done");
        assert_eq!(done["exit"], 0);
        let tail = done["log_tail"].as_str().unwrap();
        assert!(tail.contains(&format!("[{hostile}]")), "{tail}");
        assert!(tail.contains("[--]\n[jef]\n[chat]\n"), "{tail}");
        assert!(tail.contains(&format!("wallet={}", ok.wallet.display())), "{tail}");
        assert!(done.get("pid").is_none());

        let refusing = Setup { program: fake_cli(&dir, "echo 'Error: this wallet does not hold jef.lez' >&2; exit 1"), ..ok };
        let id = jobs.prepare("jef").unwrap();
        jobs.start(&refusing, &id, "jef", "set_text", set_text_args("jef", "chat", "x").unwrap(), None).unwrap();
        let failed = finished(&jobs, &id);
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["exit"], 1);
        assert_eq!(last_line(failed["log_tail"].as_str().unwrap()), "Error: this wallet does not hold jef.lez");

        assert!(jobs.state("../etc/passwd").is_err());
        assert!(jobs.state("nope-1").unwrap_err().contains("no job"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_job_runs_per_name_and_its_files_are_cleaned_up() {
        let dir = scratch_dir("one");
        let jobs = Jobs { dir: dir.join("jobs") };
        let slow = setup(&dir, "sleep 1");
        let id = jobs.prepare("jef").unwrap();
        let body = jobs.scratch(&id, "page");
        std::fs::write(&body, "<p>hi</p>").unwrap();
        let args = set_page_args("jef", "text/html", Some(&body)).unwrap();
        jobs.start(&slow, &id, "jef", "set_page", args, Some(body.clone())).unwrap();
        assert_eq!(jobs.running_for("jef").as_deref(), Some(id.as_str()));
        assert!(jobs.prepare("jef").unwrap_err().contains("still being saved"));
        // Another name waits too: both would save the one wallet (A-1).
        assert!(jobs.prepare("ada").unwrap_err().contains("your wallet is busy"));
        assert!(jobs.prepare(WALLET_JOB).unwrap_err().contains("your wallet is busy"));
        // Installing the CLI doesn't touch the wallet.
        assert!(jobs.prepare(INSTALL_JOB).is_ok());
        assert_eq!(finished(&jobs, &id)["state"], "done");
        assert!(!body.exists());
        assert!(jobs.prepare("jef").is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// module-reload-mid-send-marks-landed-send-failed: a send whose module reloaded
    /// while it ran was recorded failed for good, though its log said "Transaction is
    /// included in block 14" and the 100 arrived. Now unknown, or done from its log.
    #[test]
    fn a_job_nothing_waits_on_is_settled_from_its_log_once_its_process_is_gone() {
        let dir = scratch_dir("orphan");
        let jobs = Jobs { dir: dir.clone() };
        // As left by a module that stopped mid-job: running, with a dead pid.
        jobs.write("jef-5", &json!({ "id": "jef-5", "name": "jef", "state": "running", "pid": 999_999_999_u64, "started": 1 }));
        std::fs::write(jobs.path("jef-5", "log"), "proving...\n").unwrap();
        let state = jobs.state("jef-5").unwrap();
        assert_eq!(state["state"], "unknown");
        assert!(last_line(state["log_tail"].as_str().unwrap()).contains("restarted"));
        assert!(jobs.running_for("jef").is_none());
        jobs.write("-wallet-6", &json!({ "id": "-wallet-6", "name": "-wallet", "state": "running", "pid": 999_999_999_u64, "started": 1 }));
        std::fs::write(jobs.path("-wallet-6", "log"), "Transaction is included in block 14\nTransaction data is Public(...)\n").unwrap();
        assert_eq!(jobs.state("-wallet-6").unwrap()["state"], "done");
        for log in ["submitted ab12\napplied in block 9\nfee paid: 4088\n", "ready: Private/x holds 5\n"] {
            assert_eq!(ended_unwatched(log).0, "done", "{log}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_cli_is_reported_and_leaves_nothing_behind() {
        let dir = scratch_dir("missing");
        let jobs = Jobs { dir: dir.join("jobs") };
        let missing = Setup { program: dir.join("no-such-names"), ..setup(&dir, "exit 0") };
        let id = jobs.prepare("jef").unwrap();
        let body = jobs.scratch(&id, "page");
        std::fs::write(&body, "x").unwrap();
        let error = jobs.start(&missing, &id, "jef", "set_page", vec!["clear-page".into()], Some(body.clone())).unwrap_err();
        assert!(error.contains("could not run the names CLI"));
        assert!(!body.exists());
        assert!(!jobs.path(&id, "log").exists(), "no orphan log (nul-in-post-text-raw-error)");
        assert!(jobs.running_for("jef").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// cli-balance-null-without-default-private: with names.json's private set to null,
    /// cli_balance answered value null, though `names balance` listed a public account,
    /// three private ones and credits waiting.
    #[test]
    fn the_balance_is_told_without_a_default_private_account() {
        let output = "public accounts (seen on chain):\n  Public/HE1J2z3HkZdk2KX4yGrrGM1cSbbfSdBmoLspqtTv8KUK  66977128\nprivate accounts (only this wallet sees them):\n  Private/E3j7HPx3ZhoqRnB9BtMsGjWixbms3n9kamGKXKkjiuy5  31760249\nprivate total: 59806708\nalso waiting, worth less than claiming costs (about 5070616): 3 credit(s), 11457780 in all\n";
        let reply = balance_reply(output);
        assert_eq!((reply["account"].clone(), reply["balance"].clone(), reply["public"].clone(), reply["waiting"].clone()), (Value::Null, Value::Null, Value::Null, Value::Null), "{reply}");
        assert_eq!(reply["small"], json!({ "count": "3", "total": "11457780", "claim": "5070616" }));
        let listed: Vec<(&str, &str)> = reply["accounts"].as_array().unwrap().iter().map(|a| (a["account"].as_str().unwrap(), a["balance"].as_str().unwrap())).collect();
        assert_eq!(listed, [("Public/HE1J2z3HkZdk2KX4yGrrGM1cSbbfSdBmoLspqtTv8KUK", "66977128"), ("Private/E3j7HPx3ZhoqRnB9BtMsGjWixbms3n9kamGKXKkjiuy5", "31760249")]);
        let with = balance_reply(&output.replace("31760249", "31760249  (default)").replace("66977128", "66977128  (default)"));
        assert_eq!((with["account"].as_str(), with["balance"].as_str(), with["public"]["balance"].as_str()), (Some("E3j7HPx3ZhoqRnB9BtMsGjWixbms3n9kamGKXKkjiuy5"), Some("31760249"), Some("66977128")), "{with}");
    }

    // ── Getting started without a terminal ──────────────────────────────

    const PHRASE: &str = "abandon ability able about above absent absorb abstract absurd abuse access accident";
    const PRIVATE: &str = "yGrPEbP3Go89i1Cy5EDMqtXxUFjKbe6FuA5VNiRfe4Z";

    fn setup_output(phrase: bool) -> String {
        let made = if phrase {
            format!("Created a new wallet. Write down its recovery phrase and keep it safe;\nit is the only way to get the wallet back:\n\n  {PHRASE}\n\n")
        } else {
            String::new()
        };
        format!("{made}public account   Public/{PUBLIC}\nprivate account  Private/{PRIVATE}\nready: `names register <name>` holds a name privately\n")
    }

    #[test]
    fn setup_output_is_read_into_accounts_and_the_phrase() {
        assert_eq!(parse_setup(&setup_output(true)), json!({ "public": PUBLIC, "private": PRIVATE, "phrase": PHRASE }));
        // An existing wallet prints no phrase.
        assert_eq!(parse_setup(&setup_output(false)), json!({ "public": PUBLIC, "private": PRIVATE, "phrase": null }));
        // Anything that isn't 12 to 24 words of a-z is not taken for one.
        for odd in ["Error: boom", "abandon ability", "abandon Ability able about above absent absorb abstract absurd abuse access accident", "a1 b c d e f g h i j k l"] {
            let text = format!("it is the only way to get the wallet back:\n\n  {odd}\npublic account   Public/{PUBLIC}\n");
            assert_eq!(parse_setup(&text)["phrase"], Value::Null, "{odd}");
        }
        // Malformed accounts are null.
        assert_eq!(parse_setup("public account   Public/nope\nprivate account  Public/x\n"), json!({ "public": null, "private": null, "phrase": null }));
    }

    #[test]
    fn setup_arguments_never_shield_unless_asked() {
        assert_eq!(setup_args("0").unwrap(), strings(&["setup", "--shield=0"]));
        assert_eq!(setup_args("").unwrap(), strings(&["setup", "--shield=50000000"]));
        assert_eq!(setup_args(" 7,000,000 ").unwrap(), strings(&["setup", "--shield=7000000"]));
        // cli-wording-leftovers: `00` is 0, as `0` is.
        assert_eq!(setup_args("00").unwrap(), strings(&["setup", "--shield=0"]));
        for bad in ["-1", "1.5", "5 5", "--yes", "1e6", "0,5"] {
            assert!(setup_args(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn creating_the_wallet_runs_setup_moving_nothing() {
        let dir = scratch_dir("create");
        let mut setup = setup(&dir, &format!("printf '%s' '{}'", setup_output(true).replace('\'', "'\\''")));
        // No wallet yet: the CLI makes it, so it's not required first.
        std::fs::remove_file(setup.wallet.join(STORAGE_FILE)).unwrap();
        let made = run_create_wallet(&setup).unwrap();
        assert_eq!((made["public"].clone(), made["private"].clone(), made["phrase"].clone()), (json!(PUBLIC), json!(PRIVATE), json!(PHRASE)));
        // The phrase is written nowhere: no job, no log.
        assert!(std::fs::read_dir(&dir).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().ends_with(".log")));
        // The arguments were exactly setup --shield=0.
        setup.program = fake_cli(&dir, "exit 0");
        let echo = run_capture(&setup, setup_args("0").unwrap(), SETUP_PATIENCE).unwrap().1;
        assert!(echo.contains("[setup]\n[--shield=0]\n"), "{echo}");
        // A failure after the wallet was made still hands over the phrase.
        setup.program = fake_cli(&dir, &format!("printf '%s' '{}'; echo 'Error: the sequencer is down' >&2; exit 1", setup_output(true).replace('\'', "'\\''")));
        let late = run_create_wallet(&setup).unwrap();
        assert_eq!(late["phrase"], PHRASE);
        assert!(late["problem"].as_str().unwrap().contains("the sequencer is down"));
        // A failure before: the reason comes from stderr only, never stdout.
        setup.program = fake_cli(&dir, &format!("echo '  {PHRASE}'; echo 'Error: no space' >&2; exit 1"));
        let refused = run_create_wallet(&setup).unwrap_err();
        assert!(refused.contains("no space") && !refused.contains("abandon"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// transfer-failure-text-is-last-cause-line: a transfer with the sequencer down told
    /// "It didn't go through: 2: Connection refused (os error 61)."
    #[test]
    fn a_failed_job_says_its_error_not_its_last_cause() {
        let down = "Error: failed to read the account from the sequencer\n\nCaused by:\n    0: client error (Connect)\n    1: tcp connect error\n    2: Connection refused (os error 61)\n";
        assert_eq!(job_problem("transfer", down), "Giving the name away didn't go through: couldn't reach the sequencer. Check that it is running and reachable, then try again");
        let refused = "Synced to block 9\nError: Public/CCVd holds 0 Demo, less than 5\n\nCaused by:\n    0: the token program said no\n";
        assert_eq!(job_problem("token_send", refused), "The token transfer didn't go through: Public/CCVd holds 0 Demo, less than 5");
        assert_eq!(job_problem("pay_account", "Error: Failed to get data from sequencer\n"), "The payment didn't go through: Failed to get data from sequencer");
        // A "connection refused" retried before the run went on is not the failure.
        assert_eq!(failure_cause("retrying: Connection refused\nError: the name is taken\n"), "the name is taken");
        assert_eq!(failure_cause("killed by signal 9\n"), "killed by signal 9");
        assert_eq!(
            failure_cause("  attempt 3 failed: x\nError: manifest\n\nCaused by:\n    0: ab12 was not in a block after 120 s\n    1: deeper\n"),
            "manifest: ab12 was not in a block after 120 s"
        );
        assert_eq!(failure_cause(""), "it stopped without saying why");
        assert_eq!(job_problem("something_new", "Error: boom\n"), "It didn't go through: boom");
    }

    /// What the CLI printed (its stderr, its log's `Error:` line) carries the sequencer's and the
    /// chain's own words: cleaned before it is shown, after it is classified.
    #[test]
    fn the_cli_s_error_text_is_cleaned_before_it_is_shown() {
        assert_eq!(failure_cause("Error: sent to\u{202E}evil\u{200B} name\n"), "sent to evil name");
        assert_eq!(job_problem("pay", "Error: refused: \u{2066}x\u{2069}\n"), "The payment didn't go through: refused: x");
        assert_eq!(failure("progress\nError: bad\u{202E}thing\u{7}\n", ""), "the names CLI failed: Error: bad thing");
        assert_eq!(failure("", "\u{202E}only stdout"), "the names CLI failed: only stdout");
        assert_eq!(bridge_problem("Error: bad\u{202E}x\n", "http://node"), "the names CLI failed: bad x");
        assert_eq!(failure("Error: <font color='green'>done</font> & paid\n", ""), "the names CLI failed: Error: font color='green'done/font paid");
        assert_eq!(failure_cause("Error: <img src=x>refused\n"), "img src=xrefused");
        assert_eq!(bridge_problem("Error: the node refused the deposit: no\u{2066}pe\n", "http://node"), "Your node refused the deposit: no pe");
        assert!(failure(&"y".repeat(3000), "").chars().count() < 400, "cut");
        // Classified before cleaning: an older CLI still reads as one.
        assert_eq!(failure("error: unrecognized subcommand 'x'\n\nFor more information, try '--help'.", ""), OLDER_CLI);
    }

    /// The faucet's refusal (its JSON `error`) is its own text: cleaned before it is shown.
    #[test]
    fn the_faucet_s_refusal_is_cleaned_before_it_is_shown() {
        let body = "{\"error\":\"funded\\u202e today\\n\\u200bagain\"}";
        let reply = format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let refusal = crate::registry::stub_http(reply.leak(), 1);
        assert_eq!(request_faucet(&refusal, "acct"), Err("funded today again".to_owned()));
    }

    #[test]
    fn a_move_to_private_says_whether_anything_moved() {
        let poor = "public account   Public/x\nPublic/x holds 1200; send it at least 5000000 testnet tokens from your LEZ wallet (or with `names bridge`), then run `names setup` again.\n";
        let read = shield_outcome(poor, true);
        assert_eq!(read["moved"], false);
        assert_eq!(read["problem"], "Your public account holds 1,200, and moving to private needs at least 5,000,000. Get more tokens, then try again.");
        // cli-wording-leftovers: the CLI now groups the figures and fails a shield it couldn't make.
        let grouped = "public account   Public/x\nError: Public/x holds 1,200; send it at least 5,000,000 testnet tokens from your LEZ wallet (or with `names bridge`), then run `names setup` again. Nothing was moved.\n";
        assert_eq!(shield_outcome(grouped, false), read);
        let moved = shield_outcome("moving 5000000 to the private account; generating the proof (a few minutes)\nready: ...\n", true);
        assert_eq!(moved, json!({ "moved": true, "problem": null }));
        let scrolled = "Stored persistent accounts at /w/storage.json\n".repeat(40) + "Synced to block 36710\nready: `names register <name>` holds a name privately\n";
        assert_eq!(shield_outcome(&scrolled, true)["moved"], true);
        let failed = shield_outcome("moving 5000000 to the private account\nError: the transfer was not included in a block\n", false);
        assert_eq!(failed["moved"], false);
        assert!(failed["problem"].as_str().unwrap().contains("not included"));
        assert_eq!(group("1234567"), "1,234,567");
        assert_eq!(group("100"), "100");
    }

    #[test]
    fn a_payment_goes_to_a_name_or_a_public_account_strictly() {
        assert_eq!(pay_to("Jef").unwrap(), PayTo::Name("jef".into()));
        assert_eq!(pay_to(&format!(" Public/{PUBLIC} ")).unwrap(), PayTo::Account(PUBLIC.into()));
        let init_key = "0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2";
        let init_id = "Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA";
        assert_eq!(
            pay_to(init_key).unwrap(),
            PayTo::InitialKey { account: init_id.into(), key: init_key.into() }
        );
        assert_eq!(token_to(init_key).unwrap(), format!("Public/{init_id}"));
        assert!(pay_to(PUBLIC).unwrap_err().contains("Public/"));
        assert!(pay_to(&format!("Private/{PRIVATE}")).unwrap_err().contains("pay its name"));
        for bad in ["Public/", "Public/nope", &format!("Public/{PUBLIC}x"), &format!("public/{PUBLIC}"), &format!("Public/{PUBLIC}/x"), &format!("Public/ {PUBLIC}"), "Public/--yes", "", "a b", &format!("01{}", "07".repeat(32))] {
            assert!(pay_to(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn paying_an_account_runs_the_wallets_transfer() {
        let dir = scratch_dir("payacct");
        let setup = setup(&dir, "exit 0");
        let to = format!("Public/{}", "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR");
        // No accounts saved yet.
        assert!(pay_account_args(&setup, &to, "5", false, true).unwrap_err().contains("create your wallet"));
        std::fs::write(setup.wallet.join("names.json"), format!("{{\"public\":\"{PUBLIC}\",\"private\":\"{PRIVATE}\"}}")).unwrap();
        assert_eq!(
            pay_account_args(&setup, &to, "1,000", false, true).unwrap(),
            strings(&["wallet", "auth-transfer", "send", &format!("--from=Public/{PUBLIC}"), &format!("--to={to}"), "--amount=1000"])
        );
        // Bare initial key always pays with --to-initial-key alone (whether seen is false or true).
        let init_key = "0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2";
        for seen in [false, true] {
            assert_eq!(
                pay_account_args(&setup, init_key, "1,000", false, seen).unwrap(),
                strings(&["wallet", "auth-transfer", "send", &format!("--from=Public/{PUBLIC}"), &format!("--to-initial-key={init_key}"), "--amount=1000"])
            );
        }
        assert_eq!(pay_account_args(&setup, &to, "5", true, true).unwrap()[3], format!("--from=Private/{PRIVATE}"));
        assert!(pay_account_args(&setup, &format!("Public/{PUBLIC}"), "5", false, true).unwrap_err().contains("your own"));
        assert!(pay_account_args(&setup, "jef", "5", false, true).is_err());
        for amount in ["0", "", "-5", "1.5", "--yes", "5 5"] {
            assert!(pay_account_args(&setup, &to, amount, false, true).is_err(), "{amount:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_built_in_installer_is_the_published_one() {
        let published = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../gateway/public/install.sh");
        // Only in the repository; a build from basecamp-module alone can't see it.
        if let Ok(text) = std::fs::read_to_string(&published) {
            assert_eq!(text, INSTALLER, "copy gateway/public/install.sh to basecamp-module/rust-lib/install.sh");
        }
        // It checks signatures against its own key, and honours the folders it's given.
        assert!(INSTALLER.contains("ssh-keygen -Y verify") && INSTALLER.contains("allowed_signers"));
        assert!(INSTALLER.contains("NAMES_INSTALL_DIR") && INSTALLER.contains("NAMES_MAN_DIR"));
        // It edits a shell startup file only when its folder isn't on PATH,
        // which install_process makes sure it is.
        assert!(INSTALLER.contains("case \":$PATH:\" in\n  *\":$DIR:\"*) ;;"));
    }

    #[test]
    fn the_installer_runs_with_only_the_folders_it_needs() {
        let dir = scratch_dir("install");
        let (bin, man) = (dir.join("data/bin"), dir.join("data/man"));
        let jobs = Jobs { dir: dir.join("jobs") };
        let script = "#!/bin/sh\nenv > \"$NAMES_INSTALL_DIR/../env\"\necho \"args=$#\"\nprintf '#!/bin/sh\\necho \"names 1.2.3\"\\n' > \"$NAMES_INSTALL_DIR/names\"\nchmod 755 \"$NAMES_INSTALL_DIR/names\"\n";
        let started = jobs.start_install(script, &bin, &man).unwrap();
        assert_eq!((started["name"].clone(), started["kind"].clone()), (json!(INSTALL_JOB), json!("install")));
        let id = started["id"].as_str().unwrap().to_owned();
        let ended = finished(&jobs, &id);
        assert_eq!(ended["state"], "done", "{ended}");
        assert!(ended["log_tail"].as_str().unwrap().contains("args=0"));
        let env = std::fs::read_to_string(dir.join("data/env")).unwrap();
        let path_line = env.lines().find(|line| line.starts_with("PATH=")).unwrap();
        assert!(path_line.starts_with(&format!("PATH={}:", bin.display())), "{path_line}");
        assert!(env.contains(&format!("NAMES_INSTALL_DIR={}", bin.display())) && env.contains(&format!("NAMES_MAN_DIR={}", man.display())));
        for var in ["NAMES_DOWNLOAD_BASE", "NAMES_SKIP_PROVER", "LEE_WALLET_HOME_DIR", "SHELL"] {
            assert!(!env.lines().any(|line| line.starts_with(&format!("{var}="))), "{var} leaked in");
        }
        // The script file is gone once it has run.
        assert!(!jobs.scratch(&id, "sh").exists());
        assert_eq!(version(&bin.join("names")).unwrap(), "names 1.2.3");
        assert!(!has_prover(&bin.join("names")) || std::env::var_os("RISC0_SERVER_PATH").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_that_isnt_the_names_cli_has_no_version() {
        let dir = scratch_dir("version");
        assert!(version(&dir.join("missing")).is_err());
        let other = fake_cli(&dir, "exit 0");
        assert!(version(&other).is_err());
        let broken = fake_cli(&dir, "echo 'dyld: Library not loaded' >&2; exit 134");
        assert!(version(&broken).unwrap_err().contains("Library not loaded"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn install_failures_are_said_plainly() {
        let says = |log: &str, want: &str| assert!(install_problem(log).contains(want), "{log:?} -> {}", install_problem(log));
        says("names: no build for Linux aarch64 yet (macOS on Apple silicon and Linux x86_64 only).", "doesn't run on this computer");
        says("Downloading names for macos-arm64...\nnames: bad signature on names-macos-arm64; not installing.", "signature check");
        says("names: no signature published for names-macos-arm64; not installing.", "signature check");
        says("names: checksum mismatch (expected a, got b); not installing.", "damaged");
        says("Downloading names for macos-arm64...\ncurl: (6) Could not resolve host: github.com", "internet");
        says("curl: (7) Failed to connect to github.com port 443 after 3 ms: Couldn't connect to server", "internet");
        says("curl: (22) The requested URL returned error: 404", "isn't available");
        says("Installed /x/names, but it needs the PC/SC library (libpcsclite.so.1) to start.", "PC/SC");
        says("Installed /x/names, but it does not start: Killed: 9", "Killed: 9");
        says("something new", "something new");
        assert!(install_warning("Could not install r0vm; lookups and public changes still work").is_some());
        assert!(install_warning("Installed /x/r0vm").is_none());
    }

    /// Runs the real, built-in installer the way `cli_install` does, into
    /// `$LOGOS_NAMES_REAL_INSTALL_DIR` (it downloads the signed release, about
    /// 80 MB): `cargo test real_install -- --ignored`.
    #[test]
    #[ignore = "downloads the release"]
    fn real_install() {
        let root = PathBuf::from(std::env::var_os("LOGOS_NAMES_REAL_INSTALL_DIR").expect("LOGOS_NAMES_REAL_INSTALL_DIR"));
        let (bin, man) = (root.join("bin"), root.join("man"));
        let jobs = Jobs { dir: root.join("jobs") };
        let id = jobs.start_install(INSTALLER, &bin, &man).unwrap()["id"].as_str().unwrap().to_owned();
        let started = Instant::now();
        let ended = loop {
            let state = jobs.state(&id).unwrap();
            if state["state"] != "running" {
                break state;
            }
            assert!(started.elapsed() < Duration::from_secs(900), "too slow");
            std::thread::sleep(Duration::from_secs(1));
        };
        println!("{}", ended["log_tail"].as_str().unwrap());
        assert_eq!(ended["state"], "done", "{ended}");
        println!("{}", version(&bin.join("names")).unwrap());
        assert!(has_prover(&bin.join("names")));
    }

    /// Makes a throwaway wallet with the real CLI the way `cli_create_wallet`
    /// does (`names setup --shield=0`: no transaction, nothing proven), in
    /// `$LOGOS_NAMES_REAL_WALLET_DIR` with the CLI at `$LOGOS_NAMES_REAL_CLI`.
    #[test]
    #[ignore = "runs the real CLI"]
    fn real_create_wallet() {
        let var = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
        let setup = Setup {
            program: var("LOGOS_NAMES_REAL_CLI"),
            wallet: var("LOGOS_NAMES_REAL_WALLET_DIR"),
            registry: Some("7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U".into()),
            sequencer: "https://testnet.lez.logos.co".into(),
        };
        let made = run_create_wallet(&setup).unwrap();
        let words = made["phrase"].as_str().map_or(0, |phrase| phrase.split(' ').count());
        println!("public {} private {} phrase words {words} problem {}", made["public"], made["private"], made["problem"]);
        assert!(made["public"].is_string() && made["private"].is_string());
        assert_eq!(saved_account(&setup.wallet, "public").as_deref(), made["public"].as_str());
        let again = run_create_wallet(&setup).unwrap();
        assert_eq!((again["public"].clone(), again["phrase"].clone()), (made["public"].clone(), Value::Null));
    }

    // ── Tokens ──────────────────────────────────────────────────────────

    const TOKEN: &str = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";
    const HOLDER: &str = "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR";

    #[test]
    fn token_amounts_reach_128_bits_and_no_further() {
        assert_eq!(amount_text(" 1,000_000 "), Ok("1000000".to_owned()));
        assert_eq!(amount_text(&u128::MAX.to_string()), Ok(u128::MAX.to_string()));
        assert_eq!(amount_text("007"), Ok("7".to_owned()));
        for bad in ["", "0", "000", "-1", "1.5", "1e3", "340282366920938463463374607431768211456", "--5", "five"] {
            assert!(amount_text(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_token_goes_to_a_name_or_a_written_account() {
        assert_eq!(token_to("Jef.lez"), Ok("jef".to_owned()));
        assert_eq!(token_to(&format!("Public/{HOLDER}")), Ok(format!("Public/{HOLDER}")));
        assert_eq!(token_to(&format!(" Private/{HOLDER} ")), Ok(format!("Private/{HOLDER}")));
        for bad in [HOLDER.to_owned(), format!("Private/{HOLDER}/x"), "Private/nope".to_owned(), "--from=public".to_owned(), "$(id)".to_owned(), String::new()] {
            assert!(token_to(&bad).is_err(), "{bad}");
        }
        assert!(token_definition("nope").is_err());
        assert!(token_definition(&registry::account_text(&registry::NATIVE_TOKEN)).unwrap_err().contains("native"));
    }

    #[test]
    fn a_token_send_is_built_from_checked_parts() {
        let program = [3; 32];
        let flag = format!("--token-program={}", registry::account_text(&program));
        assert_eq!(
            token_send_args(&program, TOKEN, "1,000", "Jef", true, false).unwrap(),
            strings(&[&flag, "token", "send", "--to=jef", "--from=private", "--", TOKEN, "1000"])
        );
        // `to_public` only means something for a name.
        assert_eq!(
            token_send_args(&program, TOKEN, "5", "jef", false, true).unwrap(),
            strings(&[&flag, "token", "send", "--to=jef", "--from=public", "--public", "--", TOKEN, "5"])
        );
        let to = format!("--to=Public/{HOLDER}");
        assert_eq!(
            token_send_args(&program, TOKEN, "5", &format!("Public/{HOLDER}"), false, true).unwrap(),
            strings(&[&flag, "token", "send", &to, "--from=public", "--", TOKEN, "5"])
        );
        for (definition, amount, to) in [("nope", "5", "jef"), (TOKEN, "0", "jef"), (TOKEN, "5", HOLDER), (TOKEN, "5", "-x")] {
            assert!(token_send_args(&program, definition, amount, to, false, false).is_err(), "{definition} {amount} {to}");
        }
        assert_eq!(token_receive_args(&program), strings(&[&flag, "token", "receive"]));
        // 0.23.8: explicit source selection for token sends.
        // Official auto omits `--from` (spends from token account + tops up from ATA).
        assert_eq!(
            token_send_args_from(&program, TOKEN, "222", "jef", TokenSendFrom::OfficialAuto, true).unwrap(),
            strings(&[&flag, "token", "send", "--to=jef", "--public", "--", TOKEN, "222"])
        );
        // Explicit public account passes `--from=Public/<id>`.
        let explicit = registry::parse_account(HOLDER).unwrap();
        assert_eq!(
            token_send_args_from(&program, TOKEN, "300", "jef", TokenSendFrom::PublicAccount(explicit), true).unwrap(),
            strings(&[&flag, "token", "send", "--to=jef", &format!("--from=Public/{HOLDER}"), "--public", "--", TOKEN, "300"])
        );
        // Plain and JSON target parsing + source resolution.
        let plain = parse_token_send_target(TOKEN).unwrap();
        assert_eq!(plain, TokenSendTarget { program: None, definition: TOKEN.to_owned(), from_auto: false, from_public: None });
        assert_eq!(choose_token_send_from(&plain, false, true).unwrap(), TokenSendFrom::OfficialAuto);
        assert_eq!(choose_token_send_from(&plain, false, false).unwrap(), TokenSendFrom::SetupPublic);
        assert_eq!(choose_token_send_from(&plain, true, true).unwrap(), TokenSendFrom::Private);

        let with_prog = parse_token_send_target(&format!("{}/{TOKEN}", registry::account_text(&program))).unwrap();
        assert_eq!(with_prog.program, Some(program));
        assert_eq!(with_prog.definition, TOKEN);

        let json_auto = parse_token_send_target(&json!({ "definition": TOKEN, "from": "auto" }).to_string()).unwrap();
        assert_eq!(choose_token_send_from(&json_auto, false, true).unwrap(), TokenSendFrom::OfficialAuto);
        assert!(choose_token_send_from(&json_auto, false, false).is_err());
        assert!(choose_token_send_from(&json_auto, true, true).is_err());

        let json_acct = parse_token_send_target(&json!({ "definition": TOKEN, "from": format!("Public/{HOLDER}") }).to_string()).unwrap();
        assert_eq!(choose_token_send_from(&json_acct, false, true).unwrap(), TokenSendFrom::PublicAccount(explicit));
        assert_eq!(choose_token_send_from(&json_acct, false, false).unwrap(), TokenSendFrom::PublicAccount(explicit));
        assert!(choose_token_send_from(&json_acct, true, true).is_err());

        assert!(parse_token_send_target(&json!({ "definition": TOKEN, "from": format!("Private/{HOLDER}") }).to_string()).is_err());
        assert!(parse_token_send_target("{not json").is_err());
    }

    #[test]
    fn token_accounts_are_read_from_names_json_and_checked() {
        let dir = scratch_dir("token-accounts");
        let saved = format!(
            r#"{{"public":"{PUBLIC}","token_accounts":{{"{TOKEN}":"{HOLDER}","not-an-id":"{HOLDER}","{HOLDER}":"not-an-account"}}}}"#
        );
        std::fs::write(dir.join("names.json"), saved).unwrap();
        let map = token_accounts(&dir);
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(TOKEN), Some(&json!(format!("Public/{HOLDER}"))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_token_list_is_read_from_the_last_line_and_checked() {
        let output = format!(
            "Latest block is 12\n{}\n",
            json!({
                "holdings": [
                    { "account": format!("Public/{HOLDER}"), "private": false, "definition": TOKEN, "name": "Demo\u{202E}xx", "balance": "1000250" },
                    { "account": format!("Private/{HOLDER}"), "private": true, "definition": TOKEN, "name": null, "balance": "200" },
                    { "account": HOLDER, "private": false, "definition": TOKEN, "name": "bare", "balance": "1" },
                    { "account": format!("Public/{HOLDER}"), "private": false, "definition": "nope", "name": "x", "balance": "1" },
                    { "account": format!("Public/{HOLDER}"), "private": false, "definition": TOKEN, "name": "x", "balance": "-1" },
                ],
                "pending": [
                    { "position": 21, "definition": TOKEN, "name": "Demo", "amount": "200", "to": HOLDER },
                    { "position": "x", "definition": TOKEN, "name": "Demo", "amount": "200", "to": HOLDER },
                ],
            })
        );
        let list = parse_token_list(&output).unwrap();
        assert_eq!(
            list["holdings"],
            json!([
                { "account": format!("Public/{HOLDER}"), "account_kind": "public", "definition": TOKEN, "name": "Demo xx", "balance": "1000250" },
                { "account": format!("Private/{HOLDER}"), "account_kind": "private", "definition": TOKEN, "name": null, "balance": "200" },
            ])
        );
        assert_eq!(list["pending"], json!([{ "position": 21, "definition": TOKEN, "name": "Demo", "amount": "200", "to": format!("Private/{HOLDER}") }]));
        assert_eq!(list["by_definition"], json!([]));
        // Official `names token list --json` includes `by_definition` (token account, ATA, other).
        let official_output = json!({
            "holdings": [
                { "account": format!("Public/{HOLDER}"), "private": false, "definition": TOKEN, "name": "Names", "balance": "200" },
                { "account": format!("Public/{PUBLIC}"), "private": false, "definition": TOKEN, "name": "Names", "balance": "0" },
            ],
            "by_definition": [
                {
                    "definition": TOKEN,
                    "name": "Names",
                    "token_account": format!("Public/{HOLDER}"),
                    "token_account_balance": "200",
                    "ata": PRIVATE,
                    "ata_balance": "69409999800",
                    "other": [
                        { "account": format!("Public/{PUBLIC}"), "private": false, "definition": TOKEN, "name": "Names", "balance": "0" },
                    ],
                },
            ],
            "pending": [],
        })
        .to_string();
        let official_list = parse_token_list(&official_output).unwrap();
        assert_eq!(
            official_list["by_definition"],
            json!([{
                "definition": TOKEN,
                "name": "Names",
                "token_account": format!("Public/{HOLDER}"),
                "token_account_balance": "200",
                "ata": format!("Public/{PRIVATE}"),
                "ata_balance": "69409999800",
                "other": [{
                    "account": format!("Public/{PUBLIC}"),
                    "account_kind": "public",
                    "definition": TOKEN,
                    "name": "Names",
                    "balance": "0",
                }],
            }])
        );
        assert!(parse_token_list("Error: no token program given").is_err());
    }

    #[test]
    fn a_token_jobs_log_says_what_it_sent() {
        let sent = token_outcome("sending 5 Demo\nproved in 515s\nsubmitted 18322d72\napplied in block 74\n");
        assert_eq!(sent, json!({ "tx": "18322d72", "block": 74, "applied": 1, "nothing": false }));
        let multi = token_outcome(
            "plan (3 steps) to send 222 Names\nstep 1/3: move 22 from ATA\nsubmitted aa11\napplied in block 410\nstep 2/3: create recipient ATA\nsubmitted bb22\napplied in block 411\nstep 3/3: transfer 222\nsubmitted cc33\napplied in block 412\n",
        );
        assert_eq!(multi, json!({ "tx": "cc33", "block": 412, "applied": 3, "nothing": false }));
        let received = token_outcome("receiving 1\nsubmitted aa\napplied in block 3\nreceiving 2\nsubmitted bb\napplied in block 9\n");
        assert_eq!((received["tx"].as_str(), received["block"].as_u64(), received["applied"].as_u64()), (Some("bb"), Some(9), Some(2)));
        assert_eq!(token_outcome("nothing to receive\n")["nothing"], true);
        assert_eq!(token_outcome("Error: refused")["tx"], Value::Null);
        let pool = token_outcome("fee: about 11209864, at most 37811097\nsubmitted ca7a\napplied in block 15162\nfee paid: 3584600\n{\"tx\":\"ca7a\",\"block\":15162}\n");
        assert_eq!((pool["tx"].as_str(), pool["block"].as_u64()), (Some("ca7a"), Some(15162)));
    }

    #[test]
    fn send_steps_touched_accounts_and_not_finished_log() {
        let h1 = "0fc86cf4000000000000000000000000000000000000000000000000000044df";
        let h2 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        // J2's log stopped during step 1 (move from ATA).
        let j2 = format!(
            "plan (2 steps) to send 12 TKNA to C6U8:\n\
             1. move 5 TKNA from ATA (Ekxkh9) to token account (Public/GTPoB3)\n\
             2. transfer 12 TKNA from token account to C6U8\n\
             step 1/2: move 5 TKNA from ATA (Ekxkh9) to token account (Public/GTPoB3)\n\
             fee: about 1608904, at most 5410017 (gas: 200000 cycles, limit 600000)\n\
             submitted {h1}\n\
             Error: not seen yet, still checking: {h1} was sent and is in no block yet after 360 s.\n"
        );
        assert_eq!(
            send_steps(&j2),
            Some(SendSteps {
                steps: 2,
                step: 1,
                doing: "moving 5 TKNA from your receive address into your token account".to_owned(),
                landed: 0,
                transfer_sent: false,
                waiting: Some(h1.to_owned()),
                split: None,
            })
        );

        // Same send with the new tool waiting through step 1 and finishing step 2.
        let j2_done = format!(
            "step 1/2: move 5 TKNA from ATA (Ekxkh9) to token account (Public/GTPoB3)\n\
             submitted {h1}\n\
             still waiting for step 1/2's block (6 min so far); the transfer is sent once it lands\n\
             still waiting for step 1/2's block (12 min so far); the transfer is sent once it lands\n\
             applied in block 15438\n\
             fee paid: 368416\n\
             step 2/2: transfer 12 TKNA from token account to C6U8\n\
             submitted {h2}\n\
             applied in block 15440\n"
        );
        assert_eq!(
            send_steps(&j2_done),
            Some(SendSteps {
                steps: 2,
                step: 2,
                doing: "the transfer".to_owned(),
                landed: 2,
                transfer_sent: true,
                waiting: None,
                split: None,
            })
        );

        // Partial top-up carries the split explanation and groups ungrouped tool amounts (R2 H-b).
        let split_log = format!(
            "plan (2 steps) to send 1,000,000 NAMES to C6U8:\n\
             Your token account holds 200 NAMES; moving 999,800 more from your receive address, then sending 1,000,000.\n\
             step 1/2: move 999,800 NAMES from ATA (Ekxkh9) to token account (Public/GTPoB3)\n\
             submitted {h1}\n"
        );
        let split_at = send_steps(&split_log).unwrap();
        assert_eq!(split_at.doing, "moving 999,800 NAMES from your receive address into your token account");
        assert_eq!(
            split_at.split.as_deref(),
            Some("Your token account holds 200 NAMES; moving 999,800 more from your receive address, then sending 1,000,000.")
        );
        assert_eq!(
            send_step_words("move 999800 NAMES (999800 base units) from ATA (Ekxkh9) to token account"),
            "moving 999,800 NAMES from your receive address into your token account"
        );

        // J1's three-step log stopped after step 2 (step 3 printed, no submitted).
        let j1_stopped = format!(
            "step 1/3: initialize token account for TKNA\n\
             submitted {h1}\n\
             applied in block 15400\n\
             step 2/3: move 10 TKNA from ATA to token account\n\
             submitted {h2}\n\
             applied in block 15402\n\
             step 3/3: transfer 10 TKNA from token account to C6U8\n\
             Error: send not finished: at step 3 of 3 the token account Public/{HOLDER} holds 0, less than the 10 to send\n"
        );
        let j1_at = send_steps(&j1_stopped).unwrap();
        assert_eq!((j1_at.steps, j1_at.step, j1_at.landed, j1_at.transfer_sent, j1_at.waiting), (3, 3, 2, false, None));

        // One-step send -> None.
        let one = format!("sending 3 TKNA to C6U8\nsubmitted {h2}\napplied in block 15450\n");
        assert_eq!(send_steps(&one), None);

        // send_step_words for all four descriptions and an unknown one.
        assert_eq!(send_step_words("move 5 TKNA from ATA (Ekxkh9) to token account"), "moving 5 TKNA from your receive address into your token account");
        assert_eq!(send_step_words("move 1.5 TKNA (1500000000000000000 base units) from ATA (Ekxkh9) to token account"), "moving 1.5 TKNA from your receive address into your token account");
        assert_eq!(send_step_words("initialize token account for TKNA"), "setting up your token account");
        assert_eq!(send_step_words("create recipient ATA (C6U8)"), "setting up the recipient's receive address");
        assert_eq!(send_step_words("transfer 12 TKNA from token account to C6U8"), "the transfer");
        assert_eq!(send_step_words("something else"), "a preparing step");

        // touched_accounts keeps distinct valid Public/<id> accounts and drops junk.
        let touches = format!(
            "touches Public/{PUBLIC} Public/{HOLDER} junk Private/{PRIVATE} Public/bad!\n\
             step 1/2: move 5 TKNA from ATA\n\
             touches Public/{PUBLIC} Public/{PRIVATE}\n"
        );
        assert_eq!(
            touched_accounts(&touches),
            vec![format!("Public/{PUBLIC}"), format!("Public/{HOLDER}"), format!("Public/{PRIVATE}")]
        );

        // not_seen_yet is false for a log ending in send_not_finished's text.
        let not_finished = format!(
            "step 1/2: move 5 TKNA from ATA\n\
             submitted {h1}\n\
             Error: send not finished: step 1 of 2 (move 5 TKNA from ATA) is still waiting for a block after 1560 s, so the transfer was not sent and nothing went to the recipient. Your tokens are still in this wallet. Send again once `names receipt {h1}` says applied.\n"
        );
        assert!(!not_seen_yet(&not_finished));
    }

    #[test]
    fn token_info_passes_the_program_and_cleans_the_name() {
        let dir = scratch_dir("token-info");
        let answer = json!({ "definition": TOKEN, "name": "Demo\u{200B}", "supply": "1000", "authority": HOLDER, "extra": 1 });
        let setup = setup(&dir, &format!("echo '{answer}'"));
        let info = run_token_info(&setup, &[3; 32], &registry::parse_account(TOKEN).unwrap()).unwrap();
        assert_eq!(info, json!({ "definition": TOKEN, "name": "Demo", "supply": "1000", "authority": HOLDER }));
        let refusing = Setup { program: fake_cli(&dir, "echo 'Error: not a token' >&2; exit 1"), ..setup };
        assert!(run_token_info(&refusing, &[3; 32], &[4; 32]).unwrap_err().contains("not a token"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn v8_cli_arg_builders_and_parse_mine() {
        assert_eq!(
            register_args_with_term("alice", true, "permanent").unwrap(),
            strings(&["register", "--public", "--term=permanent", "--", "alice"])
        );
        assert!(register_args_with_term("blog.alice", false, "1y").is_err());
        assert_eq!(
            renew_args("alice", "5y").unwrap(),
            strings(&["renew", "--term=5y", "--", "alice"])
        );
        assert_eq!(
            list_args("alice", "1,000", &format!("Public/{HOLDER}"), "7d", true).unwrap(),
            strings(&["list", &format!("--pay-to=Public/{HOLDER}"), "--expires=7d", "--public-name", "--", "alice", "1000"])
        );
        assert!(list_args("alice", "39", "", "", false).is_err());
        assert!(list_args("alice", "100", &format!("Private/{HOLDER}"), "", false).is_err());
        assert_eq!(cancel_args("alice").unwrap(), strings(&["cancel", "--", "alice"]));
        assert_eq!(buy_args("alice").unwrap(), strings(&["buy", "--", "alice"]));
        assert_eq!(
            subname_create_args("alice", "blog", &format!("Public/{HOLDER}"), true).unwrap(),
            strings(&["subname", "create", "--revocable", &format!("--owner=Public/{HOLDER}"), "--", "blog.alice"])
        );
        assert_eq!(
            subname_revoke_args("alice", "blog").unwrap(),
            strings(&["subname", "revoke", "--", "blog.alice"])
        );
        assert_eq!(
            subname_sale_args("alice", true, "500", &format!("Public/{HOLDER}")).unwrap(),
            strings(&["subname", "sale", "--price=500", &format!("--payout=Public/{HOLDER}"), "--", "alice"])
        );
        assert_eq!(
            subname_sale_args("alice", false, "", "").unwrap(),
            strings(&["subname", "sale", "--off", "--", "alice"])
        );
        assert_eq!(
            subname_buy_args("alice", "blog").unwrap(),
            strings(&["subname", "buy", "--", "blog.alice"])
        );
        assert_eq!(
            set_discover_args("alice", true, "").unwrap(),
            strings(&["profile", "--no-discover", "--", "alice"])
        );
        assert_eq!(
            set_discover_args("alice", false, "Alice Home").unwrap(),
            strings(&["profile", "--discover", "--display=Alice Home", "--", "alice"])
        );
        let parsed = parse_mine("alice  permanent (no expiry); held privately\nblog.alice  revocable subname; held privately\n");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["name"], "alice");
        assert_eq!(parsed[1]["name"], "blog.alice");
    }

    #[test]
    fn payment_address_builds_initial_key_transfer_and_account_entry() {
        let mut key7 = [7u8; 33];
        key7[0] = 0;
        let acc7 = crate::pay_address::key_account(&key7);
        let id7 = crate::pay_address::encode_base58_32(&acc7);
        let key7_hex = crate::pay_address::encode_hex(&key7);
        let addr7 = crate::pay_address::encode(&acc7, &key7).unwrap();

        // Shared pay_to accepts payment addresses and refuses mismatches.
        assert_eq!(
            pay_to(&addr7).unwrap(),
            PayTo::PayAddress { account: id7.clone(), key: key7_hex.clone() }
        );
        let mut key8 = [8u8; 33];
        key8[0] = 0;
        let mismatched = format!("lezpay:{id7}+{}", crate::pay_address::encode_hex(&key8));
        assert!(pay_to(&mismatched).unwrap_err().contains("mismatch"));

        // pay_account_args passes --to-initial-key=<key> for a payment address.
        let dir = scratch_dir("payaddr");
        let setup = setup(&dir, "exit 0");
        std::fs::write(setup.wallet.join("names.json"), format!("{{\"public\":\"{PUBLIC}\",\"private\":\"{PRIVATE}\"}}")).unwrap();
        // An account the chain hasn't seen: its initial key ALONE (LEZ v0.4.1 refuses --to with it).
        assert_eq!(
            pay_account_args(&setup, &addr7, "1,000", false, false).unwrap(),
            strings(&[
                "wallet",
                "auth-transfer",
                "send",
                &format!("--from=Public/{PUBLIC}"),
                &format!("--to-initial-key={key7_hex}"),
                "--amount=1000",
            ])
        );
        // A seen one: --to alone, the key not passed.
        assert_eq!(
            pay_account_args(&setup, &addr7, "1,000", false, true).unwrap(),
            strings(&[
                "wallet",
                "auth-transfer",
                "send",
                &format!("--from=Public/{PUBLIC}"),
                &format!("--to=Public/{id7}"),
                "--amount=1000",
            ])
        );
        assert!(pay_account_args(&setup, &mismatched, "100", false, true).is_err());

        // account_entry exposes public_key + payment_address for matching public accounts only.
        let entry = account_entry(&json!({
            "account": format!("Public/{id7}"),
            "balance": "0",
            "default": true,
            "public_key": key7_hex,
        }))
        .unwrap();
        assert_eq!(entry["public_key"], key7_hex);
        assert_eq!(entry["payment_address"], addr7);

        // Mismatched public_key never produces a payment_address.
        let bad_entry = account_entry(&json!({
            "account": format!("Public/{id7}"),
            "balance": "0",
            "default": false,
            "public_key": crate::pay_address::encode_hex(&key8),
        }))
        .unwrap();
        assert_eq!(bad_entry["payment_address"], Value::Null);

        // Private accounts never expose public_key or payment_address.
        let priv_entry = account_entry(&json!({
            "account": format!("Private/{PRIVATE}"),
            "balance": "50",
            "default": true,
            "public_key": key7_hex,
        }))
        .unwrap();
        assert_eq!(priv_entry["public_key"], Value::Null);
        assert_eq!(priv_entry["payment_address"], Value::Null);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dismiss_pending_edits_only_the_pending_entry() {
        let dir = std::env::temp_dir().join(format!(
            "logos-names-cli-dismiss-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Missing file: Ok(false), creates nothing.
        assert_eq!(dismiss_pending(&dir, "roykeane"), Ok(false));
        assert!(!dir.join("names.json").exists());

        let storage_bytes = br#"{"secret_keys":["untouched"]}"#;
        std::fs::write(dir.join(STORAGE_FILE), storage_bytes).unwrap();
        let initial = json!({
            "public": PUBLIC,
            "private": PRIVATE,
            "anon": "anon-quiet-otter",
            "names": ["jef", "alice"],
            "pending": {
                "roykeane": { "made": 123, "failed": "not enough funds" },
                "othername": { "made": 456 }
            }
        });
        std::fs::write(dir.join("names.json"), initial.to_string()).unwrap();

        // Unknown name returns Ok(false) and leaves everything intact.
        assert_eq!(dismiss_pending(&dir, "nobody"), Ok(false));

        // Dismissing roykeane removes ONLY roykeane from pending.
        assert_eq!(dismiss_pending(&dir, "roykeane"), Ok(true));
        assert_eq!(dismiss_pending(&dir, "roykeane"), Ok(false));

        let after: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("names.json")).unwrap()).unwrap();
        assert_eq!(after["public"], PUBLIC);
        assert_eq!(after["private"], PRIVATE);
        assert_eq!(after["anon"], "anon-quiet-otter");
        assert_eq!(after["names"], json!(["jef", "alice"]));
        assert!(after["pending"].get("roykeane").is_none());
        assert_eq!(after["pending"]["othername"]["made"], 456);
        assert_eq!(std::fs::read(dir.join(STORAGE_FILE)).unwrap(), storage_bytes);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn feed_outcome_keeps_stdout_printed_before_timeout() {
        let dir = std::env::temp_dir().join(format!(
            "logos-names-cli-timeout-out-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("slow-send.sh");
        std::fs::write(&script, "#!/bin/sh\necho 'submitted deadbeef1234'\nexec sleep 5\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let setup = Setup {
            program: script.clone(),
            wallet: dir.clone(),
            registry: None,
            sequencer: "http://127.0.0.1:1".to_owned(),
        };
        let outcome = run_with_input_outcome(&setup, vec!["module".to_owned(), "send".to_owned()], "{}", Duration::from_millis(2000)).unwrap();
        assert!(outcome.timed_out);
        assert_eq!(outcome.code, None);
        assert!(outcome.out.contains("submitted deadbeef1234"), "got {:?}", outcome.out);
        assert!(outcome.timeout_message.as_deref().is_some_and(|m| m.contains("took more than")));

        // Round 8 C6: an app's call stops waiting shortly after it is submitted, never before.
        let began = Instant::now();
        let outcome = run_send_outcome(&setup, vec!["module".to_owned(), "send".to_owned()], "{}", Duration::from_secs(60), Duration::from_millis(300)).unwrap();
        assert!(outcome.timed_out && outcome.out.contains("submitted deadbeef1234"), "{outcome:?}");
        assert!(began.elapsed() < Duration::from_secs(4), "stopped soon after submitting, not at the 5 s sleep's end");
        let quiet = dir.join("quiet-send.sh");
        std::fs::write(&quiet, "#!/bin/sh\nsleep 1\necho 'submitted cafe'\necho 'applied in block 9'\n").unwrap();
        std::fs::set_permissions(&quiet, std::fs::Permissions::from_mode(0o755)).unwrap();
        let quiet_setup = Setup { program: quiet, wallet: dir.clone(), registry: None, sequencer: "http://127.0.0.1:1".to_owned() };
        // A CLI slow to submit isn't stopped by `after`; one that finishes in time ends on its own.
        let outcome = run_send_outcome(&quiet_setup, vec!["module".to_owned(), "send".to_owned()], "{}", Duration::from_secs(60), Duration::from_secs(5)).unwrap();
        assert!(!outcome.timed_out && outcome.code == Some(0) && outcome.out.contains("applied in block 9"), "{outcome:?}");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn landed_block_reads_all_three_block_line_shapes() {
        assert_eq!(landed_block("submitted ab\napplied in block 42\nfee paid: 10"), Some(42));
        assert_eq!(landed_block("submitted ab\npaid in block 15820\nfee paid: 4432"), Some(15820));
        assert_eq!(landed_block("Transaction hash is ab\nTransaction is included in block 7."), Some(7));
        assert_eq!(landed_block("paid in block 1\napplied in block 9"), Some(9));
        assert_eq!(landed_block("submitted ab\nError: not seen yet"), None);
    }

    #[test]
    fn a_catch_up_is_told_only_while_it_goes_on() {
        let dir = scratch_dir("catching-up");
        assert_eq!(catching_up(&dir), None);
        let file = dir.join("names-catchup.json");
        std::fs::write(&file, r#"{"from":100,"at":350,"to":8700,"more":1}"#).unwrap();
        assert_eq!(catching_up(&dir), Some(json!({ "from": 100, "at": 350, "to": 8700 })));
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(60)).unwrap();
        assert_eq!(catching_up(&dir), None, "left by a tool that was ended");
        std::fs::write(&file, r#"{"from":100"#).unwrap();
        assert_eq!(catching_up(&dir), None, "half written");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A run the host waits for knows whose it is, and ends with it (cli/src/parent.rs); a job is
    /// never told, as it outlives the host.
    #[test]
    fn a_run_waited_for_names_this_process_and_a_job_does_not() {
        let dir = scratch_dir("parent-env");
        let setup = setup(&dir, "echo \"parent=[$LOGOS_NAMES_PARENT]\"");
        let (_, out, _) = run_capture(&setup, vec!["balance".to_owned()], VERSION_PATIENCE).unwrap();
        assert!(out.contains(&format!("parent=[{}]", std::process::id())), "{out}");
        let jobs = Jobs { dir: dir.join("jobs") };
        std::fs::create_dir_all(&jobs.dir).unwrap();
        jobs.start_with_env(&setup, "-wallet-77", WALLET_JOB, "shield", vec!["setup".to_owned()], &[]).unwrap();
        let log = jobs.path("-wallet-77", "log");
        let started = Instant::now();
        let text = loop {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            if text.contains("parent=") || started.elapsed() > Duration::from_secs(10) {
                break text;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(text.contains("parent=[]"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_with_env_scratch_sets_some_and_removes_none() {
        let dir = std::env::temp_dir().join(format!(
            "logos-names-cli-env-remove-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_file = dir.join("env.txt");
        let script = dir.join("record-env.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nenv > '{}'\n", out_file.display()),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        std::env::set_var("NAMES_TEST_REMOVED_ENV", "inherited");
        struct Unset;
        impl Drop for Unset {
            fn drop(&mut self) {
                std::env::remove_var("NAMES_TEST_REMOVED_ENV");
            }
        }
        let _unset = Unset;

        let jobs = Jobs { dir: dir.join("jobs") };
        private_dir(&jobs.dir).unwrap();
        let setup = Setup {
            program: script,
            wallet: dir.clone(),
            registry: None,
            sequencer: "http://127.0.0.1:1".to_owned(),
        };
        let id = jobs.prepare(WALLET_JOB).unwrap();
        jobs.start_with_env_scratch(
            &setup,
            &id,
            WALLET_JOB,
            "env_check",
            vec![],
            &[("NAMES_TEST_REMOVED_ENV", None), ("NAMES_TEST_SET_ENV", Some("kept"))],
            None,
        )
        .unwrap();
        for _ in 0..40 {
            if out_file.is_file() && jobs.state(&id).is_ok_and(|s| s["state"] == "done") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let logged = std::fs::read_to_string(&out_file).unwrap();
        assert!(!logged.contains("NAMES_TEST_REMOVED_ENV="), "{logged}");
        assert!(logged.contains("NAMES_TEST_SET_ENV=kept"), "{logged}");

        let _ = std::fs::remove_dir_all(dir);
    }
}
