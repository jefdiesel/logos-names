//! What a run does when the Basecamp module that started it is gone (cli/src/parent.rs), with the
//! real binary, a stand-in for the module's process, and a sequencer that never answers.
#![cfg(unix)]

use std::io::BufRead as _;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A sequencer that takes every connection and never answers: its address.
fn silent_sequencer() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            held.push(stream);
        }
    });
    url
}

/// Starts `names <args>` from a shell standing in for the module's process, which names itself as
/// the parent when `named`: the shell, and the id of the run.
fn start(label: &str, args: &[&str], named: bool) -> (Child, libc::pid_t) {
    let home = std::env::temp_dir().join(format!("names-parent-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let tie = if named { "LOGOS_NAMES_PARENT=$$; export LOGOS_NAMES_PARENT; " } else { "" };
    let mut shell = Command::new("/bin/sh")
        .args(["-c", &format!("{tie}\"$@\" >/dev/null 2>&1 & echo $!; wait"), "sh", env!("CARGO_BIN_EXE_names")])
        .arg(format!("--rpc={}", silent_sequencer()))
        .args(args)
        .env("HOME", &home)
        .env("LEE_WALLET_HOME_DIR", home.join("wallet"))
        .env_remove("LOGOS_NAMES_PARENT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(shell.stdout.take().unwrap()).read_line(&mut line).unwrap();
    (shell, line.trim().parse().unwrap())
}

fn runs(pid: libc::pid_t) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Whether the run still goes `after` its parent was ended the hard way; it is ended then.
fn outlives(label: &str, args: &[&str], named: bool, after: Duration) -> bool {
    let (mut shell, pid) = start(label, args, named);
    std::thread::sleep(Duration::from_millis(700));
    assert!(runs(pid), "{label}: the run ended by itself before its parent did");
    shell.kill().unwrap();
    shell.wait().unwrap();
    let ended = Instant::now();
    while runs(pid) && ended.elapsed() < after {
        std::thread::sleep(Duration::from_millis(50));
    }
    let still = runs(pid);
    if still {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    still
}

const HASH: &str = "abababababababababababababababababababababababababababababababab";

#[test]
fn a_read_ends_with_the_process_that_waits_for_it() {
    assert!(!outlives("read", &["receipt", HASH], true, Duration::from_secs(3)));
}

#[test]
fn a_run_that_changes_something_is_not_cut_off() {
    assert!(outlives("setup", &["setup", "--shield=0"], true, Duration::from_secs(3)));
}

/// `names` in a terminal, or started by anything else: as before.
#[test]
fn without_a_named_parent_nothing_is_watched() {
    assert!(outlives("unnamed", &["receipt", HASH], false, Duration::from_secs(3)));
}

/// `names zone`, which prints without a wallet or a network, tied to this test's own process.
fn zones(label: &str, out: Stdio, err: Stdio, args: &[&str]) -> Child {
    let home = std::env::temp_dir().join(format!("names-parent-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    Command::new(env!("CARGO_BIN_EXE_names"))
        .args(args)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("LEE_WALLET_HOME_DIR", home.join("wallet"))
        .env("LOGOS_NAMES_PARENT", std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .unwrap()
}

/// A pipe nobody reads any more.
fn closed() -> Stdio {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    writer.into()
}

/// The gap between the module's end and the moment the watch sees it (2 January 2027): a line
/// printed then goes nowhere, and the run carries on.
#[test]
fn a_line_nobody_reads_does_not_end_a_run() {
    for _ in 0..20 {
        assert_eq!(zones("unread", closed(), closed(), &["zone", "list"]).wait().unwrap().code(), Some(0));
        // An error's text goes to standard error: the exit status is the error's own, not a panic's.
        assert_eq!(zones("unread", closed(), closed(), &["zone", "use", "no-such-zone"]).wait().unwrap().code(), Some(1));
    }
}

/// What a run prints arrives whole, to its last line, however it ends.
#[test]
fn all_of_the_output_arrives() {
    for _ in 0..20 {
        let out = zones("whole", Stdio::piped(), Stdio::piped(), &["zone", "list"]).wait_with_output().unwrap();
        assert!(out.status.success() && out.stdout.ends_with(b"\n") && !out.stdout.is_empty(), "{out:?}");
        let out = zones("whole", Stdio::piped(), Stdio::piped(), &["zone", "use", "no-such-zone"]).wait_with_output().unwrap();
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("no-such-zone"), "{out:?}");
    }
}
