//! RISC Zero's prover (`r0vm`), shared by every Logos app (Names 0.24.4).
//!
//! `r0vm` is the same file for every app on LEZ, so it lives once per version in
//! `~/.config/logos-prover/risc0-<version>/r0vm`: Names Wallet's proving tool card and Logos
//! Pioneers both fill it, and the names tool looks there first (`cli/src/prover.rs`). Before
//! 0.24.4 the card downloaded a whole second names tool built to prove in-process (78 MB, from
//! names-0.21.0) into `~/.config/logos-names/bin/names-lez04`; now the bundled names tool proves
//! with the shared `r0vm`, and the card fills the shared folder:
//!
//! - it keeps a good copy already there (and never replaces a link there: on the Mac mini that
//!   link is the r0vm guard wrapper);
//! - else links to an existing good link (Names' own folder or Pioneers' copy; never to
//!   `r0vm.real`), or copies an existing good file;
//! - else downloads RISC Zero's own release archive (SHA-256 pinned per platform in ONE place,
//!   `prover_tool.json`), takes `r0vm` out of it, checks its version and renames it into place.
//!
//! Every write is a new file in the shared folder, renamed over in one step, so two apps
//! installing at once never leave half a file.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The ONE place holding per-platform download URL and SHA-256 for RISC Zero's prover archive.
pub const PROVER_TOOL_JSON: &str = include_str!("prover_tool.json");

/// Plain one-line reason shown on the approval sheet when the installed tool cannot prove.
pub const PROVER_REASON: &str =
    "Private claims are proven on this computer; Names needs RISC Zero's prover for that, a one-time download that other Logos apps share.";

/// The shared prover folder under the home folder: one `risc0-<version>/r0vm` per version.
pub const SHARED_PROVER_DIR: &str = ".config/logos-prover";

/// The prover's file name, in the archive and in the shared folder.
pub const R0VM_FILE: &str = "r0vm";

/// The r0vm version when `prover_tool.json` names none.
const DEFAULT_R0VM_VERSION: &str = "3.1.0";

/// Maximum accepted download size (512 MB) to bound disk/memory against misconfiguration.
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// How often progress lines are appended to the job log (every 1 MB).
const PROGRESS_STEP_BYTES: u64 = 1_000_000;

/// Download timeout (20 minutes for a ~50 MB archive on a slow link).
const DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// Thread cap for local proving (`RAYON_NUM_THREADS`): half the machine's logical cores, at least 1.
pub fn proving_threads() -> usize {
    proving_threads_for(std::thread::available_parallelism().map(std::num::NonZeroUsize::get).unwrap_or(1))
}

/// Pure helper for [`proving_threads`].
pub fn proving_threads_for(cores: usize) -> usize {
    (cores / 2).max(1)
}

/// Platform key in `prover_tool.json` for this computer, or `None` if unsupported.
pub fn host_platform() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-arm64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else {
        None
    }
}

/// A resolved per-platform download entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProverSpec {
    pub platform: String,
    pub url: String,
    pub sha256: String,
    pub approx_mb: u64,
    /// The `r0vm` version the archive holds (`risc0-r0vm 3.1.0`), and the shared folder's name.
    pub r0vm_version: String,
}

fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Parses `json` (the shape of `prover_tool.json`) and returns the entry for `platform`.
/// Refuses unfilled `@PROVER_...@` placeholders, non-HTTPS URLs (outside tests), and bad hashes.
pub fn spec_from_json(json: &str, platform: &str) -> Result<ProverSpec, String> {
    let doc: Value = serde_json::from_str(json).map_err(|e| format!("prover_tool.json is not valid JSON: {e}"))?;
    let entry = doc["platforms"]
        .get(platform)
        .filter(|v| v.is_object())
        .ok_or_else(|| format!("there is no download of RISC Zero's prover for {platform}"))?;
    let url = entry["url"].as_str().unwrap_or_default().trim().to_owned();
    let sha256 = entry["sha256"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
    let approx_mb = entry["approx_mb"].as_u64().unwrap_or(60);
    let r0vm_version = doc["r0vm_version"].as_str().unwrap_or(DEFAULT_R0VM_VERSION).trim().to_owned();
    if url.is_empty() || url.contains("@PROVER_URL_") || sha256.is_empty() || sha256.contains("@prover_sha256_") {
        return Err(format!(
            "this build has no proving tool download configured for {platform} yet; install a release build of Names or set a proving tool in Settings"
        ));
    }
    let url_ok = url.starts_with("https://")
        || (cfg!(test) && (url.starts_with("http://127.0.0.1") || url.starts_with("file://")));
    if !url_ok {
        return Err("the proving tool download URL must use https://".to_owned());
    }
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the proving tool's expected SHA-256 must be 64 hex digits".to_owned());
    }
    if !is_version(&r0vm_version) {
        return Err(format!("prover_tool.json names r0vm version \"{r0vm_version}\", which isn't one"));
    }
    Ok(ProverSpec { platform: platform.to_owned(), url, sha256, approx_mb, r0vm_version })
}

/// The entry in `prover_tool.json` for this computer.
pub fn host_spec() -> Result<ProverSpec, String> {
    let platform = host_platform().ok_or_else(|| {
        "RISC Zero's prover is published for Apple silicon Macs and Linux x86_64 only; set a tool path in Settings on this computer".to_owned()
    })?;
    spec_from_json(PROVER_TOOL_JSON, platform)
}

/// `<home>/.config/logos-prover/risc0-<version>`: the shared folder for this version.
pub fn shared_prover_dir(home: &Path, version: &str) -> PathBuf {
    home.join(SHARED_PROVER_DIR).join(format!("risc0-{version}"))
}

/// `<home>/.config/logos-prover/risc0-<version>/r0vm`.
pub fn shared_r0vm(home: &Path, version: &str) -> PathBuf {
    shared_prover_dir(home, version).join(R0VM_FILE)
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// `risc0-r0vm 3.1.0` -> `3.1.0`.
fn version_in(text: &str) -> Option<String> {
    text.split_whitespace().find(|word| is_version(word)).map(str::to_owned)
}

/// The version the `r0vm` at `path` reports (`--version`), if it runs.
pub fn r0vm_version_of(path: &Path) -> Option<String> {
    if !is_executable(path) {
        return None;
    }
    let out = std::process::Command::new(path)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    version_in(&String::from_utf8_lossy(&out.stdout))
}

/// Whether the `r0vm` at `path` runs and says it is exactly `version`. Any other version, or no
/// answer, counts as missing.
pub fn is_r0vm(path: &Path, version: &str) -> bool {
    r0vm_version_of(path).is_some_and(|found| found == version)
}

/// The `r0vm` copies Logos Pioneers (before its 0.7.0) put in Basecamp's data folder, one per
/// instance: `<Basecamp data>/module_data/logos_pioneers_core/<instance>/bin/r0vm`, on a Mac under
/// `~/Library/Application Support/Logos/LogosBasecamp`, on Linux under
/// `$XDG_DATA_HOME` (or `~/.local/share`)`/Logos/LogosBasecamp`.
pub fn pioneers_r0vm_copies(home: &Path) -> Vec<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    let roots = [home.join("Library/Application Support/Logos/LogosBasecamp"), data_home.join("Logos/LogosBasecamp")];
    let mut found: Vec<PathBuf> = roots
        .iter()
        .flat_map(|root| std::fs::read_dir(root.join("module_data/logos_pioneers_core")).into_iter().flatten().flatten())
        .map(|entry| entry.path().join("bin").join(R0VM_FILE))
        .filter(|path| std::fs::symlink_metadata(path).is_ok())
        .collect();
    found.sort();
    found
}

/// How the shared folder got its `r0vm` (see [`adopt_shared_r0vm`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedProver {
    /// The shared folder already had the right version.
    Kept,
    /// The shared entry is now a link to this existing good link's target (the Mini's guard).
    Linked(PathBuf),
    /// The shared entry is now a copy of this existing good file (for example Names' own).
    Copied(PathBuf),
    /// Nothing usable on this computer: download RISC Zero's archive into the shared folder.
    NeedsDownload,
}

/// A new, unused name in `dir` for a file on its way into place.
fn unique_temp(dir: &Path, what: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    dir.join(format!(".{what}.{}.{nanos}.{}.part", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

fn is_r0vm_real(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()) == Some("r0vm.real")
}

/// Takes away the quarantine flag macOS puts on downloaded programs (harmless elsewhere).
fn unquarantine(path: &Path) {
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("/usr/bin/xattr")
            .args(["-d", "com.apple.quarantine"])
            .arg(path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// Puts `part` (a new file or link in the shared folder) at the shared path in one step, unless
/// something good got there first (another app installing at the same time): then `part` is
/// removed and the one there is kept. Never replaces a link at the shared path.
fn put_in_place(part: &Path, shared: &Path, version: &str) -> Result<bool, String> {
    if let Ok(meta) = std::fs::symlink_metadata(shared) {
        if is_r0vm(shared, version) {
            let _ = std::fs::remove_file(part);
            return Ok(false);
        }
        if meta.file_type().is_symlink() {
            let _ = std::fs::remove_file(part);
            return Err(link_left(shared, version));
        }
    }
    std::fs::rename(part, shared).map_err(|e| {
        let _ = std::fs::remove_file(part);
        format!("couldn't put RISC Zero's prover in place: {e}")
    })?;
    Ok(true)
}

fn link_left(shared: &Path, version: &str) -> String {
    format!(
        "{} is a link that doesn't lead to r0vm {version}, so it was left as it is. Fix or remove that link, then set up the proving tool again.",
        shared.display()
    )
}

/// Fills the shared folder from what this computer already has, without downloading: keeps a
/// good shared `r0vm`; else links to the target of an existing good link among `candidates`
/// (checked first, so on the Mac mini the shared entry points at the r0vm guard wrapper; never
/// at `r0vm.real`); else copies an existing good file. [`SharedProver::NeedsDownload`] when
/// there is nothing to use. Never replaces or writes through a link already at the shared path.
pub fn adopt_shared_r0vm(home: &Path, version: &str, candidates: &[PathBuf]) -> Result<SharedProver, String> {
    let shared = shared_r0vm(home, version);
    if let Ok(meta) = std::fs::symlink_metadata(&shared) {
        if is_r0vm(&shared, version) {
            return Ok(SharedProver::Kept);
        }
        if meta.file_type().is_symlink() {
            return Err(link_left(&shared, version));
        }
    }
    let others: Vec<&PathBuf> = candidates.iter().filter(|path| **path != shared && is_r0vm(path, version)).collect();
    let dir = shared_prover_dir(home, version);

    // Links first: on the Mac mini every r0vm is a link to the guard wrapper.
    for cand in &others {
        let Ok(meta) = std::fs::symlink_metadata(cand) else { continue };
        if !meta.file_type().is_symlink() {
            continue;
        }
        let Ok(raw) = std::fs::read_link(cand) else { continue };
        let target = if raw.is_absolute() { raw } else { cand.parent().map_or(raw.clone(), |dir| dir.join(&raw)) };
        let resolved = cand.canonicalize().unwrap_or_else(|_| target.clone());
        if is_r0vm_real(&target) || is_r0vm_real(&resolved) {
            continue;
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        let part = unique_temp(&dir, "r0vm-link");
        std::os::unix::fs::symlink(&target, &part).map_err(|e| format!("couldn't link the shared prover: {e}"))?;
        if !is_r0vm(&part, version) {
            let _ = std::fs::remove_file(&part);
            continue;
        }
        return if put_in_place(&part, &shared, version)? { Ok(SharedProver::Linked(target)) } else { Ok(SharedProver::Kept) };
    }

    for cand in &others {
        let Ok(meta) = std::fs::symlink_metadata(cand) else { continue };
        if !meta.file_type().is_file() || is_r0vm_real(cand) {
            continue;
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        let part = unique_temp(&dir, "r0vm-copy");
        if let Err(e) = std::fs::read(cand).and_then(|bytes| write_executable_new(&part, &bytes)) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("couldn't copy {}: {e}", cand.display()));
        }
        if !is_r0vm(&part, version) {
            let _ = std::fs::remove_file(&part);
            continue;
        }
        return if put_in_place(&part, &shared, version)? { Ok(SharedProver::Copied((*cand).clone())) } else { Ok(SharedProver::Kept) };
    }
    Ok(SharedProver::NeedsDownload)
}

/// Writes `bytes` to a new file at `path` (fails if it exists) with mode 755, without the
/// quarantine flag.
fn write_executable_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    unquarantine(path);
    Ok(())
}

/// Plain progress line shown while downloading: `"Downloading the proving tool: 34 of 101 MB"`.
pub fn format_progress(downloaded_bytes: u64, total_bytes: Option<u64>, approx_mb: u64) -> String {
    let done_mb = downloaded_bytes / 1_000_000;
    match total_bytes.filter(|&n| n > 0) {
        Some(total) => {
            let total_mb = (total + 500_000) / 1_000_000;
            let total_mb = total_mb.max(1);
            let shown_done = done_mb.min(total_mb);
            format!("Downloading the proving tool: {shown_done} of {total_mb} MB")
        }
        None => format!("Downloading the proving tool: {done_mb} of about {} MB", approx_mb.max(1)),
    }
}

/// Extracts the latest proving-tool download progress line from a job's log.
pub fn parse_progress(log: &str) -> Option<String> {
    log.lines()
        .rev()
        .map(str::trim)
        .find(|line| line.starts_with("Downloading the proving tool:") || line.starts_with("Verifying the proving tool"))
        .map(str::to_owned)
}

fn append_log(log_path: &Path, line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(f, "{line}");
    }
}


fn tar_program() -> &'static str {
    ["/usr/bin/tar", "/bin/tar"].into_iter().find(|path| Path::new(path).is_file()).unwrap_or("tar")
}

/// Downloads RISC Zero's archive from `spec.url` into the shared folder under `home`, checks its
/// SHA-256 before anything in it runs, takes `r0vm` out (`tar`), checks it says
/// `spec.r0vm_version`, and renames it into place. Keeps a good `r0vm` already there (another
/// app may have just put it there), and never replaces a link there. Temporary files are removed
/// on every outcome. Progress goes to `log_path` as "Downloading the proving tool: …".
pub fn download_r0vm(spec: &ProverSpec, home: &Path, log_path: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;

    let version = spec.r0vm_version.as_str();
    let dir = shared_prover_dir(home, version);
    let shared = dir.join(R0VM_FILE);
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    if let Ok(meta) = std::fs::symlink_metadata(&shared) {
        if is_r0vm(&shared, version) {
            append_log(log_path, &format!("Keeping RISC Zero's prover (r0vm {version}) in {}", shared.display()));
            return Ok(shared);
        }
        if meta.file_type().is_symlink() {
            return Err(link_left(&shared, version));
        }
    }

    let archive = unique_temp(&dir, "r0vm-archive");
    let unpacked = unique_temp(&dir, "r0vm-unpacked");
    let cleanup = || {
        let _ = std::fs::remove_file(&archive);
        let _ = std::fs::remove_dir_all(&unpacked);
    };
    let result = (|| {
        fetch_checked(spec, &archive, log_path)?;
        append_log(log_path, "Verifying the proving tool…");
        std::fs::create_dir_all(&unpacked).map_err(|e| format!("couldn't make a folder to unpack RISC Zero's prover: {e}"))?;
        let unpack = std::process::Command::new(tar_program())
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(&unpacked)
            .arg(R0VM_FILE)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("couldn't unpack RISC Zero's prover: {e}"))?;
        let r0vm = unpacked.join(R0VM_FILE);
        let is_plain_file = std::fs::symlink_metadata(&r0vm).is_ok_and(|meta| meta.file_type().is_file());
        if !unpack.status.success() || !is_plain_file {
            return Err(format!(
                "RISC Zero's archive has no r0vm in it ({}), so nothing was installed",
                String::from_utf8_lossy(&unpack.stderr).trim()
            ));
        }
        std::fs::set_permissions(&r0vm, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("couldn't make RISC Zero's prover runnable: {e}"))?;
        unquarantine(&r0vm);
        match r0vm_version_of(&r0vm) {
            Some(found) if found == version => {}
            found => {
                return Err(format!(
                    "the downloaded r0vm says {}, not {version}, so it was deleted and nothing was installed",
                    found.as_deref().unwrap_or("nothing")
                ))
            }
        }
        // Into the shared folder itself first, so the last step is one rename on one disk.
        let part = unique_temp(&dir, "r0vm-new");
        std::fs::rename(&r0vm, &part).map_err(|e| format!("couldn't move RISC Zero's prover: {e}"))?;
        if put_in_place(&part, &shared, version)? {
            append_log(log_path, &format!("Installed RISC Zero's prover (r0vm {version}) in {}", shared.display()));
        } else {
            append_log(log_path, &format!("Keeping RISC Zero's prover (r0vm {version}) another app just put in {}", shared.display()));
        }
        Ok(shared.clone())
    })();
    cleanup();
    result
}

/// Streams `spec.url` into `dest` (a new file), with progress, a size cap and the SHA-256 check;
/// `dest` is removed on any failure.
fn fetch_checked(spec: &ProverSpec, dest: &Path, log_path: &Path) -> Result<(), String> {
    let (mut reader, total_bytes): (Box<dyn Read>, Option<u64>) = if let Some(path) = spec.url.strip_prefix("file://") {
        #[cfg(not(test))]
        {
            let _ = path;
            return Err("the proving tool download URL must use https://".to_owned());
        }
        #[cfg(test)]
        {
            let f = std::fs::File::open(path).map_err(|e| format!("couldn't read {}: {e}", path))?;
            let len = f.metadata().ok().map(|m| m.len());
            (Box::new(f), len)
        }
    } else {
        let agent = ureq::AgentBuilder::new().timeout(DOWNLOAD_TIMEOUT).build();
        let response = agent.get(&spec.url).call().map_err(|e| format!("couldn't download RISC Zero's prover: {e}"))?;
        let len = response.header("Content-Length").and_then(|v| v.trim().parse::<u64>().ok());
        (response.into_reader(), len)
    };
    if let Some(total) = total_bytes {
        if total > MAX_DOWNLOAD_BYTES {
            return Err(format!("the proving tool download is too large ({total} bytes), so nothing was downloaded"));
        }
    }
    append_log(log_path, &format_progress(0, total_bytes, spec.approx_mb));
    let fail = |why: String| {
        let _ = std::fs::remove_file(dest);
        Err(why)
    };
    let mut out = match std::fs::OpenOptions::new().write(true).create_new(true).open(dest) {
        Ok(out) => out,
        Err(e) => return fail(format!("couldn't create temporary file: {e}")),
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut next_log: u64 = PROGRESS_STEP_BYTES;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return fail(format!("downloading RISC Zero's prover failed: {e}")),
        };
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > MAX_DOWNLOAD_BYTES {
            return fail("the proving tool download exceeded its size limit, so it was deleted".to_owned());
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            return fail(format!("couldn't write RISC Zero's prover: {e}"));
        }
        hasher.update(&buf[..n]);
        if downloaded >= next_log {
            append_log(log_path, &format_progress(downloaded, total_bytes, spec.approx_mb));
            next_log = downloaded.saturating_add(PROGRESS_STEP_BYTES);
        }
    }
    if let Err(e) = out.flush().and_then(|()| out.sync_all()) {
        return fail(format!("couldn't finish writing RISC Zero's prover: {e}"));
    }
    drop(out);
    append_log(log_path, &format_progress(downloaded, total_bytes, spec.approx_mb));
    let got_sha: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got_sha != spec.sha256 {
        append_log(log_path, &format!("the download's SHA-256 is {got_sha}, not {}; deleted it", spec.sha256));
        return fail(format!(
            "the downloaded proving tool didn't match its expected SHA-256 checksum (got {}, expected {}), so it was deleted and nothing was installed",
            &got_sha[..12],
            &spec.sha256[..12]
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("names-shared-prover-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A stand-in r0vm script that answers `--version` with `version`.
    fn fake_r0vm(path: &Path, version: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\necho risc0-r0vm {version}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A RISC Zero-shaped archive (`cargo-risczero` and `r0vm` at its root) and its SHA-256.
    fn archive(dir: &Path, version: &str) -> (PathBuf, String) {
        let root = dir.join("pkg");
        std::fs::create_dir_all(&root).unwrap();
        fake_r0vm(&root.join("r0vm"), version);
        std::fs::write(root.join("cargo-risczero"), "#!/bin/sh\n").unwrap();
        let tgz = dir.join(format!("cargo-risczero-{version}.tgz"));
        let made = std::process::Command::new(tar_program()).arg("-czf").arg(&tgz).arg("-C").arg(&root).args(["cargo-risczero", "r0vm"]).status().unwrap();
        assert!(made.success());
        let sha: String = Sha256::digest(std::fs::read(&tgz).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        (tgz, sha)
    }

    fn spec(url: &Path, sha: &str) -> ProverSpec {
        ProverSpec { platform: "macos-arm64".into(), url: format!("file://{}", url.display()), sha256: sha.into(), approx_mb: 52, r0vm_version: "3.1.0".into() }
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).map_or_else(|_| Vec::new(), |entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect())
    }

    #[test]
    fn prover_tool_json_pins_risc_zeros_own_archives_for_mac_and_linux() {
        // RISC Zero's v3.1.0 release archives, checked by downloading both (2026-12-22) and against
        // GitHub's own digest for each asset.
        let doc: Value = serde_json::from_str(PROVER_TOOL_JSON).expect("prover_tool.json parses");
        assert_eq!(doc["r0vm_version"], "3.1.0");
        let mac = spec_from_json(PROVER_TOOL_JSON, "macos-arm64").unwrap();
        assert_eq!(mac.url, "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-aarch64-apple-darwin.tgz");
        assert_eq!(mac.sha256, "3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990");
        let linux = spec_from_json(PROVER_TOOL_JSON, "linux-x86_64").unwrap();
        assert_eq!(linux.url, "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz");
        assert_eq!(linux.sha256, "415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871");
        assert_eq!((mac.r0vm_version.as_str(), linux.r0vm_version.as_str()), ("3.1.0", "3.1.0"));
        assert!(host_spec().is_ok() || host_platform().is_none());
        // Placeholders and plain http are still refused.
        let unfilled = r#"{"platforms":{"linux-x86_64":{"url":"@PROVER_URL_linux-x86_64@","sha256":"@PROVER_SHA256_linux-x86_64@"}}}"#;
        assert!(spec_from_json(unfilled, "linux-x86_64").unwrap_err().contains("no proving tool download configured"));
        let plain = format!(r#"{{"platforms":{{"macos-arm64":{{"url":"http://example.com/x.tgz","sha256":"{}"}}}}}}"#, "a".repeat(64));
        assert!(spec_from_json(&plain, "macos-arm64").unwrap_err().contains("https://"));
    }

    #[test]
    fn format_and_parse_progress_show_megabytes_plainly() {
        assert_eq!(format_progress(34_000_000, Some(101_000_000), 100), "Downloading the proving tool: 34 of 101 MB");
        assert_eq!(format_progress(0, Some(101_000_000), 100), "Downloading the proving tool: 0 of 101 MB");
        assert_eq!(format_progress(12_000_000, None, 100), "Downloading the proving tool: 12 of about 100 MB");
        let log = "Downloading the proving tool: 0 of 101 MB\nDownloading the proving tool: 34 of 101 MB\n";
        assert_eq!(parse_progress(log).as_deref(), Some("Downloading the proving tool: 34 of 101 MB"));
        assert_eq!(proving_threads_for(1), 1);
        assert_eq!(proving_threads_for(2), 1);
        assert_eq!(proving_threads_for(8), 4);
        assert_eq!(proving_threads_for(10), 5);
    }

    #[test]
    fn download_checks_sha256_unpacks_r0vm_and_puts_it_in_the_shared_folder() {
        let dir = temp("dl");
        let home = dir.join("home");
        let log = dir.join("dl.log");
        let (tgz, sha) = archive(&dir, "3.1.0");
        let shared = shared_r0vm(&home, "3.1.0");

        // A wrong SHA-256 installs nothing and leaves no temporary file behind.
        let err = download_r0vm(&spec(&tgz, &"0".repeat(64)), &home, &log).unwrap_err();
        assert!(err.contains("SHA-256") && err.contains("deleted"), "{err}");
        assert!(!shared.exists());
        assert!(leftovers(&shared_prover_dir(&home, "3.1.0")).is_empty(), "{:?}", leftovers(&shared_prover_dir(&home, "3.1.0")));

        // The right one: r0vm taken out of the archive, runnable, in risc0-3.1.0.
        let installed = download_r0vm(&spec(&tgz, &sha), &home, &log).expect("installs");
        assert_eq!(installed, shared);
        assert_eq!(std::fs::metadata(&shared).unwrap().permissions().mode() & 0o777, 0o755);
        assert!(is_r0vm(&shared, "3.1.0"));
        assert!(!shared_prover_dir(&home, "3.1.0").join("cargo-risczero").exists(), "only r0vm is taken");
        assert!(leftovers(&shared_prover_dir(&home, "3.1.0")).is_empty());
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("Downloading the proving tool:") && text.contains("Verifying the proving tool") && text.contains("Installed RISC Zero's prover (r0vm 3.1.0)"), "{text}");

        // Asked again, it keeps the one there without downloading (a bad URL would fail).
        let kept = download_r0vm(&spec(&dir.join("gone.tgz"), &sha), &home, &log).expect("kept");
        assert_eq!(kept, shared);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_archive_holding_another_r0vm_version_installs_nothing() {
        let dir = temp("wrong-version");
        let home = dir.join("home");
        let (tgz, sha) = archive(&dir, "3.0.5");
        let err = download_r0vm(&spec(&tgz, &sha), &home, &dir.join("log")).unwrap_err();
        assert!(err.contains("says 3.0.5, not 3.1.0"), "{err}");
        assert!(!shared_r0vm(&home, "3.1.0").exists());
        assert!(leftovers(&shared_prover_dir(&home, "3.1.0")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_in_the_shared_folder_is_never_replaced() {
        // The Mac mini's shared entry is a link to the r0vm guard. A broken or wrong link is left
        // as it is, by adopting and by downloading alike.
        let dir = temp("link-kept");
        let home = dir.join("home");
        let shared = shared_r0vm(&home, "3.1.0");
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        let wrong = dir.join("old-r0vm");
        fake_r0vm(&wrong, "3.0.5");
        std::os::unix::fs::symlink(&wrong, &shared).unwrap();
        let good = dir.join("names/bin/r0vm");
        fake_r0vm(&good, "3.1.0");
        assert!(adopt_shared_r0vm(&home, "3.1.0", &[good]).unwrap_err().contains("is a link that doesn't lead to r0vm 3.1.0"));
        let (tgz, sha) = archive(&dir, "3.1.0");
        assert!(download_r0vm(&spec(&tgz, &sha), &home, &dir.join("log")).unwrap_err().contains("left as it is"));
        assert_eq!(std::fs::read_link(&shared).unwrap(), wrong, "the link is untouched");
        // A good link there (the guard) is simply kept.
        let guard = dir.join("r0vm-guard/r0vm");
        fake_r0vm(&guard, "3.1.0");
        std::fs::remove_file(&shared).unwrap();
        std::os::unix::fs::symlink(&guard, &shared).unwrap();
        assert_eq!(adopt_shared_r0vm(&home, "3.1.0", &[]).unwrap(), SharedProver::Kept);
        assert_eq!(download_r0vm(&spec(&tgz, &sha), &home, &dir.join("log")).unwrap(), shared);
        assert_eq!(std::fs::read_link(&shared).unwrap(), guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adopting_links_to_a_guard_never_to_r0vm_real_and_copies_a_plain_file() {
        let dir = temp("adopt");
        // Names' own folder holds a link to the guard (as on the Mac mini): the shared entry links
        // to the same guard.
        let home = dir.join("home");
        let guard = dir.join("r0vm-guard/r0vm");
        fake_r0vm(&guard, "3.1.0");
        let names_r0vm = home.join(".config/logos-names/bin/r0vm");
        std::fs::create_dir_all(names_r0vm.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&guard, &names_r0vm).unwrap();
        // A link to r0vm.real (also a good version) is never used.
        let real = dir.join("bin/r0vm.real");
        fake_r0vm(&real, "3.1.0");
        let to_real = dir.join("pioneers/bin/r0vm");
        std::fs::create_dir_all(to_real.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &to_real).unwrap();
        let got = adopt_shared_r0vm(&home, "3.1.0", &[to_real.clone(), names_r0vm.clone()]).unwrap();
        assert_eq!(got, SharedProver::Linked(guard.clone()));
        assert_eq!(std::fs::read_link(shared_r0vm(&home, "3.1.0")).unwrap(), guard);

        // A plain good file (Names' r0vm on a Mac) is copied; a wrong version is passed over.
        let home2 = dir.join("home2");
        let old = dir.join("old/r0vm");
        fake_r0vm(&old, "3.0.5");
        let plain = home2.join(".config/logos-names/bin/r0vm");
        fake_r0vm(&plain, "3.1.0");
        let got = adopt_shared_r0vm(&home2, "3.1.0", &[old, plain.clone()]).unwrap();
        assert_eq!(got, SharedProver::Copied(plain));
        let shared = shared_r0vm(&home2, "3.1.0");
        assert!(std::fs::symlink_metadata(&shared).unwrap().file_type().is_file());
        assert!(is_r0vm(&shared, "3.1.0"));
        assert!(leftovers(&shared_prover_dir(&home2, "3.1.0")).is_empty());
        // Then it is kept.
        assert_eq!(adopt_shared_r0vm(&home2, "3.1.0", &[]).unwrap(), SharedProver::Kept);
        // Nothing usable anywhere: a download is needed.
        assert_eq!(adopt_shared_r0vm(&dir.join("home3"), "3.1.0", &[]).unwrap(), SharedProver::NeedsDownload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_installs_at_once_leave_one_good_file() {
        let dir = temp("race");
        let home = dir.join("home");
        let (tgz, sha) = archive(&dir, "3.1.0");
        let s = spec(&tgz, &sha);
        let handles: Vec<_> = (0..4)
            .map(|i| {
                let (s, home, log) = (s.clone(), home.clone(), dir.join(format!("log{i}")));
                std::thread::spawn(move || download_r0vm(&s, &home, &log))
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap().unwrap(), shared_r0vm(&home, "3.1.0"));
        }
        assert!(is_r0vm(&shared_r0vm(&home, "3.1.0"), "3.1.0"));
        assert!(leftovers(&shared_prover_dir(&home, "3.1.0")).is_empty(), "{:?}", leftovers(&shared_prover_dir(&home, "3.1.0")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pioneers_copies_are_found_per_instance() {
        let dir = temp("pioneers");
        let home = dir.join("home");
        let mac = home.join("Library/Application Support/Logos/LogosBasecamp/module_data/logos_pioneers_core/6202b6e38b19/bin/r0vm");
        fake_r0vm(&mac, "3.1.0");
        let other = home.join("Library/Application Support/Logos/LogosBasecamp/module_data/logos_pioneers_core/aa/bin");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(pioneers_r0vm_copies(&home), vec![mac]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
