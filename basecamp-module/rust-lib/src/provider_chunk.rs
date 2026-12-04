//! Wallet Provider SDK requests for ChunkTech (`store_file` and `point_name`).
//!
//! Both kinds use the same store limits, expiry, publisher verification and approval
//! rules as the rest of `provider.rs`, without requiring `request_access` first (the
//! wallet uses its own main public account and names it on the approval sheet):
//!
//! - `store_file` (`propose_store_file(path, mime)`): the wallet reads the file itself
//!   (regular non-empty file, at most 8 MiB), computes piece count, estimated duration
//!   (`"N pieces, about M min"`), and approximate fee (`pieces × 2,800,000` LEZ), and on
//!   approve runs `names chunk put --json` as a job, reporting in-flight/in-block progress
//!   with elapsed time and returning a `lez-chunk` CID (`z…`).
//! - `point_name` (`propose_point_name(name, address)`): checks `name` against the LNS
//!   registry. `address` is a `lez-chunk` CID, `lezchunk:<hex>`, bare hex, or
//!   `pending:<store_request_id>` to start name registration in parallel with an upload.
//!   If this wallet holds the name, one step sets `cid = <CID>` (and clears an old `chunk`
//!   record in the same transaction if present). If the name is free, two steps register it
//!   for 1 year (showing the registry's price) then set `cid = <CID>`. If someone else holds
//!   it, refuses immediately with a plain reason.

use std::path::Path;

use serde_json::{json, Value};

use crate::provider;
use crate::registry;

/// Request kind: store a local file on LEZ via `lez-chunk`.
pub const STORE_FILE: &str = "store_file";

/// Request kind: point an LNS name (registering it first if free) at a `lez-chunk` CID.
pub const POINT_NAME: &str = "point_name";

/// Maximum file size accepted by `store_file` (8 MiB).
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Standard `lez-chunk` piece size in bytes (64 KiB).
pub const PIECE_SIZE: u64 = 65_536;

/// Estimated seconds per piece used before the first piece confirms on chain.
pub const SECONDS_PER_PIECE_ESTIMATE: u64 = 60;

/// Pieces that land in one block: up to 15 are sent at once (about one block of data, 1 MB).
pub const PIECES_PER_BLOCK_ESTIMATE: u64 = 15;

/// Blocks a file of `pieces` takes: its pieces 15 to a block, then one for the manifest.
pub fn estimate_blocks(pieces: u64) -> u64 {
    pieces.div_ceil(PIECES_PER_BLOCK_ESTIMATE) + 1
}

/// Approximate LEZ fee per piece on LEZ testnet (storage + execution gas).
pub const FEE_PER_PIECE: u128 = 2_800_000;

/// Approximate network fees for registering a name publicly (commit + reveal).
pub const REGISTER_NETWORK_FEE_ESTIMATE: u128 = 1_500_000;

/// Approximate network fee for setting a text record on a public name.
pub const SET_TEXT_NETWORK_FEE_ESTIMATE: u128 = 600_000;

/// LNS text record key read by LNS Browser for `lez-chunk` CIDs.
pub const CID_TEXT_KEY: &str = "cid";

/// Legacy LNS text record key from 0.19.9; cleared when `point_name` writes `cid`.
pub const OLD_CHUNK_TEXT_KEY: &str = "chunk";

/// Legacy prefix for `lez-chunk` file addresses (still accepted as input).
pub const ADDRESS_PREFIX: &str = "lezchunk:";

/// Prefix in `propose_point_name(_, address)` that links a name request to a pending/running
/// `store_file` request so name registration runs in parallel with the upload.
pub const PENDING_STORE_PREFIX: &str = "pending:";

/// Binary CIDv1 prefix before the 32-byte manifest transaction hash:
/// `uvarint(1) ‖ uvarint(0x300c01) ‖ uvarint(0x12) ‖ uvarint(32)`.
pub const CID_PREFIX: [u8; 7] = [0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20];

/// Action value when this wallet already holds the name (1 step: set `cid`).
pub const ACTION_SET_TEXT: &str = "set_text";

/// Action value when the name is free (2 steps: register 1 year, then set `cid`).
pub const ACTION_REGISTER_AND_SET: &str = "register_and_set";

/// Maximum filename length in bytes (matches `lez_chunk_core::MAX_FILENAME`).
const MAX_FILENAME: usize = 256;

/// Maximum MIME length in bytes (matches `lez_chunk_core::MAX_MIME`).
const MAX_MIME: usize = 128;

/// Encodes a 32-byte manifest transaction hash as a `lez-chunk` CID:
/// CIDv1, multicodec `0x300c01`, sha2-256 (`0x12`, 32 bytes), multibase base58btc (`z`).
pub fn encode_cid(manifest_tx_hash: &[u8; 32]) -> String {
    let mut raw = [0u8; 39];
    raw[..CID_PREFIX.len()].copy_from_slice(&CID_PREFIX);
    raw[CID_PREFIX.len()..].copy_from_slice(manifest_tx_hash);
    format!("z{}", bs58::encode(raw).into_string())
}

/// Decodes a `lez-chunk` CID (`z…`) into its 32-byte manifest transaction hash.
pub fn decode_cid(cid: &str) -> Result<[u8; 32], String> {
    let trimmed = cid.trim();
    let Some(body) = trimmed.strip_prefix('z') else {
        return Err("expected a base58btc CID starting with 'z'".to_owned());
    };
    if body.is_empty() {
        return Err("empty CID".to_owned());
    }
    let raw = bs58::decode(body)
        .into_vec()
        .map_err(|_| "that CID has an invalid base58btc character".to_owned())?;
    if raw.len() != CID_PREFIX.len() + 32 {
        return Err("that CID is not a lez-chunk CID (wrong length)".to_owned());
    }
    if raw[..CID_PREFIX.len()] != CID_PREFIX {
        return Err("that CID is not a lez-chunk manifest CID (expected CIDv1, codec 0x300c01, sha2-256)".to_owned());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&raw[CID_PREFIX.len()..]);
    Ok(out)
}

/// Returns the linked `store_file` request ID if `raw` is `"pending:<request_id>"`.
pub fn parse_pending_store_ref(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let id = trimmed
        .strip_prefix(PENDING_STORE_PREFIX)
        .or_else(|| trimmed.strip_prefix("request:"))
        .or_else(|| trimmed.strip_prefix("store:"))?;
    let id = id.trim();
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return None;
    }
    Some(id)
}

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

/// Parses a `lez-chunk` CID (`z…`), `lezchunk:<64 hex>`, `0x<64 hex>`, or bare `<64 hex>` address.
/// Returns `(canonical_cid, lower_64_hex)`.
pub fn parse_chunk_address(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('z') {
        let bytes = decode_cid(trimmed)?;
        let hex = registry::hex(&bytes);
        return Ok((encode_cid(&bytes), hex));
    }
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
        return Err("enter a file CID (z…), lezchunk:<64 hex>, or 64 hex characters".to_owned());
    }
    let hex = stripped.to_ascii_lowercase();
    let bytes = registry::unhex(&hex).map_err(|_| "invalid hex digest".to_owned())?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| "expected 32 bytes".to_owned())?;
    Ok((encode_cid(&arr), hex))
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

/// Formats seconds as `m:ss` (e.g. `40` -> `"0:40"`, `125` -> `"2:05"`).
pub fn format_duration(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Estimated upload minutes for `pieces` at 60 s per piece, rounded up.
pub fn estimate_minutes(pieces: u64) -> u64 {
    estimate_blocks(pieces)
        .saturating_mul(SECONDS_PER_PIECE_ESTIMATE)
        .div_ceil(60)
        .max(1)
}

/// Sheet summary for piece count and rough duration: `"N pieces, about M min"`.
pub fn sheet_pieces_note(pieces: u64) -> String {
    let mins = estimate_minutes(pieces);
    let noun = if pieces == 1 { "piece" } else { "pieces" };
    format!("{pieces} {noun}, about {mins} min")
}

/// Estimated remaining seconds: blocks left (15 pieces a block, then the manifest) × seconds
/// per block (60 s before the first piece lands, then as measured).
pub fn estimate_remaining_seconds(in_block: u64, total: u64, elapsed_s: u64) -> u64 {
    let remaining = total.saturating_sub(in_block);
    if remaining == 0 {
        return 0;
    }
    // Counted in blocks (0.19.14): the pieces in flight land together, about one block (60 s)
    // per 15, then the manifest takes one more. Counting 60 s per piece said "8:00 left" for 8
    // pieces that were all about to land in the same block.
    let blocks_left = estimate_blocks(remaining);
    if in_block == 0 {
        return blocks_left
            .saturating_mul(SECONDS_PER_PIECE_ESTIMATE)
            .saturating_sub(elapsed_s)
            .max(30);
    }
    // Measured: seconds per block so far × blocks left.
    let per_block = (elapsed_s / in_block.div_ceil(PIECES_PER_BLOCK_ESTIMATE)).max(1);
    blocks_left.saturating_mul(per_block)
}

/// Plain progress line for a running or finished `store_file` request.
///
/// - Done: `"Stored in N pieces · m:ss"`
/// - Concurrent upload (pieces in flight / in blocks):
///   `"S of N sent · B in a block · m:ss so far"` (with `" · about m:ss left"` while `B < N`)
/// - Sequential / before first send:
///   `"Piece i of N · m:ss so far · about m:ss left"`
pub fn format_store_progress(sent: u64, in_block: u64, total: u64, phase: &str, elapsed_s: u64) -> String {
    let so_far = format_duration(elapsed_s);
    if phase == "done" {
        let noun = if total == 1 { "piece" } else { "pieces" };
        return format!("Stored in {total} {noun} · {so_far}");
    }
    if phase == "manifest" {
        if total > 0 {
            return format!("{total} of {total} sent · {total} in a block · writing manifest · {so_far} so far");
        }
        return format!("Writing manifest · {so_far} so far");
    }
    if total == 0 {
        return format!("Storing file on LEZ · {so_far} so far");
    }
    let left_s = estimate_remaining_seconds(in_block, total, elapsed_s);
    if sent > 0 {
        if in_block < total && left_s > 0 {
            return format!(
                "{sent} of {total} sent · {in_block} in a block · {so_far} so far · about {} left",
                format_duration(left_s)
            );
        }
        return format!("{sent} of {total} sent · {in_block} in a block · {so_far} so far");
    }
    let current = (in_block.saturating_add(1)).min(total);
    if left_s > 0 {
        format!(
            "Piece {current} of {total} · {so_far} so far · about {} left",
            format_duration(left_s)
        )
    } else {
        format!("Piece {current} of {total} · {so_far} so far")
    }
}

/// Shortens a CID for sheet subtitles (e.g. `zz3MgqSM51…VEAxNp`).
pub fn short_cid(cid: &str) -> String {
    if cid.len() <= 20 {
        return cid.to_owned();
    }
    format!("{}…{}", &cid[..10], &cid[cid.len() - 6..])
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
        "estimated_minutes": estimate_minutes(info.pieces),
        "time_note": sheet_pieces_note(info.pieces),
        "mime": info.mime,
        "fee_estimate": info.fee_estimate.to_string(),
        "fee_note": format!("about {} LEZ", grouped_u128(info.fee_estimate)),
        "account": account,
    }))
}

/// Builds a `point_name` request from a checked LNS name, CID (or `pending_store_id` for a
/// parallel upload), ownership action (`ACTION_SET_TEXT` or `ACTION_REGISTER_AND_SET`),
/// whether an old `chunk` record will be cleared in the same transaction, and 1-year price.
#[allow(clippy::too_many_arguments)]
pub fn point_name_request(
    app: &str,
    name: &str,
    cid: &str,
    hex: &str,
    paying_account: &str,
    action: &str,
    reg_price: u128,
    reg_mode: &str,
    clear_old_chunk: bool,
    store_request: Option<&str>,
    now: u64,
) -> Result<Value, String> {
    let app = provider::app_name(app)?;
    let (private, id) = provider::account_ref(paying_account)?;
    let account = provider::account_written(private, &id);
    let set_detail = if store_request.is_some() && cid.is_empty() {
        if clear_old_chunk {
            format!(
                "Set text record {CID_TEXT_KEY} to the file's CID once uploaded, and clear old {OLD_CHUNK_TEXT_KEY} record (same transaction)."
            )
        } else {
            format!("Set text record {CID_TEXT_KEY} to the file's CID once uploaded.")
        }
    } else {
        let shown = short_cid(cid);
        if clear_old_chunk {
            format!(
                "Set text record {CID_TEXT_KEY} = {shown} and clear old {OLD_CHUNK_TEXT_KEY} record (same transaction)"
            )
        } else {
            format!("Set text record {CID_TEXT_KEY} = {shown}")
        }
    };
    let steps = if action == ACTION_REGISTER_AND_SET {
        let price_label = if reg_mode == "deposit" {
            format!("{} LEZ refundable deposit", grouped_u128(reg_price))
        } else if reg_price > 0 {
            format!("{} LEZ (1 year)", grouped_u128(reg_price))
        } else {
            "0 LEZ (1 year)".to_owned()
        };
        let reg_detail = if store_request.is_some() && cid.is_empty() {
            format!(
                "Registry price: {price_label}; runs in parallel while your file uploads (~5 min commit-reveal)."
            )
        } else {
            format!("Registry price: {price_label}; waits ~5 min between commit and reveal.")
        };
        json!([
            {
                "step": 1,
                "kind": "register",
                "title": format!("Register {name}.lez (1 year)"),
                "detail": reg_detail,
                "price": reg_price.to_string(),
                "fee_estimate": REGISTER_NETWORK_FEE_ESTIMATE.to_string(),
                "fee_note": format!("about {} LEZ network fees", grouped_u128(REGISTER_NETWORK_FEE_ESTIMATE)),
            },
            {
                "step": 2,
                "kind": "set_text",
                "title": format!("Point {name}.lez at the file"),
                "detail": set_detail,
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
                "detail": set_detail,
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
        "address": cid,
        "cid": cid,
        "hex": hex,
        "clear_old_chunk": clear_old_chunk,
        "store_request": store_request,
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

/// CLI arguments for setting `cid = <CID>` on `name`, clearing an old `chunk` text record in the
/// same transaction (`names profile --cid=<cid> --clear=chunk -- <name>`) when `clear_old_chunk` is true.
pub fn set_cid_text_args(name: &str, cid: &str, clear_old_chunk: bool) -> Vec<String> {
    if clear_old_chunk {
        vec![
            "profile".to_owned(),
            format!("--cid={cid}"),
            format!("--clear={OLD_CHUNK_TEXT_KEY}"),
            "--".to_owned(),
            name.to_owned(),
        ]
    } else {
        vec![
            "set-text".to_owned(),
            "--".to_owned(),
            name.to_owned(),
            CID_TEXT_KEY.to_owned(),
            cid.to_owned(),
        ]
    }
}

/// Parsed progress from `names chunk put --json`'s output log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreProgress {
    pub sent: u64,
    pub in_block: u64,
    pub piece: u64,
    pub total: u64,
    pub phase: String,
    pub text: String,
    pub tx: Option<String>,
    pub cid: Option<String>,
    pub hash: Option<String>,
    pub address: Option<String>,
    pub manifest: Option<String>,
    pub fee_spent: Option<String>,
}

/// Parses JSON progress lines emitted by `names chunk put --json`.
pub fn parse_store_progress(log: &str, expected_total: u64, elapsed_s: u64) -> StoreProgress {
    let mut sent = 0u64;
    let mut in_block = 0u64;
    let mut piece = 0u64;
    let mut total = expected_total;
    let mut phase = "pieces".to_owned();
    let mut tx: Option<String> = None;
    let mut cid: Option<String> = None;
    let mut hash: Option<String> = None;
    let mut fee_spent: Option<String> = None;

    for line in log.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        match value["event"].as_str() {
            Some("start") => {
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                }
            }
            Some("sent") => {
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                }
                if let Some(s) = value["sent"].as_u64() {
                    sent = sent.max(s);
                }
                if let Some(b) = value["in_block"].as_u64() {
                    in_block = in_block.max(b);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                }
            }
            Some("piece") => {
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                }
                if let Some(b) = value["in_block"].as_u64() {
                    in_block = in_block.max(b);
                    piece = piece.max(b);
                } else if let Some(p) = value["piece"].as_u64() {
                    in_block = in_block.max(p);
                    piece = piece.max(p);
                }
                if let Some(s) = value["sent"].as_u64() {
                    sent = sent.max(s);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                }
            }
            Some("manifest") => {
                phase = "manifest".to_owned();
                if total > 0 {
                    in_block = in_block.max(total);
                    piece = piece.max(total);
                    sent = sent.max(total);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                    hash = Some(h.to_owned());
                }
            }
            Some("done") => {
                phase = "done".to_owned();
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                    in_block = t;
                    piece = t;
                    sent = t;
                }
                let raw_addr = value["cid"]
                    .as_str()
                    .or_else(|| value["address"].as_str())
                    .or_else(|| value["hash"].as_str())
                    .or_else(|| value["manifest"].as_str());
                if let Some(addr) = raw_addr {
                    if let Ok((canonical_cid, hex)) = parse_chunk_address(addr) {
                        cid = Some(canonical_cid);
                        hash = Some(hex.clone());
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

    let text = format_store_progress(sent, in_block, total, &phase, elapsed_s);

    StoreProgress {
        sent,
        in_block,
        piece,
        total,
        phase,
        text,
        tx,
        address: cid.clone(),
        manifest: hash.clone(),
        cid,
        hash,
        fee_spent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_ACCOUNT: &str = "Public/G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE";
    const VECTOR_HEX: &str = "582c077edf5fa6cef0ae8fcb53d6784d45f26560fff9a1d2003dfb6b802509e5";
    const VECTOR_CID: &str = "zz3MgqSM51NLftJAXR78DJxXHjVKvugoDyb1fcqPqWemgNZVEAxNp";

    fn temp_file(tag: &str, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("names-chunk-provider-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn cid_matches_pinned_vector_and_parse_accepts_all_three_forms() {
        let bytes: [u8; 32] = registry::unhex(VECTOR_HEX).unwrap().try_into().unwrap();
        assert_eq!(encode_cid(&bytes), VECTOR_CID);
        assert_eq!(decode_cid(VECTOR_CID).unwrap(), bytes);

        assert_eq!(
            parse_chunk_address(VECTOR_CID).unwrap(),
            (VECTOR_CID.to_owned(), VECTOR_HEX.to_owned())
        );
        assert_eq!(
            parse_chunk_address(&format!("LEZCHUNK:{}", VECTOR_HEX.to_ascii_uppercase())).unwrap(),
            (VECTOR_CID.to_owned(), VECTOR_HEX.to_owned())
        );
        assert_eq!(
            parse_chunk_address(VECTOR_HEX).unwrap(),
            (VECTOR_CID.to_owned(), VECTOR_HEX.to_owned())
        );
        assert_eq!(
            parse_chunk_address(&format!("0x{VECTOR_HEX}")).unwrap(),
            (VECTOR_CID.to_owned(), VECTOR_HEX.to_owned())
        );
        assert!(parse_chunk_address("lezchunk:1234").is_err());
        assert!(parse_chunk_address("z1234").is_err());
        assert!(parse_chunk_address("not-a-chunk").is_err());
    }

    #[test]
    fn pending_store_ref_parses_only_safe_ids() {
        assert_eq!(parse_pending_store_ref("pending:abc123"), Some("abc123"));
        assert_eq!(parse_pending_store_ref("  pending:deadbeef  "), Some("deadbeef"));
        assert_eq!(parse_pending_store_ref("pending:"), None);
        assert_eq!(parse_pending_store_ref("pending:../bad"), None);
        assert_eq!(parse_pending_store_ref(VECTOR_CID), None);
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
    fn store_file_request_computes_pieces_time_and_fee_and_enforces_limits() {
        // 2 pieces (65536 + 1 bytes) -> fee estimate 2 * 2,800,000 = 5,600,000, ~2 min
        let file = temp_file("two", "photo.png", &vec![42u8; 65_537]);
        let req = store_file_request("chunktech", file.to_str().unwrap(), "", VALID_ACCOUNT, 1_000).unwrap();
        assert_eq!(req["kind"], STORE_FILE);
        assert_eq!(req["filename"], "photo.png");
        assert_eq!(req["size"], 65_537);
        assert_eq!(req["pieces"], 2);
        assert_eq!(req["estimated_minutes"], 2);
        assert_eq!(req["time_note"], "2 pieces, about 2 min");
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
    fn point_name_request_sets_cid_and_optionally_clears_old_chunk() {
        let one = point_name_request(
            "chunktech",
            "mycat",
            VECTOR_CID,
            VECTOR_HEX,
            VALID_ACCOUNT,
            ACTION_SET_TEXT,
            0,
            "fee",
            true,
            None,
            1_000,
        )
        .unwrap();
        assert_eq!(one["kind"], POINT_NAME);
        assert_eq!(one["steps_total"], 1);
        assert_eq!(one["cid"], VECTOR_CID);
        assert_eq!(one["clear_old_chunk"], true);
        assert!(one["steps"][0]["detail"].as_str().unwrap().contains("cid ="));
        assert!(one["steps"][0]["detail"].as_str().unwrap().contains("clear old chunk"));

        assert_eq!(
            set_cid_text_args("mycat", VECTOR_CID, true),
            vec![
                "profile".to_owned(),
                format!("--cid={VECTOR_CID}"),
                "--clear=chunk".to_owned(),
                "--".to_owned(),
                "mycat".to_owned(),
            ]
        );
        assert_eq!(
            set_cid_text_args("mycat", VECTOR_CID, false),
            vec![
                "set-text".to_owned(),
                "--".to_owned(),
                "mycat".to_owned(),
                "cid".to_owned(),
                VECTOR_CID.to_owned(),
            ]
        );

        let two = point_name_request(
            "chunktech",
            "newcat",
            "",
            "",
            VALID_ACCOUNT,
            ACTION_REGISTER_AND_SET,
            10_000_000,
            "fee",
            false,
            Some("store-req-1"),
            1_000,
        )
        .unwrap();
        assert_eq!(two["steps_total"], 2);
        assert_eq!(two["store_request"], "store-req-1");
        assert_eq!(two["registry_price"], "10000000");
        assert_eq!(two["term"], "1y");
        assert_eq!(two["steps"][0]["kind"], "register");
        assert_eq!(two["steps"][1]["kind"], "set_text");
        assert!(two["steps"][0]["detail"].as_str().unwrap().contains("parallel"));
    }

    #[test]
    fn progress_lines_report_in_flight_in_block_and_time() {
        assert_eq!(sheet_pieces_note(1), "1 piece, about 2 min");
        assert_eq!(sheet_pieces_note(4), "4 pieces, about 2 min");
        assert_eq!(sheet_pieces_note(70), "70 pieces, about 6 min");
        // 8 pieces all sent, none in a block yet at 0:13: two blocks left, not 8 minutes.
        assert_eq!(estimate_remaining_seconds(0, 8, 13), 107);

        // Before first send: two blocks (pieces, then manifest) of about 60 s
        let p0 = parse_store_progress("", 2, 10);
        assert_eq!(p0.text, "Piece 1 of 2 · 0:10 so far · about 1:50 left");

        // Concurrent: 2 of 2 sent, 1 in a block at 0:40 -> 40 s a block, 2 blocks left -> about 1:20
        let log = "{\"event\":\"start\",\"total\":2}\n\
                   {\"event\":\"sent\",\"piece\":1,\"total\":2,\"sent\":1,\"in_block\":0,\"tx\":\"aa\"}\n\
                   {\"event\":\"sent\",\"piece\":2,\"total\":2,\"sent\":2,\"in_block\":0,\"tx\":\"bb\"}\n\
                   {\"event\":\"piece\",\"piece\":1,\"total\":2,\"sent\":2,\"in_block\":1,\"tx\":\"aa\"}\n";
        let mid = parse_store_progress(log, 2, 40);
        assert_eq!(mid.sent, 2);
        assert_eq!(mid.in_block, 1);
        assert_eq!(mid.text, "2 of 2 sent · 1 in a block · 0:40 so far · about 1:20 left");

        // Done: CID + hash + elapsed time
        let done_log = format!(
            "{log}{{\"event\":\"done\",\"cid\":\"{VECTOR_CID}\",\"hash\":\"{VECTOR_HEX}\",\"total\":2,\"fee\":\"5600000\"}}\n"
        );
        let pd = parse_store_progress(&done_log, 2, 75);
        assert_eq!(pd.phase, "done");
        assert_eq!(pd.cid.as_deref(), Some(VECTOR_CID));
        assert_eq!(pd.address.as_deref(), Some(VECTOR_CID));
        assert_eq!(pd.hash.as_deref(), Some(VECTOR_HEX));
        assert_eq!(pd.fee_spent.as_deref(), Some("5600000"));
        assert_eq!(pd.text, "Stored in 2 pieces · 1:15");
    }
}
