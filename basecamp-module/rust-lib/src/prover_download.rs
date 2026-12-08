//! One-time, SHA-256-pinned download of the full LEZ 0.4.1 proving names tool
//! into Names' own data folder (`~/.config/logos-names/bin/names-lez04`, never
//! into the Basecamp plugin/install folder).
//!
//! Per-platform URL and SHA-256 live in ONE place: `prover_tool.json` beside this
//! file, with `@PROVER_URL_<platform>@` and `@PROVER_SHA256_<platform>@`
//! placeholders filled at release time.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The ONE place holding per-platform download URL and SHA-256 for LEZ 0.4.1.
pub const PROVER_TOOL_JSON: &str = include_str!("prover_tool.json");

/// Plain one-line reason shown on the approval sheet when the installed tool cannot prove.
pub const PROVER_REASON: &str = "Private claims are proven on this computer; Names needs a one-time 100 MB tool for that.";

/// File name written inside Names' own data folder (`bin_dir`).
pub const PROVER_TOOL_FILE: &str = "names-lez04";

/// Maximum accepted download size (512 MB) to bound disk/memory against misconfiguration.
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// How often progress lines are appended to the job log (every 1 MB).
const PROGRESS_STEP_BYTES: u64 = 1_000_000;

/// Download timeout (20 minutes for a ~100 MB binary on a slow link).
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
}

/// Parses `json` (the shape of `prover_tool.json`) and returns the entry for `platform`.
/// Refuses unfilled `@PROVER_...@` placeholders, non-HTTPS URLs (outside tests), and bad hashes.
pub fn spec_from_json(json: &str, platform: &str) -> Result<ProverSpec, String> {
    let doc: Value = serde_json::from_str(json).map_err(|e| format!("prover_tool.json is not valid JSON: {e}"))?;
    let entry = doc["platforms"]
        .get(platform)
        .filter(|v| v.is_object())
        .ok_or_else(|| format!("there is no LEZ 0.4.1 proving tool download for {platform}"))?;
    let url = entry["url"].as_str().unwrap_or_default().trim().to_owned();
    let sha256 = entry["sha256"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
    let approx_mb = entry["approx_mb"].as_u64().unwrap_or(100);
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
    Ok(ProverSpec { platform: platform.to_owned(), url, sha256, approx_mb })
}

/// The entry in `prover_tool.json` for this computer.
pub fn host_spec() -> Result<ProverSpec, String> {
    let platform = host_platform().ok_or_else(|| {
        "the LEZ 0.4.1 proving tool is published for macos-arm64 and linux-x86_64 only; set a tool path in Settings on this computer".to_owned()
    })?;
    spec_from_json(PROVER_TOOL_JSON, platform)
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

/// Streams the proving tool from `spec.url` into `bin_dir` (Names' own data folder),
/// verifies its SHA-256 before making it executable or running it, checks that it speaks
/// `lez04_mark` (`(LEZ v0.4.1)`) and can prove, then atomically puts it at
/// `bin_dir/names-lez04`. On any mismatch or check failure, deletes the temp file.
pub fn download_and_verify(
    spec: &ProverSpec,
    bin_dir: &Path,
    lez04_mark: &str,
    log_path: &Path,
) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::create_dir_all(bin_dir).map_err(|e| format!("couldn't create {}: {e}", bin_dir.display()))?;
    let temp = bin_dir.join(format!(".{PROVER_TOOL_FILE}.prover.download"));
    let _ = std::fs::remove_file(&temp);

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
        let response = agent
            .get(&spec.url)
            .call()
            .map_err(|e| format!("couldn't download the proving tool: {e}"))?;
        let len = response.header("Content-Length").and_then(|v| v.trim().parse::<u64>().ok());
        (response.into_reader(), len)
    };

    if let Some(total) = total_bytes {
        if total > MAX_DOWNLOAD_BYTES {
            return Err(format!("the proving tool download is too large ({total} bytes), so nothing was downloaded"));
        }
    }

    append_log(log_path, &format_progress(0, total_bytes, spec.approx_mb));

    let mut out = std::fs::File::create(&temp).map_err(|e| format!("couldn't create temporary file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut next_log: u64 = PROGRESS_STEP_BYTES;

    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = std::fs::remove_file(&temp);
                return Err(format!("downloading the proving tool failed: {e}"));
            }
        };
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > MAX_DOWNLOAD_BYTES {
            drop(out);
            let _ = std::fs::remove_file(&temp);
            return Err("the proving tool download exceeded its size limit, so it was deleted".to_owned());
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = std::fs::remove_file(&temp);
            return Err(format!("couldn't write the proving tool: {e}"));
        }
        hasher.update(&buf[..n]);
        if downloaded >= next_log {
            append_log(log_path, &format_progress(downloaded, total_bytes, spec.approx_mb));
            next_log = downloaded.saturating_add(PROGRESS_STEP_BYTES);
        }
    }
    if let Err(e) = out.flush() {
        drop(out);
        let _ = std::fs::remove_file(&temp);
        return Err(format!("couldn't finish writing the proving tool: {e}"));
    }
    drop(out);
    append_log(log_path, &format_progress(downloaded, total_bytes, spec.approx_mb));

    let got_sha: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got_sha != spec.sha256 {
        let _ = std::fs::remove_file(&temp);
        append_log(log_path, &format!("the download's SHA-256 is {got_sha}, not {}; deleted it", spec.sha256));
        return Err(format!(
            "the downloaded proving tool didn't match its expected SHA-256 checksum (got {}, expected {}), so it was deleted and nothing was installed",
            &got_sha[..12],
            &spec.sha256[..12]
        ));
    }

    append_log(log_path, "Verifying the proving tool…");
    if let Err(e) = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755)) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("couldn't make the proving tool executable: {e}"));
    }

    let version = match crate::cli::version(&temp) {
        Ok(line) if line.contains(lez04_mark) => line,
        Ok(line) => {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("the downloaded tool says \"{line}\", not {lez04_mark}, so it was deleted"));
        }
        Err(why) => {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("the downloaded proving tool didn't start ({why}), so it was deleted"));
        }
    };

    let can_prove = crate::cli::prover_status(&temp)
        .ok()
        .is_some_and(|st| st["prove"] == true && st["bare"] != true);
    if !can_prove {
        let _ = std::fs::remove_file(&temp);
        return Err("the downloaded tool cannot prove private calls, so it was deleted and nothing was installed".to_owned());
    }

    let dest = bin_dir.join(PROVER_TOOL_FILE);
    std::fs::rename(&temp, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("couldn't put the proving tool in place: {e}")
    })?;
    append_log(log_path, &format!("Installed {version}"));
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prover_tool_json_has_the_published_mac_tool_and_refuses_the_unfilled_linux_one() {
        // macos-arm64 points at the names-0.21.0 release file (the tool with the token report,
        // round 6 R6-1); linux-x86_64 stays unfilled until a Linux build is published. Until the
        // release's real SHA-256 replaces "PENDING_0.21.0_PROVE_SHA", this test fails on purpose:
        // a build with the placeholder can't download the tool.
        let doc: Value = serde_json::from_str(PROVER_TOOL_JSON).expect("prover_tool.json parses");
        assert_eq!(doc["lez_version"], "0.4.1");
        let mac_url = doc["platforms"]["macos-arm64"]["url"].as_str().unwrap();
        let mac_sha = doc["platforms"]["macos-arm64"]["sha256"].as_str().unwrap();
        assert!(mac_url.starts_with("https://github.com/jefdiesel/logos-names/releases/download/names-0.21.0/"), "{mac_url}");
        assert!(mac_sha.len() == 64 && mac_sha.chars().all(|c| c.is_ascii_hexdigit()), "{mac_sha}");
        assert!(spec_from_json(PROVER_TOOL_JSON, "macos-arm64").is_ok());
        assert_eq!(doc["platforms"]["linux-x86_64"]["url"], "@PROVER_URL_linux-x86_64@");
        assert_eq!(doc["platforms"]["linux-x86_64"]["sha256"], "@PROVER_SHA256_linux-x86_64@");
        let err = spec_from_json(PROVER_TOOL_JSON, "linux-x86_64").unwrap_err();
        assert!(err.contains("no proving tool download configured"), "{err}");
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
    fn download_verifies_sha256_and_deletes_on_mismatch() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("names-prover-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let src_dir = dir.join("src");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("names-prover");
        let script = "#!/bin/sh\ncase \"$1\" in prover-status) echo '{\"run\":true,\"prove\":true,\"bare\":false}' ;; *) echo 'names 0.20.0 (LEZ v0.4.1)' ;; esac\n";
        std::fs::write(&src, script).unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sha: String = Sha256::digest(script.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let log = dir.join("dl.log");

        // Mismatch deletes the temp file and installs nothing.
        let bad_spec = ProverSpec {
            platform: "macos-arm64".into(),
            url: format!("file://{}", src.display()),
            sha256: "0".repeat(64),
            approx_mb: 100,
        };
        let err = download_and_verify(&bad_spec, &bin_dir, "(LEZ v0.4.1)", &log).unwrap_err();
        assert!(err.contains("SHA-256") && err.contains("deleted"), "{err}");
        assert!(!bin_dir.join(PROVER_TOOL_FILE).exists());
        assert!(!bin_dir.join(format!(".{PROVER_TOOL_FILE}.prover.download")).exists());

        // Matching hash installs into bin_dir/names-lez04 with 0755 permissions.
        let good_spec = ProverSpec { sha256: sha, ..bad_spec };
        let installed = download_and_verify(&good_spec, &bin_dir, "(LEZ v0.4.1)", &log).expect("installs");
        assert_eq!(installed, bin_dir.join(PROVER_TOOL_FILE));
        assert!(installed.is_file());
        assert_eq!(std::fs::metadata(&installed).unwrap().permissions().mode() & 0o777, 0o755);
        let log_text = std::fs::read_to_string(&log).unwrap();
        assert!(log_text.contains("Downloading the proving tool:"), "{log_text}");
        assert!(log_text.contains("Verifying the proving tool"), "{log_text}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
