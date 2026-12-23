//! Where this `names` runs programs and makes proofs, settled once as it starts.
//!
//! Before a call is sent, its programs run here (a public call is tried first; a private one
//! is proven). RISC Zero does both either inside this process (a build with the `local-prove`
//! feature) or in its `r0vm`. Left to itself, risc0 looks for an `r0vm` only when the first
//! program runs, falls back from a `RISC0_SERVER_PATH` that names no file to whatever else it
//! finds, and then fails with a bare "No such file or directory", or panics when
//! `RISC0_PROVER=local` asks a build that can't prove in-process. So it is decided here
//! instead, once: the `r0vm` found is handed to risc0 as `RISC0_SERVER_PATH`, which it then
//! uses and nothing else, and every call that would run a program asks first and is refused
//! in plain words, before anything is sent, when there is nothing to run it with.
//!
//! The shared prover (Names 0.24.4): RISC Zero's `r0vm` is the same file for every Logos app,
//! so it lives once per version in `~/.config/logos-prover/risc0-<version>/r0vm`, which Names
//! Wallet's proving tool card and Logos Pioneers fill. It is looked for first, after
//! `RISC0_SERVER_PATH`; Names' own folder (`~/.config/logos-names/bin`) still counts.

use std::path::PathBuf;
use std::sync::OnceLock;

/// What runs a program or makes a proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Engine {
    /// Inside this process (`local-prove`).
    InProcess,
    /// The `r0vm` at this path.
    External(PathBuf),
}

/// The shared prover folder under the home folder: one `risc0-<version>/r0vm` per version.
pub const SHARED_PROVER_DIR: &str = ".config/logos-prover";
/// Names Wallet's own folder, where older installs put `r0vm` beside the names tool.
pub const NAMES_BIN_DIR: &str = ".config/logos-names/bin";

/// Where an `r0vm` can be, in the order it is looked for.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// `RISC0_SERVER_PATH`, if set.
    pub server_path: Option<PathBuf>,
    /// The shared prover folder's copies for this risc0 series, best first ([`shared`]).
    pub shared: Vec<PathBuf>,
    /// Beside the `names` executable, where the installer puts the one it ships.
    pub beside: Option<PathBuf>,
    /// Names Wallet's own folder (`~/.config/logos-names/bin/r0vm`), when names runs from elsewhere.
    pub names_folder: Option<PathBuf>,
    /// The copies rzup installed for this risc0 version (`~/.risc0`).
    pub installed: Vec<PathBuf>,
    /// The first `r0vm` on `PATH`.
    pub on_path: Option<PathBuf>,
}

impl Places {
    /// The first of them that is a file.
    fn r0vm(&self) -> Option<PathBuf> {
        // Only an r0vm of the same series as this build's risc0-zkvm can run its programs: an older one
        // (e.g. 3.0.5 beside a 3.1 build) fails every call with "not compatible", so it counts as missing.
        let is_file = |path: &&PathBuf| path.is_file() && r0vm_matches(path);
        self.server_path
            .iter()
            .chain(&self.shared)
            .chain(&self.beside)
            .chain(&self.names_folder)
            .chain(&self.installed)
            .chain(&self.on_path)
            .find(is_file)
            .cloned()
    }

    /// Where it was looked for, in words.
    fn searched(&self) -> String {
        let mut places = Vec::new();
        if let Some(path) = &self.server_path {
            places.push(format!("in RISC0_SERVER_PATH ({})", path.display()));
        }
        places.push("in ~/.config/logos-prover".to_owned());
        match self.beside.as_ref().and_then(|path| path.parent()) {
            Some(dir) => places.push(format!("beside names in {}", dir.display())),
            None => places.push("beside names".to_owned()),
        }
        places.push("in ~/.risc0".to_owned());
        places.push("on PATH".to_owned());
        let last = places.pop().unwrap_or_default();
        if places.is_empty() { last } else { format!("{} or {last}", places.join(", ")) }
    }
}

/// What runs programs (`job` "executor", read from `RISC0_EXECUTOR`) or makes proofs
/// (`job` "prover", from `RISC0_PROVER`), as risc0 will choose it given `asked` and whether
/// this build proves in-process; `Err` says in words why there is nothing to do it with.
pub fn settle(job: &str, asked: Option<&str>, in_process_built: bool, places: &Places) -> Result<Engine, String> {
    let variable = if job == "prover" { "RISC0_PROVER" } else { "RISC0_EXECUTOR" };
    let asked = asked.map(|value| value.trim().to_ascii_lowercase()).filter(|value| !value.is_empty());
    let external = || {
        places.r0vm().map(Engine::External).ok_or_else(|| {
            format!(
                "no r0vm was found {}. Set up the proving tool in Names Wallet (it puts RISC Zero's prover in ~/.config/logos-prover), or set RISC0_SERVER_PATH to an r0vm, then try again",
                places.searched()
            )
        })
    };
    match asked.as_deref() {
        None if in_process_built => Ok(Engine::InProcess),
        None | Some("ipc" | "actor") => external(),
        Some("local") if in_process_built => Ok(Engine::InProcess),
        Some("local") => Err(format!(
            "{variable}=local asks for it inside names, and this names was built without that (the local-prove feature). Unset {variable} to use r0vm, then try again"
        )),
        Some(other) => Err(format!("{variable}={other} isn't one names can use. Unset it, or set it to local or ipc, then try again")),
    }
}

/// What was settled as `names` started (`start`).
struct Settled {
    executor: Result<Engine, String>,
    prover: Result<Engine, String>,
    /// Built without in-process proving, no r0vm anywhere and nothing asked for in the
    /// environment: the bundled LEZ 0.4 tool on a computer without RISC Zero. It sends public
    /// calls unchecked (`can_run`) and refuses proofs in one sentence (`to_prove`).
    bare: bool,
}

/// What a bare build says to a proof (see [`Settled::bare`]).
pub const NO_PROOFS: &str = "This build of the LEZ 0.4 names tool can't make proofs. Nothing was sent.";

static SETTLED: OnceLock<Settled> = OnceLock::new();

/// The `r0vm` files rzup keeps for this risc0 version, as risc0 itself would find them.
fn installed() -> Vec<PathBuf> {
    // rzup makes its folder when it starts: with none there, there is nothing it installed.
    let home = std::env::var_os("RISC0_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".risc0")));
    if !home.is_some_and(|home| home.is_dir()) {
        return Vec::new();
    }
    let Ok(version) = risc0_zkvm::get_version() else {
        return Vec::new();
    };
    let Ok(rzup) = rzup::Rzup::new() else {
        return Vec::new();
    };
    // As risc0 looks: this version, then the same with the patch level dropped.
    let loose = format!("{}.{}.0", version.major, version.minor).parse().ok();
    [Some(version), loose]
        .into_iter()
        .flatten()
        .filter_map(|version| rzup.get_version_dir(&rzup::Component::R0Vm, &version).ok())
        .map(|dir| dir.join("r0vm"))
        .collect()
}

/// The shared folder's `r0vm` files a build of risc0 `major.minor.patch` can use, best first:
/// `risc0-<major>.<minor>.<patch>` itself, then any other `risc0-<major>.<minor>.*` folder, newest
/// patch first (an r0vm of the same series runs this build's programs). Each is still asked its
/// version before use ([`r0vm_matches`]).
pub fn shared(home: &std::path::Path, major: u64, minor: u64, patch: u64) -> Vec<PathBuf> {
    let root = home.join(SHARED_PROVER_DIR);
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let mut parts = name.strip_prefix("risc0-")?.split('.');
            let (ma, mi, pa) = (parts.next()?.parse::<u64>().ok()?, parts.next()?.parse::<u64>().ok()?, parts.next()?.parse::<u64>().ok()?);
            if parts.next().is_some() || (ma, mi) != (major, minor) || pa == patch {
                return None;
            }
            Some((pa, entry.path().join("r0vm")))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    std::iter::once(root.join(format!("risc0-{major}.{minor}.{patch}")).join("r0vm")).chain(found.into_iter().map(|(_, path)| path)).collect()
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

fn on_path() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join("r0vm")).find(|path| path.is_file())
}

fn env_text(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// Settles both, and hands the `r0vm` found to risc0. Called first thing in `main`, before any
/// other thread starts (it sets an environment variable).
pub fn start() {
    let home = home();
    let places = Places {
        server_path: std::env::var_os("RISC0_SERVER_PATH").map(PathBuf::from),
        shared: match (&home, risc0_zkvm::get_version()) {
            (Some(home), Ok(v)) => shared(home, v.major, v.minor, v.patch),
            _ => Vec::new(),
        },
        beside: std::env::current_exe()
            .ok()
            .and_then(|exe| exe.canonicalize().ok())
            .and_then(|exe| Some(exe.parent()?.join("r0vm"))),
        names_folder: home.as_ref().map(|home| home.join(NAMES_BIN_DIR).join("r0vm")),
        installed: installed(),
        on_path: on_path(),
    };
    let built = cfg!(feature = "local-prove");
    let asked = env_text("RISC0_EXECUTOR").is_some() || env_text("RISC0_PROVER").is_some();
    let settled = Settled {
        executor: settle("executor", env_text("RISC0_EXECUTOR").as_deref(), built, &places),
        prover: settle("prover", env_text("RISC0_PROVER").as_deref(), built, &places),
        bare: !built && !asked && places.r0vm().is_none(),
    };
    // risc0 is handed the r0vm found, so it uses that one. When none was found here, risc0's
    // own search (the same places) finds none either; every call that would run a program is
    // refused before that, by `to_run` or `to_prove`.
    let r0vm = [&settled.executor, &settled.prover].into_iter().find_map(|engine| match engine {
        Ok(Engine::External(path)) => Some(path.clone()),
        _ => None,
    });
    if let Some(path) = r0vm {
        // SAFETY: called first thing in main, before any other thread starts.
        unsafe { std::env::set_var("RISC0_SERVER_PATH", path) };
    }
    let _ = SETTLED.set(settled);
}

fn refusal(what: &str, reason: &str) -> anyhow::Error {
    anyhow::anyhow!("names can't {what} on this computer: {reason}. Nothing was sent.")
}

/// Before a call's programs are tried here (a public call, before it is sent).
pub fn to_run() -> anyhow::Result<()> {
    match SETTLED.get() {
        Some(settled) if settled.bare => {
            Err(anyhow::anyhow!("names can't check this call on this computer (this build of the LEZ 0.4 names tool can't run programs here). Nothing was sent."))
        }
        Some(Settled { executor: Err(reason), .. }) => Err(refusal("run the program this call needs", reason)),
        _ => Ok(()),
    }
}

/// Before the first proof of a private change, and before any step of a job that has one.
pub fn to_prove() -> anyhow::Result<()> {
    match SETTLED.get() {
        Some(settled) if settled.bare => Err(anyhow::anyhow!(NO_PROOFS)),
        Some(Settled { prover: Err(reason), .. }) => Err(refusal("make the proof a private change needs", reason)),
        _ => Ok(()),
    }
}

/// Whether a public call can be tried here before it is sent (`simulate`): false only for a
/// bare build (see [`Settled::bare`]), which sends a registry call with its measured cap.
pub fn can_run() -> bool {
    !SETTLED.get().is_some_and(|settled| settled.bare)
}

/// Whether a private change can be proved here (the proof engine settled at start).
pub fn can_prove() -> bool {
    // Not settled yet (tests, library use): assumed able, as before this was asked.
    !SETTLED.get().is_some_and(|settled| settled.prover.is_err() || settled.bare)
}

/// `names prover-status`: what this build can do on this computer, as JSON (`run`: public
/// calls are tried first; `prove`: private changes can be proved; `token_report`: a trial run
/// (`names module estimate`) says what a call moves in the network's token program, Names 0.21,
/// so the Basecamp module takes this tool as its proving tool, and offers the download again
/// for an older one that can prove without it).
pub fn status() -> serde_json::Value {
    let settled = SETTLED.get();
    serde_json::json!({
        "run": settled.is_some_and(|settled| settled.executor.is_ok()),
        "prove": settled.is_some_and(|settled| settled.prover.is_ok()),
        "bare": settled.is_some_and(|settled| settled.bare),
        "token_report": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn dir(tag: &str) -> crate::test_support::TempDir {
        crate::test_support::TempDir::new(&format!("prover-{tag}"))
    }

    /// A stand-in r0vm that reports this build's own risc0 version (so it counts as usable).
    fn file(dir: &Path, name: &str) -> PathBuf {
        let v = risc0_zkvm::get_version().unwrap();
        fake_r0vm(dir, name, &format!("{}.{}.0", v.major, v.minor))
    }

    fn fake_r0vm(dir: &Path, name: &str, version: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\necho risc0-r0vm {version}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn an_r0vm_of_another_version_counts_as_missing() {
        let place = dir("old-r0vm");
        let old = fake_r0vm(&place, "r0vm", "3.0.5");
        let good = file(&place, "installed-r0vm");
        let places = Places { beside: Some(old), installed: vec![good.clone()], ..Places::default() };
        assert_eq!(settle("executor", None, false, &places), Ok(Engine::External(good)));
    }

    #[test]
    fn a_plain_build_with_no_r0vm_anywhere_is_refused_in_words() {
        let empty = dir("none");
        let places = Places {
            server_path: None,
            shared: vec![empty.join("shared/risc0-3.1.0/r0vm")],
            beside: Some(empty.join("r0vm")),
            names_folder: None,
            installed: vec![empty.join("v3.1.0/r0vm")],
            on_path: None,
        };
        let reason = settle("prover", None, false, &places).unwrap_err();
        assert_eq!(
            reason,
            format!(
                "no r0vm was found in ~/.config/logos-prover, beside names in {}, in ~/.risc0 or on PATH. Set up the proving tool in Names Wallet (it puts RISC Zero's prover in ~/.config/logos-prover), or set RISC0_SERVER_PATH to an r0vm, then try again",
                empty.display()
            )
        );
        assert!(settle("executor", None, false, &places).is_err());
        let said = refusal("make the proof a private change needs", &reason).to_string();
        assert!(said.starts_with("names can't make the proof a private change needs on this computer: no r0vm was found"), "{said}");
        assert!(said.ends_with("then try again. Nothing was sent."), "{said}");
    }

    #[test]
    fn a_server_path_that_names_no_file_is_not_a_prover_and_nothing_else_is_guessed() {
        // The 2026-11-09 slip: RISC0_SERVER_PATH=/nonexistent/r0vm was believed to leave no
        // prover, and risc0 fell back to ~/.risc0. Here it is looked past only to the places
        // listed, and when none holds a file there is no prover.
        let empty = dir("server");
        let places = Places { server_path: Some(PathBuf::from("/nonexistent/r0vm")), beside: Some(empty.join("r0vm")), ..Places::default() };
        let reason = settle("prover", Some("ipc"), false, &places).unwrap_err();
        assert!(reason.starts_with("no r0vm was found in RISC0_SERVER_PATH (/nonexistent/r0vm), in ~/.config/logos-prover, beside names in "), "{reason}");
    }

    #[test]
    fn the_first_r0vm_found_is_the_one_used() {
        let place = dir("found");
        let beside = file(&place, "r0vm");
        let installed = file(&place, "installed-r0vm");
        let places = Places { server_path: Some(place.join("missing")), beside: Some(beside.clone()), installed: vec![installed.clone()], ..Places::default() };
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(beside)));
        let places = Places { beside: Some(place.join("absent")), installed: vec![installed.clone()], ..Places::default() };
        assert_eq!(settle("executor", None, false, &places), Ok(Engine::External(installed)));
    }

    #[test]
    fn a_local_prove_build_proves_in_process_without_any_r0vm() {
        let places = Places::default();
        assert_eq!(settle("prover", None, true, &places), Ok(Engine::InProcess));
        assert_eq!(settle("prover", Some("LOCAL"), true, &places), Ok(Engine::InProcess));
        assert_eq!(settle("executor", Some(""), true, &places), Ok(Engine::InProcess));
        // Asking it for r0vm still needs one.
        assert!(settle("prover", Some("ipc"), true, &places).unwrap_err().starts_with("no r0vm was found"));
    }

    /// Names 0.24.4: the shared prover folder comes first (after RISC0_SERVER_PATH), then the copy
    /// beside names, then Names' own folder, then ~/.risc0.
    #[test]
    fn the_shared_prover_folder_is_looked_in_first() {
        let place = dir("shared-first");
        let shared_dir = place.join("home/.config/logos-prover/risc0-3.1.0");
        std::fs::create_dir_all(&shared_dir).unwrap();
        let shared_r0vm = file(&shared_dir, "r0vm");
        let beside = file(&place, "r0vm");
        let names_dir = place.join("home/.config/logos-names/bin");
        std::fs::create_dir_all(&names_dir).unwrap();
        let names_r0vm = file(&names_dir, "r0vm");
        let installed = file(&place, "installed-r0vm");
        let places = Places {
            server_path: None,
            shared: vec![shared_r0vm.clone()],
            beside: Some(beside.clone()),
            names_folder: Some(names_r0vm.clone()),
            installed: vec![installed.clone()],
            on_path: None,
        };
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(shared_r0vm.clone())));
        // Without the shared copy: beside names, then Names' own folder, then ~/.risc0.
        std::fs::remove_file(&shared_r0vm).unwrap();
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(beside.clone())));
        std::fs::remove_file(&beside).unwrap();
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(names_r0vm.clone())));
        std::fs::remove_file(&names_r0vm).unwrap();
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(installed)));
        // RISC0_SERVER_PATH, when it names a usable r0vm, still wins over everything.
        let server = file(&place, "server-r0vm");
        let places = Places { server_path: Some(server.clone()), shared: vec![file(&shared_dir, "r0vm")], ..Places::default() };
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(server)));
    }

    /// A shared copy of another series (3.0.5 in a risc0-3.0.5 folder, or a wrong file in this
    /// version's folder) counts as missing; the next place is used.
    #[test]
    fn a_wrong_version_in_the_shared_folder_counts_as_missing() {
        let place = dir("shared-wrong");
        let shared_dir = place.join("risc0-3.1.0");
        std::fs::create_dir_all(&shared_dir).unwrap();
        let wrong = fake_r0vm(&shared_dir, "r0vm", "3.0.5");
        let beside = file(&place, "r0vm");
        let places = Places { shared: vec![wrong], beside: Some(beside.clone()), ..Places::default() };
        assert_eq!(settle("prover", None, false, &places), Ok(Engine::External(beside)));
    }

    /// `shared` lists this version's folder first, then other patch levels of the same series
    /// (newest first), and never another series' folder.
    #[test]
    fn shared_lists_this_version_then_the_same_series() {
        let home = dir("shared-list");
        let root = home.join(SHARED_PROVER_DIR);
        for name in ["risc0-3.1.0", "risc0-3.1.2", "risc0-3.1.1", "risc0-3.0.5", "risc0-4.1.0", "risc0-3.1", "other"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let got = shared(&home, 3, 1, 0);
        let want: Vec<PathBuf> = ["risc0-3.1.0", "risc0-3.1.2", "risc0-3.1.1"].iter().map(|name| root.join(name).join("r0vm")).collect();
        assert_eq!(got, want);
        // With no folder at all, only this version's (absent) path, which counts as missing.
        let empty = dir("shared-none");
        assert_eq!(shared(&empty, 3, 1, 0), vec![empty.join(SHARED_PROVER_DIR).join("risc0-3.1.0/r0vm")]);
    }

    #[test]
    fn asking_a_plain_build_to_prove_in_process_is_refused_not_a_panic() {
        let place = dir("local");
        let places = Places { beside: Some(file(&place, "r0vm")), ..Places::default() };
        let reason = settle("prover", Some("local"), false, &places).unwrap_err();
        assert_eq!(
            reason,
            "RISC0_PROVER=local asks for it inside names, and this names was built without that (the local-prove feature). Unset RISC0_PROVER to use r0vm, then try again"
        );
        // The same build still runs public calls with the r0vm beside it.
        assert!(settle("executor", None, false, &places).is_ok());
        assert_eq!(
            settle("prover", Some("bonsai"), false, &places).unwrap_err(),
            "RISC0_PROVER=bonsai isn't one names can use. Unset it, or set it to local or ipc, then try again"
        );
    }
}

/// Whether the r0vm at `path` reports the same major.minor version as this build's risc0-zkvm
/// (`risc0-r0vm 3.0.5` beside 3.1.x: no). Asked once per path.
fn r0vm_matches(path: &std::path::Path) -> bool {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, bool>>> = std::sync::OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some(known) = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(path) {
        return *known;
    }
    let ours = risc0_zkvm::get_version().ok().map(|v| (v.major, v.minor));
    let theirs = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()
        .and_then(|out| r0vm_series(&String::from_utf8_lossy(&out.stdout)));
    let ok = match (ours, theirs) {
        (Some(a), Some(b)) => a == b,
        (None, _) => true,
        (Some(_), None) => false,
    };
    seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(path.to_path_buf(), ok);
    ok
}

/// `risc0-r0vm 3.0.5` -> (3, 0).
fn r0vm_series(text: &str) -> Option<(u64, u64)> {
    let version = text.split_whitespace().find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let mut parts = version.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

#[cfg(test)]
mod r0vm_version_tests {
    #[test]
    fn reads_the_series() {
        assert_eq!(super::r0vm_series("risc0-r0vm 3.0.5\n"), Some((3, 0)));
        assert_eq!(super::r0vm_series("risc0-r0vm 3.1.0"), Some((3, 1)));
        assert_eq!(super::r0vm_series("garbage"), None);
    }
}

#[cfg(test)]
mod status_tests {
    /// Names 0.21 round 6 (R6-1): `prover-status` says this tool's trial reports token changes, so
    /// the Basecamp module tells it from names-0.20.3's proving tool, which can prove without it.
    #[test]
    fn prover_status_says_it_reports_token_changes() {
        let status = super::status();
        assert_eq!(status["token_report"], true, "{status}");
        assert!(status["bare"].is_boolean(), "{status}");
    }
}
