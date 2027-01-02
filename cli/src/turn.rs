//! One public account's transactions at a time, across the names runs on one wallet (0.21.16).
//!
//! A LEZ account signs each transaction with its next nonce, so two runs sending from the same
//! account at once (a ChunkTech upload's batch of pieces and a Send) take the same nonces and
//! one is refused. The account's *turn* is an exclusive lock on
//! `names-turns/<account>.lock` beside the wallet's storage:
//!
//! - A Send, a registration's commit or its reveal takes the turn with [`How::Now`]: it leaves an
//!   ask (`<account>.want-<pid>`) and waits for the lock, which an upload lets go between its
//!   batches (once the batch it is sending has landed: up to a minute).
//! - An upload takes the turn with [`How::Polite`] for each batch: while anyone else asks, it
//!   waits (it is *paused*), so an ask never waits more than one batch.
//!
//! The lock is the operating system's, so a run that stops (or is killed) gives its turn up;
//! an ask whose process is gone is ignored and removed.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};

/// How a run takes an account's turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Asks for it, and waits at most `max_wait` (then nothing is sent).
    Now { max_wait: Duration },
    /// Waits while anyone else asks (paused), for at most `max_pause` in all, then takes it.
    Polite { max_pause: Duration },
}

/// What a Send or a registration step waits for the account at most: an upload pauses at the
/// end of its batch, at most 4 minutes away (a batch's wait for its block), so 5 minutes means
/// something else holds it. Nothing is sent then.
pub const SEND_MAX_WAIT: Duration = Duration::from_secs(5 * 60);

/// The longest an upload stays paused for asks before it carries on anyway (a run that asked
/// and then hung): long enough for a registration's commit or reveal, or a few Sends.
pub const UPLOAD_MAX_PAUSE: Duration = Duration::from_secs(20 * 60);

const POLL: Duration = Duration::from_millis(250);

/// How often a wait is said again, so the Basecamp module, which stops a job that says nothing
/// for 5 minutes, sees the run is waiting, not stuck.
const SAY_AGAIN: Duration = Duration::from_secs(60);

/// What a turn-taker hears while it waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// `Now`: another run holds the account (an upload's batch landing).
    ForTurn,
    /// `Polite`: another run asked for the account; the upload is paused for it.
    Paused,
    /// `Polite`: the ask is done and the upload has the account again.
    Resumed,
}

/// An account's turn, held until dropped.
#[derive(Debug)]
pub struct Turn {
    _lock: Option<File>,
}

/// The folder of turns for the wallet whose storage is `storage_path`.
pub fn dir_for(storage_path: &Path) -> PathBuf {
    storage_path.with_file_name("names-turns")
}

/// The wallet's folder of turns (`LEE_WALLET_HOME_DIR`).
pub fn wallet_dir() -> Result<PathBuf> {
    Ok(dir_for(&crate::fetch_persistent_storage_path()?))
}

fn lock_path(dir: &Path, account: &str) -> PathBuf {
    dir.join(format!("{account}.lock"))
}

fn want_path(dir: &Path, account: &str, pid: u32) -> PathBuf {
    dir.join(format!("{account}.want-{pid}"))
}

fn alive(pid: u32) -> bool {
    // SAFETY: kill with signal 0 only checks that the process exists.
    pid == std::process::id() || unsafe { libc::kill(pid as libc::pid_t, 0) } == 0
}

/// Whether a run other than this one asks for `account`'s turn now. Asks left by runs that are
/// gone are removed.
pub fn asked(dir: &Path, account: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let prefix = format!("{account}.want-");
    let mut found = false;
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(pid) = file.to_str().and_then(|name| name.strip_prefix(&prefix)).and_then(|pid| pid.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        if alive(pid) {
            found = true;
        } else {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    found
}

fn try_lock(path: &Path) -> Result<Option<File>> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    // SAFETY: a plain flock on a descriptor this function owns.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(None)
    } else {
        bail!("cannot lock {}: {error}", path.display())
    }
}

/// Removes this run's ask when it is done with, however `take` ends.
struct Ask(PathBuf);

impl Drop for Ask {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Takes `account`'s turn in `dir` (made if missing), as `how` says; `heard` is told once of
/// each change in what it waits for.
pub fn take(dir: &Path, account: &str, how: How, mut heard: impl FnMut(Waiting)) -> Result<Turn> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let lock = lock_path(dir, account);
    let started = Instant::now();
    match how {
        How::Now { max_wait } => {
            let ask = Ask(want_path(dir, account, std::process::id()));
            std::fs::write(&ask.0, b"").with_context(|| format!("cannot write {}", ask.0.display()))?;
            let mut told: Option<Instant> = None;
            loop {
                if let Some(file) = try_lock(&lock)? {
                    return Ok(Turn { _lock: Some(file) });
                }
                if told.is_none_or(|at| at.elapsed() >= SAY_AGAIN) {
                    heard(Waiting::ForTurn);
                    told = Some(Instant::now());
                }
                if started.elapsed() >= max_wait {
                    bail!(
                        "Public/{account} stayed busy with another transaction for {} minutes, so nothing was sent; try again",
                        max_wait.as_secs() / 60
                    );
                }
                std::thread::sleep(POLL);
            }
        }
        How::Polite { max_pause } => {
            // Paused while anyone asks, and while another run holds the account (a Send that has
            // taken it, waiting for its block): said again every minute, so the module, which
            // stops an upload silent for 5 minutes, sees it waits.
            let mut paused = false;
            let mut told = Instant::now();
            let mut pause = |heard: &mut dyn FnMut(Waiting)| {
                if !paused || told.elapsed() >= SAY_AGAIN {
                    heard(Waiting::Paused);
                    paused = true;
                    told = Instant::now();
                }
            };
            loop {
                if asked(dir, account) && started.elapsed() < max_pause {
                    pause(&mut heard);
                    std::thread::sleep(POLL);
                    continue;
                }
                let file = try_lock(&lock)?;
                // Past the safety limit a run that holds the account and hangs doesn't stop the
                // upload either: it carries on without the lock (a clash then is refused, not lost).
                if file.is_some() || started.elapsed() >= max_pause {
                    drop(pause);
                    if paused {
                        heard(Waiting::Resumed);
                    }
                    return Ok(Turn { _lock: file });
                }
                pause(&mut heard);
                std::thread::sleep(POLL);
            }
        }
    }
}

/// The account a `names wallet` command sends from publicly, if it is a send
/// (`auth-transfer send --from=Public/<id>` or `--from Public/<id>`): bare.
pub fn wallet_send_from(args: &[String]) -> Option<String> {
    if !args.iter().any(|arg| arg == "auth-transfer") || !args.iter().any(|arg| arg == "send") {
        return None;
    }
    let mut from = None;
    for (at, arg) in args.iter().enumerate() {
        if let Some(value) = arg.strip_prefix("--from=") {
            from = Some(value.to_owned());
        } else if arg == "--from" {
            from = args.get(at + 1).cloned();
        }
    }
    from.and_then(|from| from.strip_prefix("Public/").map(str::to_owned))
}

/// Takes `account`'s turn on this wallet for a Send or a registration step, saying on standard
/// output when it has to wait for an upload from the same account to pause.
pub fn take_now(account: &str) -> Result<Turn> {
    let mut waited = false;
    let turn = take(&wallet_dir()?, account, How::Now { max_wait: SEND_MAX_WAIT }, |waiting| {
        if waiting == Waiting::ForTurn {
            waited = true;
            println!("{WAITING_LINE} Public/{account} to pause (up to a minute: its batch lands first)");
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }
    })?;
    if waited {
        println!("{GOT_LINE}");
    }
    Ok(turn)
}

/// How long a change waits for another of the same account to be submitted: it is tried and signed
/// in seconds.
const SUBMIT_MAX_WAIT: Duration = Duration::from_secs(60);

/// Held by `names module send` from before it reads the account's number until its change is with
/// the sequencer, so that a restarted Names never sends from an account while a run left by the
/// one before still does. A lock of its own: an approved batch holds the account's turn itself
/// around each `module send` it runs.
pub fn submitting(account: &str) -> Result<File> {
    submitting_in(&wallet_dir()?, account, SUBMIT_MAX_WAIT)
}

fn submitting_in(dir: &Path, account: &str, max_wait: Duration) -> Result<File> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let lock = dir.join(format!("{account}.sending"));
    let started = Instant::now();
    loop {
        if let Some(file) = try_lock(&lock)? {
            return Ok(file);
        }
        if started.elapsed() >= max_wait {
            bail!("Public/{account} is still sending another change, so nothing was sent; try again in a minute");
        }
        std::thread::sleep(POLL);
    }
}

/// What a run waiting for its account's turn prints (the module shows it as the job's note).
pub const WAITING_LINE: &str = "waiting for the upload from";
/// What it prints once it has the turn after waiting.
pub const GOT_LINE: &str = "the account is free; sending now";

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("names-turn-{label}-{}-{:?}", std::process::id(), Instant::now()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const ACCOUNT: &str = "CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk";

    #[test]
    fn one_change_of_an_account_is_submitted_at_a_time() {
        let dir = scratch("sending");
        let first = submitting_in(&dir, ACCOUNT, Duration::ZERO).unwrap();
        let refused = submitting_in(&dir, ACCOUNT, Duration::from_millis(300)).unwrap_err().to_string();
        assert!(refused.contains("nothing was sent"), "{refused}");
        // An approved batch holds the account's turn around each of its sends.
        drop(take(&dir, ACCOUNT, How::Now { max_wait: Duration::ZERO }, |_| ()).unwrap());
        drop(first);
        submitting_in(&dir, ACCOUNT, Duration::ZERO).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_free_account_is_taken_at_once_and_given_back_on_drop() {
        let dir = scratch("free");
        let mut heard = Vec::new();
        let turn = take(&dir, ACCOUNT, How::Now { max_wait: Duration::from_secs(1) }, |w| heard.push(w)).unwrap();
        assert!(heard.is_empty(), "no wait: {heard:?}");
        assert!(!want_path(&dir, ACCOUNT, std::process::id()).exists(), "the ask is gone once taken");
        // Held: another taker can't have it now.
        assert!(try_lock(&lock_path(&dir, ACCOUNT)).unwrap().is_none());
        drop(turn);
        assert!(try_lock(&lock_path(&dir, ACCOUNT)).unwrap().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The upload's side of the handshake: an ask from a live run pauses it until the ask is
    /// gone; then it says it carries on and has the turn.
    #[test]
    fn an_upload_pauses_while_a_send_asks_and_resumes_after() {
        let dir = scratch("pause");
        // A live process other than this one: the parent of this test process.
        let other = unsafe { libc::getppid() } as u32;
        let ask = want_path(&dir, ACCOUNT, other);
        std::fs::write(&ask, b"").unwrap();
        assert!(asked(&dir, ACCOUNT));
        let remover = {
            let ask = ask.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(600));
                std::fs::remove_file(ask).unwrap();
            })
        };
        let started = Instant::now();
        let mut heard = Vec::new();
        let turn = take(&dir, ACCOUNT, How::Polite { max_pause: Duration::from_secs(30) }, |w| heard.push(w)).unwrap();
        remover.join().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(550), "it waited for the ask");
        assert_eq!(heard, [Waiting::Paused, Waiting::Resumed]);
        drop(turn);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An ask left by a run that is gone pauses nothing, and is cleared.
    #[test]
    fn an_ask_from_a_gone_run_is_ignored_and_removed() {
        let dir = scratch("stale");
        let gone = want_path(&dir, ACCOUNT, 999_999);
        std::fs::write(&gone, b"").unwrap();
        let mut heard = Vec::new();
        let _turn = take(&dir, ACCOUNT, How::Polite { max_pause: Duration::from_secs(30) }, |w| heard.push(w)).unwrap();
        assert!(heard.is_empty(), "{heard:?}");
        assert!(!gone.exists());
        // Another account's ask pauses nothing either.
        std::fs::write(want_path(&dir, "7wx3U7qMRWopjKXH67t9WpuNiNyB12pXUhB6CNA1LznR", unsafe { libc::getppid() } as u32), b"").unwrap();
        assert!(!asked(&dir, ACCOUNT));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A pause never lasts past its safety limit: a run that asked and hung can't stop an upload.
    #[test]
    fn a_pause_ends_at_its_safety_limit() {
        let dir = scratch("limit");
        std::fs::write(want_path(&dir, ACCOUNT, unsafe { libc::getppid() } as u32), b"").unwrap();
        let started = Instant::now();
        let mut heard = Vec::new();
        let _turn = take(&dir, ACCOUNT, How::Polite { max_pause: Duration::from_millis(400) }, |w| heard.push(w)).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(heard, [Waiting::Paused, Waiting::Resumed]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Another run holding `account`'s turn in `dir` (a separate process, as a running upload
    /// is) until a line is written to its standard input: returns once it holds it.
    fn held_elsewhere(dir: &Path) -> std::process::Child {
        use std::io::BufRead as _;
        let script = "import fcntl,sys\nf=open(sys.argv[1],'a')\nfcntl.flock(f,fcntl.LOCK_EX)\nprint('held',flush=True)\nsys.stdin.readline()\n";
        let mut child = std::process::Command::new("python3")
            .args(["-c", script, lock_path(dir, ACCOUNT).to_str().unwrap()])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("python3 runs");
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "held");
        child
    }

    /// The Send's side: while another run holds the account it waits and says so, and it gets
    /// the turn once that is let go; past its limit nothing is sent. The holder lets go only
    /// after the waiter has said it waits, so this never depends on timing.
    #[test]
    fn a_send_waits_for_the_holder_then_takes_the_turn() {
        use std::io::Write as _;
        let dir = scratch("send");
        let mut holder = held_elsewhere(&dir);
        let refused = take(&dir, ACCOUNT, How::Now { max_wait: Duration::from_millis(300) }, |_| {}).unwrap_err();
        assert!(refused.to_string().contains("nothing was sent"), "{refused}");
        let mut release = holder.stdin.take();
        let mut heard = Vec::new();
        let _turn = take(&dir, ACCOUNT, How::Now { max_wait: Duration::from_secs(60) }, |w| {
            heard.push(w);
            // Told it waits: now the holder lets go.
            if let Some(mut stdin) = release.take() {
                stdin.write_all(b"go\n").unwrap();
            }
        })
        .unwrap();
        assert_eq!(heard.first(), Some(&Waiting::ForTurn), "a run that waits says so");
        assert!(heard.iter().all(|w| *w == Waiting::ForTurn));
        holder.wait().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An upload whose account another run holds (a Send that took a free turn, waiting for its
    /// block) is paused too, and says so, even with no ask left: it was silent for minutes, which
    /// the module's 5-minute stall guard would take as stuck, and its fee took in the Send's amount.
    #[test]
    fn an_upload_is_paused_while_another_run_holds_the_account() {
        use std::io::Write as _;
        let dir = scratch("held");
        let mut holder = held_elsewhere(&dir);
        let mut release = holder.stdin.take();
        let mut heard = Vec::new();
        let _turn = take(&dir, ACCOUNT, How::Polite { max_pause: Duration::from_secs(60) }, |w| {
            heard.push(w);
            if let Some(mut stdin) = release.take() {
                stdin.write_all(b"go\n").unwrap();
            }
        })
        .unwrap();
        assert_eq!(heard, [Waiting::Paused, Waiting::Resumed]);
        holder.wait().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wallet_send_names_its_public_account() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            wallet_send_from(&args(&["auth-transfer", "send", &format!("--from=Public/{ACCOUNT}"), "--to=Public/x", "--amount=5"])).as_deref(),
            Some(ACCOUNT)
        );
        assert_eq!(wallet_send_from(&args(&["auth-transfer", "send", "--from", &format!("Public/{ACCOUNT}")])).as_deref(), Some(ACCOUNT));
        assert_eq!(wallet_send_from(&args(&["auth-transfer", "send", "--from=Private/abc"])), None, "a private send uses no public nonce");
        assert_eq!(wallet_send_from(&args(&["account", "list"])), None);
    }
}
