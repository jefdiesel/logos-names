//! What a run does when the Basecamp module that started it is gone.
//!
//! The module keeps the time limit of each run it waits for, so once its process had ended nothing
//! stopped a run: a `names balance` catching up with the chain went on for minutes, holding the
//! wallet's lock, and the restarted Names said "busy" (1 January 2027).
//!
//! The module names its process in [`PARENT_ENV`] for the runs it waits for, never for its jobs
//! (a send, a registration), which are meant to outlive it. When that process is gone:
//! - a run that only reads ends at once. Ending it between any two steps is safe: a wallet save is
//!   a whole new file renamed into place, and the system gives the wallet's lock back.
//! - any other run carries on to its own end. Its output goes through a pipe of its own that
//!   always has a reader ([`relay`]): printing to the module's pipe once nobody reads it would end
//!   the run in the middle of its work. The watch alone isn't enough: it sees the parent gone up to
//!   [`EVERY`] late, and a line printed in between cut off a registration (2 January 2027).
//!
//! Without the variable (`names` in a terminal) nothing is watched.

use std::time::Duration;

use crate::{Command, board, chain, module, nft, swap, tokens, v8, wrap, zone};

/// The process that waits for this run.
pub const PARENT_ENV: &str = "LOGOS_NAMES_PARENT";

/// How often the watch looks.
const EVERY: Duration = Duration::from_millis(250);

/// Set once the watch has seen the parent gone.
static GONE_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the module that named itself is gone.
pub fn is_gone() -> bool {
    GONE_NOW.load(std::sync::atomic::Ordering::SeqCst)
}

/// The exit status of a read ended because nobody waits for it any more.
pub const GONE: i32 = 75;

/// The parent the module named, taken out of the environment so that what this run starts (a
/// background registration) isn't tied to it.
pub fn named() -> Option<libc::pid_t> {
    let value = std::env::var(PARENT_ENV).ok();
    if value.is_some() {
        // SAFETY: as `names` starts, before anything else reads the environment (`prover::start`
        // sets its own the same way).
        unsafe { std::env::remove_var(PARENT_ENV) };
    }
    value?.trim().parse().ok().filter(|pid| *pid > 1)
}

/// Watches `parent` from a thread of its own for the run of `command`.
pub fn watch(parent: libc::pid_t, command: &Command) {
    let reads = only_reads(command);
    // SAFETY: getppid never fails.
    let direct = unsafe { libc::getppid() } == parent;
    if !reads {
        relay::start();
    }
    std::thread::spawn(move || {
        while !gone(parent, direct) {
            std::thread::sleep(EVERY);
        }
        if reads {
            // SAFETY: ends the process at once; see the module docs for why that is safe here.
            unsafe { libc::_exit(GONE) }
        }
        GONE_NOW.store(true, std::sync::atomic::Ordering::SeqCst);
        silence();
    });
}

/// Whether `parent` has ended. A direct parent shows by the system giving this run another one
/// (not always process 1); with a starter in between, by the process being there.
fn gone(parent: libc::pid_t, direct: bool) -> bool {
    // SAFETY: neither call touches memory; signal 0 only asks whether the process exists.
    unsafe {
        if direct {
            libc::getppid() != parent
        } else {
            libc::kill(parent, 0) != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        }
    }
}

/// Standard output and error by way of a pipe of this run's own, passed on by a thread to where they
/// went before. Once nobody reads there, what is printed is dropped and the run never notices: not
/// its own lines, not the wallet library's, not a panic's message.
mod relay {
    use std::sync::{Mutex, OnceLock};

    struct Stream {
        /// The end of the run's own pipe that is read here; reading it never waits.
        from: libc::c_int,
        /// Where the output went before.
        to: libc::c_int,
        /// One reader at a time, so that the lines keep their order as the run ends.
        turn: Mutex<()>,
    }

    static STREAMS: OnceLock<Vec<Stream>> = OnceLock::new();

    /// Puts the pipes in place. Where the system gives none, the output stays as it was.
    pub fn start() {
        if STREAMS.get().is_some() {
            return;
        }
        let streams = [libc::STDOUT_FILENO, libc::STDERR_FILENO].into_iter().filter_map(stream).collect();
        if STREAMS.set(streams).is_err() {
            return;
        }
        // However the run ends (the end of `main`, `exit`, a panic), its last lines still go out.
        // SAFETY: `last_lines` is a plain function that stays valid as long as the process.
        unsafe { libc::atexit(last_lines) };
        for stream in STREAMS.get().into_iter().flatten() {
            std::thread::spawn(move || {
                loop {
                    let mut ready = libc::pollfd { fd: stream.from, events: libc::POLLIN, revents: 0 };
                    // SAFETY: one pollfd, on a descriptor this module keeps open.
                    let found = unsafe { libc::poll(&raw mut ready, 1, -1) };
                    if found > 0 && !pass_on(stream) {
                        return;
                    }
                }
            });
        }
    }

    /// Replaces the descriptor `shown` by a pipe of this run's own.
    fn stream(shown: libc::c_int) -> Option<Stream> {
        // SAFETY: plain descriptor calls; each descriptor made here is used only by this module, and
        // kept from the programs this run starts (they get `shown` itself, as before).
        unsafe {
            let to = libc::fcntl(shown, libc::F_DUPFD_CLOEXEC, 3);
            if to < 0 {
                return None;
            }
            let mut ends = [-1; 2];
            if libc::pipe(ends.as_mut_ptr()) != 0 {
                libc::close(to);
                return None;
            }
            let [from, into] = ends;
            libc::fcntl(from, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(from, libc::F_SETFL, libc::O_NONBLOCK);
            let placed = libc::dup2(into, shown) >= 0;
            libc::close(into);
            if !placed {
                libc::close(from);
                libc::close(to);
                return None;
            }
            Some(Stream { from, to, turn: Mutex::new(()) })
        }
    }

    /// Passes on what is there now. `false` once nothing more can come.
    fn pass_on(stream: &Stream) -> bool {
        let _turn = stream.turn.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut buffer = [0_u8; 16 * 1024];
        loop {
            // SAFETY: reads into a buffer of that length.
            let read = unsafe { libc::read(stream.from, buffer.as_mut_ptr().cast(), buffer.len()) };
            match usize::try_from(read) {
                Ok(0) => return false,
                Ok(length) => write(stream.to, &buffer[..length]),
                Err(_) if interrupted() => {}
                // Empty for now.
                Err(_) => return true,
            }
        }
    }

    /// Writes all of `bytes`, or drops the rest when nobody reads there any more.
    fn write(to: libc::c_int, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            // SAFETY: writes from a buffer of that length. Rust ignores SIGPIPE, so a closed pipe
            // is an error here, not the end of the process.
            let written = unsafe { libc::write(to, bytes.as_ptr().cast(), bytes.len()) };
            match usize::try_from(written) {
                Ok(length) => bytes = &bytes[length..],
                Err(_) if interrupted() => {}
                Err(_) => return,
            }
        }
    }

    fn interrupted() -> bool {
        std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
    }

    extern "C" fn last_lines() {
        for stream in STREAMS.get().into_iter().flatten() {
            pass_on(stream);
        }
    }
}

/// Sends the rest of the output nowhere.
fn silence() {
    // SAFETY: plain descriptor calls on this process's own standard output and error.
    unsafe {
        let nowhere = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
        if nowhere >= 0 {
            libc::dup2(nowhere, libc::STDOUT_FILENO);
            libc::dup2(nowhere, libc::STDERR_FILENO);
        }
    }
}

/// Whether `command` only reads, so that it may be ended at any moment. Every command is named
/// here, none by a wildcard: a new one doesn't build until it is put on one side. When unsure: false.
fn only_reads(command: &Command) -> bool {
    match command {
        Command::Balance { .. }
        | Command::Market { .. }
        | Command::Sites { .. }
        | Command::ClaimsRoot { .. }
        | Command::Settings
        | Command::AccountLogEntry { .. }
        | Command::VerifyAccount { .. }
        | Command::Resolve { .. }
        | Command::RlnAuth { .. }
        | Command::Address { .. }
        | Command::Receipt { .. }
        | Command::ProverStatus
        | Command::Stats { .. }
        | Command::Feed { .. }
        | Command::PostsOf { .. }
        | Command::Thread { .. } => true,
        Command::Receive { list, .. } => *list,
        // Adding or finding a name writes names.json.
        Command::Mine { add, discover } => add.is_none() && !*discover,
        Command::Bridge { yes, .. } => !*yes,
        Command::Wrap(wrap::WrapArgs { dry_run, .. }) => *dry_run,
        Command::Unwrap(wrap::UnwrapArgs { dry_run, .. }) => *dry_run,
        Command::Swap(args) => match &args.action {
            Some(swap::SwapAction::Quote { .. } | swap::SwapAction::Pool { .. } | swap::SwapAction::Pools { .. }) => true,
            Some(swap::SwapAction::Add { .. } | swap::SwapAction::Remove { .. }) | None => false,
        },
        Command::Token(command) => match command {
            tokens::TokenCommand::List { .. } | tokens::TokenCommand::Info { .. } => true,
            tokens::TokenCommand::Account { .. }
            | tokens::TokenCommand::ReceiveAddress { .. }
            | tokens::TokenCommand::Claim { .. }
            | tokens::TokenCommand::Send { .. }
            | tokens::TokenCommand::Receive
            | tokens::TokenCommand::Create { .. }
            | tokens::TokenCommand::Mint { .. } => false,
        },
        Command::Nft(command) => match command {
            nft::NftCommand::List { .. } | nft::NftCommand::Info { .. } => true,
            nft::NftCommand::Init { .. }
            | nft::NftCommand::Send { .. }
            | nft::NftCommand::Burn { .. }
            | nft::NftCommand::Print { .. }
            | nft::NftCommand::Receive { .. }
            | nft::NftCommand::Create { .. } => false,
        },
        Command::Module(request) => match request {
            module::Request::Accounts
            | module::Request::Estimate
            | module::Request::AccountList { .. }
            | module::Request::Fee
            | module::Request::AppSecret
            | module::Request::AccountScheme
            | module::Request::PrivateCall(module::CallRequest::Plan)
            | module::Request::PublicCall(module::PublicCallRequest::Plan)
            | module::Request::Token(
                tokens::TokenRequest::Holdings { .. } | tokens::TokenRequest::Pending | tokens::TokenRequest::Info { .. },
            )
            | module::Request::Nft(nft::NftRequest::Holdings | nft::NftRequest::Info { .. } | nft::NftRequest::Plan) => true,
            module::Request::Keys { .. }
            | module::Request::Send
            | module::Request::Restore { .. }
            | module::Request::Token(tokens::TokenRequest::Send | tokens::TokenRequest::Receive)
            | module::Request::AccountNew { .. }
            | module::Request::AccountLabel { .. }
            | module::Request::AccountUse { .. }
            | module::Request::AccountImport
            | module::Request::PrivateCall(module::CallRequest::Send { .. })
            | module::Request::PublicCall(module::PublicCallRequest::Sign { .. } | module::PublicCallRequest::Cosign)
            // Keeps the list it downloads.
            | module::Request::LengthProof { .. } => false,
        },
        Command::Setup { .. }
        | Command::Register { .. }
        | Command::Renew { .. }
        | Command::Configure { .. }
        | Command::SetPrice { .. }
        | Command::SetPremium { .. }
        | Command::SetTreasury { .. }
        | Command::Subname(
            v8::SubnameCommand::Create { .. }
            | v8::SubnameCommand::Revoke { .. }
            | v8::SubnameCommand::Sale { .. }
            | v8::SubnameCommand::Buy { .. },
        )
        | Command::List { .. }
        | Command::Cancel { .. }
        | Command::Buy { .. }
        | Command::ShieldDeed { .. }
        | Command::UnshieldDeed { .. }
        | Command::RefreshDeed { .. }
        | Command::Claim { .. }
        | Command::SetAccount { .. }
        | Command::ClearAccount { .. }
        | Command::ReceivePrivately { .. }
        | Command::Repair { .. }
        | Command::SetLogosAccount { .. }
        | Command::Profile { .. }
        | Command::Forward { .. }
        | Command::SetText { .. }
        | Command::Release { .. }
        | Command::Transfer { .. }
        | Command::Open { .. }
        | Command::SetPage { .. }
        | Command::ClearPage { .. }
        | Command::Pay { .. }
        | Command::Chain(_)
        | Command::Zone(_)
        | Command::Chunk(_)
        | Command::Wallet { .. }
        | Command::Man { .. }
        | Command::Post { .. }
        | Command::Anon { .. }
        | Command::MakePublic { .. }
        | Command::Hide { .. }
        | Command::Like { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::*;

    fn reads(line: &str) -> bool {
        only_reads(&crate::Cli::try_parse_from(std::iter::once("names").chain(line.split(' '))).unwrap_or_else(|why| panic!("{line}: {why}")).command)
    }

    /// The runs that were left behind on 1 January 2027, and the other reads the module waits for.
    #[test]
    fn the_modules_reads_may_end_with_it() {
        for line in [
            "balance",
            "balance --no-public",
            "token list --json",
            "nft list",
            "mine",
            "receive --list",
            "prover-status",
            "module accounts",
            "module account-list",
            "module estimate",
            "module fee",
            "module private-call plan",
            "module public-call plan",
            "module token holdings",
            "module nft plan",
        ] {
            assert!(reads(line), "{line}");
        }
    }

    #[test]
    fn whatever_sends_or_saves_runs_to_its_end() {
        for line in [
            "module send",
            "module restore",
            "module account-new private",
            "module account-import",
            "module keys auto",
            "module private-call send --input=x",
            "module public-call cosign",
            "module token send",
            "mine --discover",
            "mine --add alice",
            "receive",
            "register alice",
            "register alice --wait",
            "setup",
            "wallet auth-transfer send",
            "token receive",
        ] {
            assert!(!reads(line), "{line}");
        }
    }
}
