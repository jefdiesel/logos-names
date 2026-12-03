//! Wallet Provider SDK requests for ChunkTech (`store_file` and `point_name`).
//!
//! Both kinds use the same store limits, expiry, publisher verification and approval
//! rules as the rest of `provider.rs`, without requiring `request_access` first (the
//! wallet uses its own main public account and names it on the approval sheet):
//!
//! - `store_file` (`propose_store_file(path, mime)`): the wallet reads the file itself
//!   (regular non-empty file, at most 8 MiB), computes piece count and approximate fee
//!   (`pieces × 2,800,000` LEZ), and on approve runs `names chunk put --json` as a job,
//!   reporting per-piece progress and returning `lezchunk:<64 hex>`.
//! - `point_name` (`propose_point_name(name, address)`): checks `name` against the LNS
//!   registry. If this wallet holds it, one step sets text `chunk = <64 hex>`. If it is
//!   free, two steps register it for 1 year (showing the registry's price) then set text
//!   `chunk`. If someone else holds it, refuses immediately with a plain reason.

use std::path::Path;

use serde_json::{json, Value};

use crate::provider;
use crate::registry;

/// Request kind: store a local file on LEZ via `lez-chunk`.
pub const STORE_FILE: &str = "store_file";

/// Request kind: point an LNS name (registering it first if free) at a `lezchunk:` address.
pub const POINT_NAME: &str = "point_name";

/// Maximum file size accepted by `store_file` (8 MiB).
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Standard `lez-chunk` piece size in bytes (64 KiB).
pub const PIECE_SIZE: u64 = 65_536;

/// Approximate LEZ fee per piece on LEZ testnet (storage + execution gas).
pub const FEE_PER_PIECE: u128 = 2_800_000;

/// Approximate network fees for registering a name publicly (commit + reveal).
pub const REGISTER_NETWORK_FEE_ESTIMATE: u128 = 1_500_000;

/// Approximate network fee for setting a text record on a public name.
pub const SET_TEXT_NETWORK_FEE_ESTIMATE: u128 = 600_000;

/// LNS text record key read by LNS Browser for `lez-chunk` content.
pub const CHUNK_TEXT_KEY: &str = "chunk";

/// Prefix for `lez-chunk` file addresses.
pub const ADDRESS_PREFIX: &str = "lezchunk:";

/// Action value when this wallet already holds the name (1 step: set text `chunk`).
pub const ACTION_SET_TEXT: &str = "set_text";

/// Action value when the name is free (2 steps: register 1 year, then set text `chunk`).
pub const ACTION_REGISTER_AND_SET: &str = "register_and_set";

/// Maximum filename length in bytes (matches `lez_chunk_core::MAX_FILENAME`).
const MAX_FILENAME: usize = 256;

/// Maximum MIME length in bytes (matches `lez_chunk_core::MAX_MIME`).
const MAX_MIME: usize = 128;

/// Decodes a `file://` URL (including `%XX` UTF-8 escapes) into a local path; plain paths
/// pass through trimmed. Refuses malformed escapes, NUL bytes, or non-UTF-8 sequences.
pub fn decode_file_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("choose a file to store on LEZ".to_owned());
    }
    let Some(rest) = trimmed.strip_prefix("file://") else {
        if trimmed.contains('\0') {
            return Err("that file path is not valid".to_owned());
        }
        return Ok(trimmed.to_owned());
    };
    let rest = rest
        .strip_prefix("localhost")
        .filter(|after| after.starts_with('/'))
        .unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2)) else {
                return Err("that file path has a broken escape sequence".to_owned());
            };
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            let (Some(h), Some(l)) = (hex(hi), hex(lo)) else {
                return Err("that file path has a broken escape sequence".to_owned());
            };
            let decoded = (h << 4) | l;
            if decoded == 0 {
                return Err("that file path is not valid".to_owned());
            }
            out.push(decoded);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "that file path is not valid UTF-8".to_owned())
}

/// Parses a `lezchunk:<64 hex>`, `0x<64 hex>`, or bare `<64 hex>` address.
/// Returns `(canonical_address, lower_64_hex)`.
pub fn parse_chunk_address(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    let stripped = if trimmed.len() >= ADDRESS_PREFIX.len()
        && trimmed[..ADDRESS_PREFIX.len()].eq_ignore_ascii_case(ADDRESS_PREFIX)
    {
        &trimmed[ADDRESS_PREFIX.len()..]
    } else {
        trimmed
    };
    let stripped = stripped
        .strip_prefix("0x")
        .or_else(|| stripped.strip_prefix("0X"))
        .unwrap_or(stripped);
    if stripped.len() != 64 || !stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("enter a file address: lezchunk: followed by 64 hex characters".to_owned());
    }
    let hex = stripped.to_ascii_lowercase();
    Ok((format!("{ADDRESS_PREFIX}{hex}"), hex))
}

/// Guesses a MIME media type from `path`'s extension when none is provided.
pub fn guess_mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("xml") => "application/xml",
        Some("csv") => "text/csv; charset=utf-8",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("zip") => "application/zip",
        Some("gz") => "application/gzip",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Formats a decimal integer with thousands commas (e.g. `44800000` -> `"44,800,000"`).
pub fn grouped_u128(value: u128) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Metadata checked from disk for `store_file`: filename, size in bytes, piece count, MIME.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCheck {
    pub path: String,
    pub filename: String,
    pub size: u64,
    pub pieces: u64,
    pub mime: String,
    pub fee_estimate: u128,
}

/// Reads and validates a local file for `store_file`: absolute regular file, non-empty, ≤ 8 MiB.
pub fn inspect_file(raw_path: &str, raw_mime: &str) -> Result<FileCheck, String> {
    let decoded = decode_file_path(raw_path)?;
    let path = Path::new(&decoded);
    if !path.is_absolute() {
        return Err("give the file's full path".to_owned());
    }
    let meta = std::fs::metadata(path).map_err(|_| "that file wasn't found".to_owned())?;
    if !meta.is_file() {
        return Err("choose a regular file, not a folder".to_owned());
    }
    let size = meta.len();
    if size == 0 {
        return Err("that file is empty; empty files can't be stored on LEZ".to_owned());
    }
    if size > MAX_FILE_BYTES {
        return Err("that file is larger than the 8 MiB limit".to_owned());
    }
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "the file has no readable name".to_owned())?
        .to_owned();
    if filename.len() > MAX_FILENAME || filename.chars().any(char::is_control) {
        return Err("the file's name is too long or contains control characters".to_owned());
    }
    let mime = {
        let trimmed = raw_mime.trim();
        if trimmed.is_empty() {
            guess_mime(path).to_owned()
        } else {
            if trimmed.len() > MAX_MIME || trimmed.chars().any(char::is_control) {
                return Err("that MIME type is not valid".to_owned());
            }
            trimmed.to_owned()
        }
    };
    let pieces = size.div_ceil(PIECE_SIZE);
    let fee_estimate = u128::from(pieces).saturating_mul(FEE_PER_PIECE);
    Ok(FileCheck { path: decoded, filename, size, pieces, mime, fee_estimate })
}

/// Builds a `store_file` request after inspecting the file on disk.
pub fn store_file_request(
    app: &str,
    raw_path: &str,
    raw_mime: &str,
    paying_account: &str,
    now: u64,
) -> Result<Value, String> {
    let app = provider::app_name(app)?;
    let info = inspect_file(raw_path, raw_mime)?;
    let (private, id) = provider::account_ref(paying_account)?;
    if private {
        return Err("storing files on LEZ pays from your main public account".to_owned());
    }
    let account = provider::account_written(false, &id);
    Ok(json!({
        "id": crate::registry::hex(&crate::registry::fresh_bytes::<16>()?),
        "app": app,
        "kind": STORE_FILE,
        "state": "pending",
        "created": now,
        "expires": now.saturating_add(provider::PENDING_FOR_MS),
        "path": info.path,
        "filename": info.filename,
        "size": info.size,
        "pieces": info.pieces,
        "mime": info.mime,
        "fee_estimate": info.fee_estimate.to_string(),
        "fee_note": format!("about {} LEZ", grouped_u128(info.fee_estimate)),
        "account": account,
    }))
}

/// Builds a `point_name` request from a checked LNS name, `lezchunk:` address, ownership
/// action (`ACTION_SET_TEXT` or `ACTION_REGISTER_AND_SET`), and 1-year registry price.
#[allow(clippy::too_many_arguments)]
pub fn point_name_request(
    app: &str,
    name: &str,
    address: &str,
    hex: &str,
    paying_account: &str,
    action: &str,
    reg_price: u128,
    reg_mode: &str,
    now: u64,
) -> Result<Value, String> {
    let app = provider::app_name(app)?;
    let (private, id) = provider::account_ref(paying_account)?;
    let account = provider::account_written(private, &id);
    let short_addr = if hex.len() >= 16 {
        format!("lezchunk:{}…{}", &hex[..8], &hex[hex.len() - 6..])
    } else {
        address.to_owned()
    };
    let steps = if action == ACTION_REGISTER_AND_SET {
        let price_label = if reg_mode == "deposit" {
            format!("{} LEZ refundable deposit", grouped_u128(reg_price))
        } else if reg_price > 0 {
            format!("{} LEZ (1 year)", grouped_u128(reg_price))
        } else {
            "0 LEZ (1 year)".to_owned()
        };
        json!([
            {
                "step": 1,
                "kind": "register",
                "title": format!("Register {name}.lez (1 year)"),
                "detail": format!("Registry price: {price_label}; waits ~5 min between commit and reveal."),
                "price": reg_price.to_string(),
                "fee_estimate": REGISTER_NETWORK_FEE_ESTIMATE.to_string(),
                "fee_note": format!("about {} LEZ network fees", grouped_u128(REGISTER_NETWORK_FEE_ESTIMATE)),
            },
            {
                "step": 2,
                "kind": "set_text",
                "title": format!("Point {name}.lez at the file"),
                "detail": format!("Set text record {CHUNK_TEXT_KEY} = {short_addr}"),
                "price": "0",
                "fee_estimate": SET_TEXT_NETWORK_FEE_ESTIMATE.to_string(),
                "fee_note": format!("about {} LEZ network fee", grouped_u128(SET_TEXT_NETWORK_FEE_ESTIMATE)),
            }
        ])
    } else {
        json!([
            {
                "step": 1,
                "kind": "set_text",
                "title": format!("Point {name}.lez at the file"),
                "detail": format!("Set text record {CHUNK_TEXT_KEY} = {short_addr}"),
                "price": "0",
                "fee_estimate": SET_TEXT_NETWORK_FEE_ESTIMATE.to_string(),
                "fee_note": format!("about {} LEZ network fee", grouped_u128(SET_TEXT_NETWORK_FEE_ESTIMATE)),
            }
        ])
    };
    let steps_total: u64 = if action == ACTION_REGISTER_AND_SET { 2 } else { 1 };
    let total_network_fee = if action == ACTION_REGISTER_AND_SET {
        REGISTER_NETWORK_FEE_ESTIMATE.saturating_add(SET_TEXT_NETWORK_FEE_ESTIMATE)
    } else {
        SET_TEXT_NETWORK_FEE_ESTIMATE
    };
    let total_estimate = reg_price.saturating_add(total_network_fee);
    Ok(json!({
        "id": crate::registry::hex(&crate::registry::fresh_bytes::<16>()?),
        "app": app,
        "kind": POINT_NAME,
        "state": "pending",
        "created": now,
        "expires": now.saturating_add(provider::PENDING_FOR_MS),
        "name": name,
        "display": format!("{name}{}", registry::NAME_SUFFIX),
        "address": address,
        "hex": hex,
        "action": action,
        "term": if action == ACTION_REGISTER_AND_SET { Value::from("1y") } else { Value::Null },
        "registry_price": reg_price.to_string(),
        "registry_mode": reg_mode,
        "network_fee_estimate": total_network_fee.to_string(),
        "fee_estimate": total_estimate.to_string(),
        "fee_note": format!("about {} LEZ", grouped_u128(total_estimate)),
        "steps": steps,
        "steps_total": steps_total,
        "account": account,
    }))
}

/// CLI arguments for `names chunk put --json`.
pub fn chunk_put_args(account: &str, mime: &str, state_path: &Path, file_path: &str) -> Vec<String> {
    vec![
        "chunk".to_owned(),
        "put".to_owned(),
        "--from".to_owned(),
        account.to_owned(),
        "--mime".to_owned(),
        mime.to_owned(),
        "--state".to_owned(),
        state_path.display().to_string(),
        "--json".to_owned(),
        "--".to_owned(),
        file_path.to_owned(),
    ]
}

/// CLI arguments for step 1 of `point_name` when the name is free (`register --owner <id> --term=1y --wait`).
pub fn register_public_args(owner_bare: &str, name: &str) -> Vec<String> {
    vec![
        "register".to_owned(),
        format!("--owner={owner_bare}"),
        "--term=1y".to_owned(),
        "--wait".to_owned(),
        "--".to_owned(),
        name.to_owned(),
    ]
}

/// CLI arguments for setting `chunk = <64 hex>` on `name`.
pub fn set_chunk_text_args(name: &str, hex: &str) -> Vec<String> {
    vec![
        "set-text".to_owned(),
        "--".to_owned(),
        name.to_owned(),
        CHUNK_TEXT_KEY.to_owned(),
        hex.to_owned(),
    ]
}

/// Parsed progress from `names chunk put --json`'s output log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreProgress {
    pub piece: u64,
    pub total: u64,
    pub phase: String,
    pub text: String,
    pub tx: Option<String>,
    pub address: Option<String>,
    pub manifest: Option<String>,
    pub fee_spent: Option<String>,
}

/// Parses JSON progress lines emitted by `names chunk put --json`.
pub fn parse_store_progress(log: &str, expected_total: u64) -> StoreProgress {
    let mut piece = 0u64;
    let mut total = expected_total;
    let mut phase = "pieces".to_owned();
    let mut tx: Option<String> = None;
    let mut address: Option<String> = None;
    let mut manifest: Option<String> = None;
    let mut fee_spent: Option<String> = None;

    for line in log.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        match value["event"].as_str() {
            Some("start") => {
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                }
            }
            Some("piece") => {
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                }
                if let Some(p) = value["piece"].as_u64() {
                    piece = piece.max(p);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                }
            }
            Some("manifest") => {
                phase = "manifest".to_owned();
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                    manifest = Some(h.to_owned());
                }
            }
            Some("done") => {
                phase = "done".to_owned();
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                    piece = t;
                }
                if let Some(addr) = value["address"].as_str() {
                    if let Ok((canonical, hex)) = parse_chunk_address(addr) {
                        address = Some(canonical);
                        manifest = Some(hex.clone());
                        tx = Some(hex);
                    }
                }
                if let Some(fee) = value["fee"].as_str() {
                    fee_spent = Some(fee.to_owned());
                }
            }
            _ => {}
        }
    }

    let text = if phase == "done" {
        "Stored.".to_owned()
    } else if phase == "manifest" {
        "Writing manifest…".to_owned()
    } else if piece == 0 {
        if total > 0 {
            format!("Storing piece 1 of {total}…")
        } else {
            "Storing file on LEZ…".to_owned()
        }
    } else if piece < total {
        format!("Piece {piece} of {total} stored…")
    } else {
        format!("Piece {total} of {total} stored; writing manifest…")
    };

    StoreProgress { piece, total, phase, text, tx, address, manifest, fee_spent }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_ACCOUNT: &str = "Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE";
    const SAMPLE_HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn temp_file(tag: &str, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("names-chunk-provider-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn decode_file_path_handles_file_urls_and_refuses_bad_escapes() {
        assert_eq!(decode_file_path("/tmp/hello.png").unwrap(), "/tmp/hello.png");
        assert_eq!(decode_file_path("file:///tmp/my%20photo.png").unwrap(), "/tmp/my photo.png");
        assert_eq!(decode_file_path("file://localhost/tmp/a.txt").unwrap(), "/tmp/a.txt");
        assert!(decode_file_path("").is_err());
        assert!(decode_file_path("file:///tmp/bad%2").is_err());
        assert!(decode_file_path("file:///tmp/bad%00x").is_err());
    }

    #[test]
    fn parse_chunk_address_normalizes_and_rejects_invalid() {
        assert_eq!(
            parse_chunk_address(&format!("LEZCHUNK:{}", SAMPLE_HEX.to_ascii_uppercase())).unwrap(),
            (format!("lezchunk:{SAMPLE_HEX}"), SAMPLE_HEX.to_owned())
        );
        assert_eq!(
            parse_chunk_address(SAMPLE_HEX).unwrap(),
            (format!("lezchunk:{SAMPLE_HEX}"), SAMPLE_HEX.to_owned())
        );
        assert_eq!(
            parse_chunk_address(&format!("0x{SAMPLE_HEX}")).unwrap(),
            (format!("lezchunk:{SAMPLE_HEX}"), SAMPLE_HEX.to_owned())
        );
        assert!(parse_chunk_address("lezchunk:1234").is_err());
        assert!(parse_chunk_address("not-a-chunk").is_err());
    }

    #[test]
    fn store_file_request_computes_pieces_and_fee_and_enforces_limits() {
        // 2 pieces (65536 + 1 bytes) -> fee estimate 2 * 2,800,000 = 5,600,000
        let file = temp_file("two", "photo.png", &vec![42u8; 65_537]);
        let req = store_file_request("chunktech", file.to_str().unwrap(), "", VALID_ACCOUNT, 1_000).unwrap();
        assert_eq!(req["kind"], STORE_FILE);
        assert_eq!(req["filename"], "photo.png");
        assert_eq!(req["size"], 65_537);
        assert_eq!(req["pieces"], 2);
        assert_eq!(req["mime"], "image/png");
        assert_eq!(req["fee_estimate"], "5600000");
        assert_eq!(req["fee_note"], "about 5,600,000 LEZ");
        assert_eq!(req["account"], VALID_ACCOUNT);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());

        // Empty file refused
        let empty = temp_file("empty", "empty.bin", &[]);
        assert!(store_file_request("chunktech", empty.to_str().unwrap(), "", VALID_ACCOUNT, 1_000)
            .unwrap_err()
            .contains("empty"));
        let _ = std::fs::remove_dir_all(empty.parent().unwrap());

        // Relative path refused
        assert!(store_file_request("chunktech", "relative/file.bin", "", VALID_ACCOUNT, 1_000)
            .unwrap_err()
            .contains("full path"));

        // Over 8 MiB refused
        let huge = temp_file("huge", "huge.bin", &vec![1u8; (MAX_FILE_BYTES as usize) + 1]);
        assert!(store_file_request("chunktech", huge.to_str().unwrap(), "", VALID_ACCOUNT, 1_000)
            .unwrap_err()
            .contains("8 MiB"));
        let _ = std::fs::remove_dir_all(huge.parent().unwrap());
    }

    #[test]
    fn point_name_request_builds_one_or_two_steps() {
        let addr = format!("lezchunk:{SAMPLE_HEX}");
        let one = point_name_request("chunktech", "mycat", &addr, SAMPLE_HEX, VALID_ACCOUNT, ACTION_SET_TEXT, 0, "fee", 1_000).unwrap();
        assert_eq!(one["kind"], POINT_NAME);
        assert_eq!(one["steps_total"], 1);
        assert_eq!(one["steps"].as_array().unwrap().len(), 1);
        assert_eq!(one["registry_price"], "0");

        let two = point_name_request("chunktech", "newcat", &addr, SAMPLE_HEX, VALID_ACCOUNT, ACTION_REGISTER_AND_SET, 10_000_000, "fee", 1_000).unwrap();
        assert_eq!(two["steps_total"], 2);
        assert_eq!(two["steps"].as_array().unwrap().len(), 2);
        assert_eq!(two["registry_price"], "10000000");
        assert_eq!(two["term"], "1y");
        assert_eq!(two["steps"][0]["kind"], "register");
        assert_eq!(two["steps"][1]["kind"], "set_text");
    }

    #[test]
    fn parse_store_progress_tracks_pieces_manifest_and_done() {
        let p0 = parse_store_progress("", 16);
        assert_eq!(p0.piece, 0);
        assert_eq!(p0.text, "Storing piece 1 of 16…");

        let mid_log = "{\"event\":\"start\",\"total\":16}\n{\"event\":\"piece\",\"piece\":1,\"total\":16,\"tx\":\"aa\"}\n{\"event\":\"piece\",\"piece\":3,\"total\":16,\"tx\":\"bb\"}\n";
        let p3 = parse_store_progress(mid_log, 16);
        assert_eq!(p3.piece, 3);
        assert_eq!(p3.total, 16);
        assert_eq!(p3.text, "Piece 3 of 16 stored…");
        assert_eq!(p3.tx.as_deref(), Some("bb"));

        let done_log = format!("{mid_log}{{\"event\":\"done\",\"address\":\"lezchunk:{SAMPLE_HEX}\",\"total\":16,\"fee\":\"44800000\"}}\n");
        let pd = parse_store_progress(&done_log, 16);
        assert_eq!(pd.phase, "done");
        assert_eq!(pd.piece, 16);
        assert_eq!(pd.address.as_deref(), Some(format!("lezchunk:{SAMPLE_HEX}").as_str()));
        assert_eq!(pd.fee_spent.as_deref(), Some("44800000"));
        assert_eq!(pd.text, "Stored.");
    }
}
