//! Wallet Provider SDK requests for ChunkTech (`store_file`, `store_folder`, and `point_name`).
//!
//! All three kinds use the same store limits, expiry, publisher verification and approval
//! rules as the rest of `provider.rs`, without requiring `request_access` first (the
//! wallet uses its own main public account and names it on the approval sheet):
//!
//! - `store_file` (`propose_store_file(path, mime)`): the wallet reads the file itself
//!   (regular non-empty file, at most 128 MiB) and asks the names CLI for its plan
//!   (`names chunk put --dry-run --json`: zstd when that saves at least 5%, the stored size, the
//!   piece count and the fee: `about` what it will be charged and `at most` what it can be),
//!   shows the estimated duration (`"N pieces, about M min"`), the fee (`"about X LEZ, at most Y
//!   LEZ"`) and, when compressed, `"compressed: X → Y"`; without a plan it shows the uncompressed
//!   pieces and a rough guess ([`rough_fee`], said so, never called a maximum). On approve it runs `names chunk put --json` as a job (the CLI compresses the same
//!   way and writes to the network's lez-chunk program), reporting in-flight/in-block progress
//!   with elapsed time and returning a `lez-chunk` CID (`z…`).
//! - `store_folder` (`propose_store_folder(path)`): the wallet walks a local folder itself
//!   (regular files only, skipping dotfiles and symlinks; capped at 64 files, 128 MiB per file,
//!   128 MiB total, depth 32), asks the CLI for the whole folder's plan in one call (`names chunk
//!   plan --json`: each file compressed when that helps, the links lists sized from the names,
//!   the fee about and at most; a rough guess without it), shows one approval sheet with file
//!   count, total pieces, estimated time, compression and the fee, and on approve runs one job that stores every file in order via
//!   `names chunk put --json`, then writes and stores each folder's `# lns-links/1` list
//!   (`text/vnd.logos.lns-links`) innermost first, returning the root list's `lez-chunk` CID.
//! - `point_name` (`propose_point_name(name, address)`): checks `name` against the LNS
//!   registry. `address` is a `lez-chunk` CID, `lezchunk:<hex>`, bare hex, or
//!   `pending:<store_request_id>` to start name registration in parallel with an upload.
//!   If this wallet holds the name, one step sets `cid = <CID>` (and clears an old `chunk`
//!   record in the same transaction if present). If the name is free, two steps register it
//!   for 1 year (showing the registry's price) then set `cid = <CID>`. If someone else holds
//!   it, refuses immediately with a plain reason.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::cli;
use crate::provider;
use crate::registry;

/// Request kind: store a local file on LEZ via `lez-chunk`.
pub const STORE_FILE: &str = "store_file";

/// Request kind: store a local folder (files + `# lns-links/1` lists) on LEZ via `lez-chunk`.
pub const STORE_FOLDER: &str = "store_folder";

/// Request kind: point an LNS name (registering it first if free) at a `lez-chunk` CID.
pub const POINT_NAME: &str = "point_name";

/// Maximum file size accepted by `store_file` and per file in `store_folder` (128 MiB, as the
/// gateway and LNS Browser 0.5.10 read; 0.21.17, was 8 MiB). 2,048 pieces of 64 KiB, half of
/// `lez_chunk_core::MAX_PIECES`. The names tool holds the file, its pieces and its zstd form in
/// memory while it stores it (about 400 MB at this size).
pub const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// Maximum regular files accepted by `store_folder`.
pub const MAX_FOLDER_FILES: usize = 64;

/// Maximum total file bytes accepted by `store_folder` (128 MiB; 0.21.17, was 32 MiB).
pub const MAX_FOLDER_BYTES: u64 = 128 * 1024 * 1024;

/// A size limit in words (`128 MiB`).
pub fn mib(bytes: u64) -> String {
    format!("{} MiB", bytes / (1024 * 1024))
}

/// Maximum subfolder nesting depth accepted by `store_folder` (matches `lns-links/1`).
pub const MAX_FOLDER_DEPTH: usize = 32;

/// First line of every per-folder LNS links list (`# lns-links/1`).
pub const LINKS_HEADER: &str = "# lns-links/1";

/// Content type for `lns-links/1` folder lists (matches LNS Browser's `LINKS_CONTENT_TYPE`).
pub const LINKS_CONTENT_TYPE: &str = "text/vnd.logos.lns-links";

/// Maximum size of a links list in bytes (matches LNS Browser's `MAX_LINKS_LIST_BYTES`).
pub const MAX_LINKS_LIST_BYTES: usize = 2 * 1024 * 1024;

/// Default index filename in `lns-links/1`.
pub const DEFAULT_INDEX: &str = "index.html";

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

/// The lowest base fee LEZ charges (both resources): what a fee guessed without the network
/// is priced at.
pub const MIN_BASE_FEE: u128 = 8;

/// A rough fee for storing `size` bytes uncompressed in 64 KiB pieces, at the lowest base fees,
/// used only when the names CLI gave no plan (it reads the real fees and compresses). The
/// CLI's model of the version 2 program (`names chunk`, from testnet receipts of 2026-12-07):
/// a piece bills its bytes + 485 and runs 5,050 + 1.525 cycles a byte; a manifest bills about
/// 600 + 32 bytes a piece and runs 7,900 + 400 cycles a piece. Not a maximum: never shown as one.
pub fn rough_fee(size: u64) -> u128 {
    let pieces = size.div_ceil(PIECE_SIZE).max(1);
    let piece = |len: u64| u128::from(len + 485 + 5_050 + (len * 61).div_ceil(40));
    let full = size / PIECE_SIZE;
    let rest = size % PIECE_SIZE;
    let mut units = u128::from(full) * piece(PIECE_SIZE);
    if rest > 0 {
        units += piece(rest);
    }
    units += u128::from(600 + 32 * pieces + 7_900 + 400 * pieces);
    units * MIN_BASE_FEE
}

/// The sheet's fee line: `"about X LEZ, at most Y LEZ"` when the CLI says how high it can go,
/// else `"about X LEZ"`.
pub fn fee_note(about: u128, at_most: Option<u128>) -> String {
    match at_most {
        Some(most) if most > about => format!("about {} LEZ, at most {} LEZ", grouped_u128(about), grouped_u128(most)),
        _ => format!("about {} LEZ", grouped_u128(about)),
    }
}

/// The fee line without the CLI's plan: a rough guess, said so.
pub fn rough_fee_note(fee: u128) -> String {
    format!("about {} LEZ (a rough guess: the network's fees weren't read)", grouped_u128(fee))
}

/// How long `propose_store_file` / `propose_store_folder` wait for the CLI's plan (`names chunk
/// put --dry-run --json`, `names chunk plan --json`) before showing a rough guess instead
/// (ChunkTech gives the whole call 30 s).
pub const PLAN_PATIENCE: Duration = Duration::from_secs(20);

/// Approximate network fees for registering a name publicly (commit + reveal).
pub const REGISTER_NETWORK_FEE_ESTIMATE: u128 = 1_500_000;

/// Approximate network fee for setting a text record on a public name.
pub const SET_TEXT_NETWORK_FEE_ESTIMATE: u128 = 600_000;

/// Approximate network fee reserved in the proof for setting a text record on a private name.
pub const PRIVATE_SET_TEXT_NETWORK_FEE_ESTIMATE: u128 = 5_400_000;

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
    decode_local_path(raw, "choose a file to store on LEZ")
}

fn decode_local_path(raw: &str, empty_err: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(empty_err.to_owned());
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
/// How an upload's line starts while it is paused between batches so that a Send (or a
/// registration step) from the same account goes first (0.21.16).
pub const PAUSED_FOR_SEND: &str = "Paused for your Send";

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

/// Reads and validates a local file for `store_file`: absolute regular file, non-empty, ≤ 128 MiB.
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
        return Err(format!("that file is larger than the {} limit", mib(MAX_FILE_BYTES)));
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
    let fee_estimate = rough_fee(size);
    Ok(FileCheck { path: decoded, filename, size, pieces, mime, fee_estimate })
}

/// What the names CLI plans for a file (`names chunk put --dry-run --json`, event `dry_run`):
/// whether it compresses, what it stores, and the fee estimate with piece 0 simulated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkPlan {
    /// Size of the file itself.
    pub original_size: u64,
    /// Bytes stored on LEZ (the zstd stream when compressed).
    pub stored_size: u64,
    /// Pieces stored.
    pub pieces: u64,
    pub compressed: bool,
    /// Manifest version (1 or 2).
    pub version: u64,
    /// The fee expected for every piece and the manifest, in LEZ.
    pub fee: u128,
    /// The most it can be charged (`estimated_total_fee_at_most`, CLI 0.20.5 on; `None` from
    /// an older CLI).
    pub fee_at_most: Option<u128>,
}

/// CLI arguments for `names chunk put --dry-run --json` (the plan; nothing is sent).
pub fn chunk_plan_args(account: &str, mime: &str, file_path: &str) -> Vec<String> {
    vec![
        "chunk".to_owned(),
        "put".to_owned(),
        "--from".to_owned(),
        account.to_owned(),
        "--mime".to_owned(),
        mime.to_owned(),
        "--dry-run".to_owned(),
        "--json".to_owned(),
        "--".to_owned(),
        file_path.to_owned(),
    ]
}

/// The plan in `names chunk put --dry-run --json`'s output, if it printed one (a CLI from
/// before format v2 prints no `stored_size`: no plan).
pub fn parse_chunk_plan(output: &str) -> Option<ChunkPlan> {
    output.lines().map(str::trim).filter(|l| l.starts_with('{')).find_map(|line| {
        let value: Value = serde_json::from_str(line).ok()?;
        if value["event"] != "dry_run" {
            return None;
        }
        Some(ChunkPlan {
            original_size: value["original_size"].as_u64()?,
            stored_size: value["stored_size"].as_u64()?,
            pieces: value["total"].as_u64().filter(|n| *n > 0)?,
            compressed: value["compressed"].as_bool()?,
            version: value["version"].as_u64()?,
            fee: value["estimated_total_fee"].as_str()?.parse().ok()?,
            fee_at_most: value["estimated_total_fee_at_most"].as_str().and_then(|n| n.parse().ok()),
        })
    })
}

/// Asks the names CLI for the plan of `path` (at most [`PLAN_PATIENCE`]); `None` when it can't
/// give one (an older CLI, no chain, a timeout).
pub fn run_chunk_plan(setup: &cli::Setup, bare_account: &str, info: &FileCheck) -> Option<ChunkPlan> {
    let output = cli::run_text(setup, chunk_plan_args(bare_account, &info.mime, &info.path), PLAN_PATIENCE).ok()?;
    parse_chunk_plan(&output).filter(|plan| plan.original_size == info.size)
}

/// `"compressed: 731.0 KiB → 84.8 KiB"` (the file's size, then what is stored).
pub fn compress_note(original_size: u64, stored_size: u64) -> String {
    format!("compressed: {} → {}", format_size(original_size), format_size(stored_size))
}

/// Bytes as `"512 bytes"`, `"84.8 KiB"` or `"1.5 MiB"`.
pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Builds a `store_file` request after inspecting the file on disk. With the CLI's `plan`, the
/// pieces, time and fee (about and at most) are what will be stored (compressed or not);
/// without one, the uncompressed pieces and a rough guess at the fee. `raw_pieces` is what the file is uncut,
/// checked again on approve.
pub fn store_file_request(
    app: &str,
    raw_path: &str,
    raw_mime: &str,
    paying_account: &str,
    now: u64,
    plan: Option<&ChunkPlan>,
) -> Result<Value, String> {
    let app = provider::app_name(app)?;
    let info = inspect_file(raw_path, raw_mime)?;
    let sha256 = sha256_file(Path::new(&info.path), info.size)?;
    let (private, id) = provider::account_ref(paying_account)?;
    if private {
        return Err("storing files on LEZ pays from your main public account".to_owned());
    }
    let account = provider::account_written(false, &id);
    let plan = plan.filter(|plan| plan.original_size == info.size);
    let pieces = plan.map_or(info.pieces, |plan| plan.pieces);
    let (fee, fee_note) = match plan {
        Some(plan) => (plan.fee, fee_note(plan.fee, plan.fee_at_most)),
        None => (info.fee_estimate, rough_fee_note(info.fee_estimate)),
    };
    let mut request = json!({
        "id": crate::registry::hex(&crate::registry::fresh_bytes::<16>()?),
        "app": app,
        "kind": STORE_FILE,
        "state": "pending",
        "created": now,
        "expires": now.saturating_add(provider::PENDING_FOR_MS),
        "path": info.path,
        "sha256": sha256,
        "filename": info.filename,
        "size": info.size,
        "pieces": pieces,
        "raw_pieces": info.pieces,
        "estimated_minutes": estimate_minutes(pieces),
        "time_note": sheet_pieces_note(pieces),
        "mime": info.mime,
        "fee_estimate": fee.to_string(),
        "fee_note": fee_note,
        "account": account,
    });
    if let Some(plan) = plan {
        if let Some(most) = plan.fee_at_most {
            request["fee_at_most"] = json!(most.to_string());
        }
        request["stored_size"] = json!(plan.stored_size);
        request["compressed"] = json!(plan.compressed);
        if plan.compressed {
            request["compress_note"] = json!(compress_note(plan.original_size, plan.stored_size));
        }
    }
    Ok(request)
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

/// Updates a `point_name` `ACTION_SET_TEXT` view's fee fields when the holding account is private.
pub fn apply_private_set_text_fee(request: &mut Value) {
    let fee = PRIVATE_SET_TEXT_NETWORK_FEE_ESTIMATE;
    request["network_fee_estimate"] = json!(fee.to_string());
    request["fee_estimate"] = json!(fee.to_string());
    request["fee_note"] = json!(format!("about {} LEZ", grouped_u128(fee)));
    if let Some(step0) = request["steps"]
        .as_array_mut()
        .and_then(|steps| steps.first_mut())
    {
        step0["fee_estimate"] = json!(fee.to_string());
        step0["fee_note"] = json!(format!(
            "about {} LEZ network fee (private transaction)",
            grouped_u128(fee)
        ));
    }
}

/// CLI arguments for `names chunk put --json`.
pub fn chunk_put_args(
    account: &str,
    mime: &str,
    state_path: &Path,
    file_path: &str,
    max_fee: Option<u128>,
) -> Vec<String> {
    let mut args = vec![
        "chunk".to_owned(),
        "put".to_owned(),
        "--from".to_owned(),
        account.to_owned(),
        "--mime".to_owned(),
        mime.to_owned(),
        "--state".to_owned(),
        state_path.display().to_string(),
        "--json".to_owned(),
    ];
    if let Some(cap) = max_fee {
        args.push("--max-fee".to_owned());
        args.push(cap.to_string());
    }
    args.push("--".to_owned());
    args.push(file_path.to_owned());
    args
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

/// CLI arguments for step 1 of `point_name`'s registration alone (`register --owner <id>
/// --term=1y --commit-only`): the commitment, then the job ends. Step 2 is
/// [`register_public_args`] once the commitment is old enough, which resumes it and reveals,
/// so nothing holds the wallet during the wait between (0.21.16).
pub fn register_commit_args(owner_bare: &str, name: &str) -> Vec<String> {
    vec![
        "register".to_owned(),
        format!("--owner={owner_bare}"),
        "--term=1y".to_owned(),
        "--commit-only".to_owned(),
        "--".to_owned(),
        name.to_owned(),
    ]
}

/// The chain time (ms) a `register --commit-only` run said its reveal may be sent from
/// (`reveal-ready-at <ms>`), from its log.
pub fn reveal_ready_at(log: &str) -> Option<u64> {
    log.lines().rev().find_map(|line| line.trim().strip_prefix("reveal-ready-at ")?.trim().parse().ok())
}

/// How long after a commitment is made its reveal is due, when its log didn't say: the public
/// commitment age (5 minutes) and a block. (Tests' stand-in CLIs say nothing: at once.)
#[cfg(not(test))]
pub const REVEAL_DUE_FALLBACK_MS: u64 = 6 * 60 * 1000;
#[cfg(test)]
pub const REVEAL_DUE_FALLBACK_MS: u64 = 0;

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
    // Paused between batches for a Send or a registration step from the same account (0.21.16).
    let mut paused = false;

    for line in log.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        let event = value["event"].as_str();
        paused = match event {
            Some("paused") => true,
            Some("resumed" | "sent" | "piece" | "manifest" | "done") => false,
            _ => paused,
        };
        match event {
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

    let mut text = format_store_progress(sent, in_block, total, &phase, elapsed_s);
    if paused && phase != "done" {
        text = format!("{PAUSED_FOR_SEND} · {text}");
    }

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

// ── Folder publishing (`store_folder` + `# lns-links/1`) ────────────────────────────────

/// Whether `c` is a control, BiDi override/isolate, or zero-width character rejected in segment names.
pub fn is_bidi_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Validates a single `lns-links/1` path segment (file or folder name):
/// 1..=255 bytes, not `.` or `..`, no whitespace, `/`, `\`, `?`, `#`, `<`, `>`, `"`, `'`,
/// BiDi overrides/isolates, or control characters (mirrors `browser-links.rs`).
pub fn is_valid_segment_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 255 || name == "." || name == ".." {
        return false;
    }
    !name.chars().any(|c| {
        is_bidi_or_control(c)
            || c.is_whitespace()
            || matches!(c, '/' | '\\' | '?' | '#' | '<' | '>' | '"' | '\'')
    })
}

/// Validates a 64-char ASCII hex SHA-256 digest.
pub fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Entry kind inside a per-folder `# lns-links/1` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    File,
    Dir,
}

/// One entry in a per-folder `# lns-links/1` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEntry {
    pub name: String,
    pub kind: LinkKind,
    pub cid: String,
    pub sha256: Option<String>,
}

/// Formats one folder's `# lns-links/1` list, matching LNS Browser's `format_links_list`
/// byte-for-byte:
/// - Line 1: `# lns-links/1`
/// - Optional `# title <clean>`
/// - Optional `# index <name>` (when `index` is `Some(s)` and non-empty)
/// - Entries sorted by `entry.name` (without trailing `/`), each `<name>[/] <cid>[ <sha256>]`
/// - Trailing `\n`.
pub fn format_links_list(
    entries: &[LinkEntry],
    index: Option<&str>,
    title: Option<&str>,
) -> Result<String, String> {
    let mut out = vec![LINKS_HEADER.to_owned()];
    if let Some(t) = title {
        let clean: String = t
            .replace(['\r', '\n', '\t'], " ")
            .trim()
            .chars()
            .take(200)
            .collect();
        if clean.chars().any(char::is_control) {
            return Err("title contains control characters".to_owned());
        }
        if !clean.is_empty() {
            out.push(format!("# title {clean}"));
        }
    }
    if let Some(idx) = index {
        if !idx.is_empty() {
            if !is_valid_segment_name(idx) {
                return Err(format!("invalid index name '{idx}'"));
            }
            out.push(format!("# index {idx}"));
        }
    }

    let mut sorted: BTreeMap<String, LinkEntry> = BTreeMap::new();
    for entry in entries {
        if !is_valid_segment_name(&entry.name) {
            return Err(format!("invalid entry name '{}'", entry.name));
        }
        decode_cid(&entry.cid).map_err(|why| format!("invalid CID for '{}': {why}", entry.name))?;
        if let Some(ref sha) = entry.sha256 {
            if !is_valid_sha256(sha) {
                return Err(format!("invalid SHA-256 for '{}'", entry.name));
            }
        }
        if sorted.contains_key(&entry.name) {
            return Err(format!("duplicate entry '{}'", entry.name));
        }
        sorted.insert(entry.name.clone(), entry.clone());
    }

    for entry in sorted.values() {
        let suffix = if entry.kind == LinkKind::Dir { "/" } else { "" };
        let mut line = format!("{}{} {}", entry.name, suffix, entry.cid);
        if let Some(ref sha) = entry.sha256 {
            if !sha.is_empty() {
                line.push(' ');
                line.push_str(&sha.to_ascii_lowercase());
            }
        }
        out.push(line);
    }

    let text = format!("{}\n", out.join("\n"));
    if text.len() > MAX_LINKS_LIST_BYTES {
        return Err("links list exceeds the 2 MiB size limit".to_owned());
    }
    Ok(text)
}

/// One regular file inside a folder scheduled for `store_folder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderFile {
    /// Relative path inside the root folder using `/` (e.g. `"index.html"` or `"docs/intro.html"`).
    pub rel_path: String,
    /// Relative parent directory inside the root folder (`""` for root, `"docs"` for `"docs/intro.html"`).
    pub dir_rel: String,
    /// Single segment filename (e.g. `"intro.html"`).
    pub name: String,
    /// Absolute path on disk.
    pub abs_path: String,
    /// File size in bytes (1..=MAX_FILE_BYTES).
    pub size: u64,
    /// ChunkTech piece count (`size.div_ceil(PIECE_SIZE)`).
    pub pieces: u64,
    /// Guessed MIME type.
    pub mime: String,
    /// SHA-256 hex digest of the file's content when inspected.
    pub sha256: String,
}

/// Metadata checked from disk for `store_folder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCheck {
    pub path: String,
    pub folder_name: String,
    /// All regular files to upload, in deterministic relative-path order.
    pub files: Vec<FolderFile>,
    /// All directories needing a `# lns-links/1` list, ordered innermost first (root `""` last).
    pub dirs: Vec<String>,
    pub total_size: u64,
    /// Sum of file pieces plus 1 piece per directory links list.
    pub total_pieces: u64,
    pub estimated_minutes: u64,
    pub fee_estimate: u128,
    pub has_index: bool,
    pub skipped_symlinks: u64,
    /// SHA-256 hex digest of the inspected file list (rel_path + size) for change detection at approval.
    pub plan_digest: String,
}

/// Sheet summary for a folder upload: `"N files, P pieces, about M min"`.
pub fn sheet_folder_note(file_count: u64, total_pieces: u64, estimated_minutes: u64) -> String {
    let f_noun = if file_count == 1 { "file" } else { "files" };
    let p_noun = if total_pieces == 1 { "piece" } else { "pieces" };
    format!("{file_count} {f_noun}, {total_pieces} {p_noun}, about {estimated_minutes} min")
}

fn dir_depth(dir_rel: &str) -> usize {
    if dir_rel.is_empty() {
        0
    } else {
        dir_rel.bytes().filter(|&b| b == b'/').count() + 1
    }
}

fn parent_dir_rel(dir_rel: &str) -> &str {
    dir_rel.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn dir_segment_name(dir_rel: &str) -> &str {
    dir_rel.rsplit_once('/').map_or(dir_rel, |(_, name)| name)
}

fn walk_folder(
    dir: &Path,
    dir_rel: &str,
    depth: usize,
    files: &mut Vec<FolderFile>,
    total_size: &mut u64,
    skipped_symlinks: &mut u64,
) -> Result<(), String> {
    let read_dir = std::fs::read_dir(dir).map_err(|_| {
        if dir_rel.is_empty() {
            "that folder couldn't be read".to_owned()
        } else {
            format!("folder '{dir_rel}' couldn't be read")
        }
    })?;

    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|_| "couldn't read an entry in that folder".to_owned())?;
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            return Err("a file or subfolder name in that folder isn't valid UTF-8".to_owned());
        };
        if name.starts_with('.') {
            continue;
        }
        entries.push((name.to_owned(), entry.path()));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, entry_path) in entries {
        let meta = std::fs::symlink_metadata(&entry_path)
            .map_err(|_| format!("couldn't read metadata for '{name}'"))?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            *skipped_symlinks = skipped_symlinks.saturating_add(1);
            continue;
        }
        let rel = if dir_rel.is_empty() {
            name.clone()
        } else {
            format!("{dir_rel}/{name}")
        };
        if ft.is_dir() {
            if depth + 1 > MAX_FOLDER_DEPTH {
                return Err(format!(
                    "folder '{rel}' is nested deeper than the {MAX_FOLDER_DEPTH}-level limit"
                ));
            }
            if !is_valid_segment_name(&name) {
                return Err(format!(
                    "subfolder '{rel}' has a name that can't be used in an LNS site (no spaces, quotes, ?, #, <, > or control characters)"
                ));
            }
            walk_folder(&entry_path, &rel, depth + 1, files, total_size, skipped_symlinks)?;
        } else if ft.is_file() {
            if !is_valid_segment_name(&name) {
                return Err(format!(
                    "file '{rel}' has a name that can't be used in an LNS site (no spaces, quotes, ?, #, <, > or control characters)"
                ));
            }
            let size = meta.len();
            if size == 0 {
                return Err(format!("'{rel}' is empty; empty files can't be stored on LEZ"));
            }
            if size > MAX_FILE_BYTES {
                return Err(format!("'{rel}' is larger than the {} per-file limit", mib(MAX_FILE_BYTES)));
            }
            if files.len() >= MAX_FOLDER_FILES {
                return Err(format!("that folder has more than the {MAX_FOLDER_FILES}-file limit"));
            }
            let next_total = total_size.saturating_add(size);
            if next_total > MAX_FOLDER_BYTES {
                return Err(format!("that folder is larger than the {} total limit", mib(MAX_FOLDER_BYTES)));
            }
            *total_size = next_total;
            let pieces = size.div_ceil(PIECE_SIZE);
            let abs_path = entry_path.to_string_lossy().into_owned();
            let mime = guess_mime(&entry_path).to_owned();
            files.push(FolderFile {
                rel_path: rel,
                dir_rel: dir_rel.to_owned(),
                name,
                abs_path,
                size,
                pieces,
                mime,
                sha256: String::new(),
            });
        }
    }
    Ok(())
}

/// Walks and validates a local folder for `store_folder`: absolute regular directory (not a symlink),
/// regular non-empty files only, skipping dotfiles and symlinks; capped at 64 files, 128 MiB per
/// file, 128 MiB total, and depth 32.
pub fn inspect_folder(raw_path: &str) -> Result<FolderCheck, String> {
    let decoded = decode_local_path(raw_path, "choose a folder to store on LEZ")?;
    let trimmed = if decoded.len() > 1 {
        decoded.trim_end_matches('/').to_owned()
    } else {
        decoded
    };
    let path = Path::new(&trimmed);
    if !path.is_absolute() {
        return Err("give the folder's full path".to_owned());
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| "that folder wasn't found".to_owned())?;
    if meta.file_type().is_symlink() {
        return Err("choose a regular folder, not a symlink".to_owned());
    }
    if !meta.is_dir() {
        return Err("choose a folder, not a single file".to_owned());
    }
    let folder_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("site")
        .to_owned();
    if folder_name.len() > MAX_FILENAME || folder_name.chars().any(char::is_control) {
        return Err("the folder's name is too long or contains control characters".to_owned());
    }

    let mut files = Vec::new();
    let mut total_size = 0u64;
    let mut skipped_symlinks = 0u64;
    walk_folder(path, "", 0, &mut files, &mut total_size, &mut skipped_symlinks)?;

    if files.is_empty() {
        return Err("that folder has no regular files to store".to_owned());
    }

    let mut dir_set: BTreeSet<String> = BTreeSet::new();
    dir_set.insert(String::new());
    for file in &files {
        let mut cur = file.dir_rel.as_str();
        while !cur.is_empty() {
            dir_set.insert(cur.to_owned());
            cur = parent_dir_rel(cur);
        }
    }
    let mut dirs: Vec<String> = dir_set.into_iter().collect();
    // Innermost first: deepest depth descending, then lexicographical; root "" is always last.
    dirs.sort_by(|a, b| dir_depth(b).cmp(&dir_depth(a)).then_with(|| a.cmp(b)));

    let file_pieces: u64 = files.iter().map(|f| f.pieces).sum();
    let list_pieces: u64 = dirs.len() as u64;
    let total_pieces = file_pieces.saturating_add(list_pieces);
    let total_blocks: u64 = files
        .iter()
        .map(|f| estimate_blocks(f.pieces))
        .sum::<u64>()
        .saturating_add(list_pieces.saturating_mul(estimate_blocks(1)));
    let estimated_minutes = total_blocks
        .saturating_mul(SECONDS_PER_PIECE_ESTIMATE)
        .div_ceil(60)
        .max(1);
    let fee_estimate = files
        .iter()
        .map(|f| rough_fee(f.size))
        .chain(links_list_sizes(&files, &dirs).into_iter().map(rough_fee))
        .sum();
    let has_index = files.iter().any(|f| f.rel_path == DEFAULT_INDEX);

    for f in &mut files {
        f.sha256 = sha256_file_checked(Path::new(&f.abs_path), f.size)
            .map_err(|why| format!("couldn't read '{}': {why}", f.rel_path))?;
    }
    let mut ordered: Vec<&FolderFile> = files.iter().collect();
    ordered.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let mut hasher = Sha256::new();
    for f in ordered {
        hasher.update(f.rel_path.as_bytes());
        hasher.update(b"\0");
        hasher.update(f.size.to_le_bytes());
        hasher.update(b"\0");
        hasher.update(f.sha256.as_bytes());
        hasher.update(b"\n");
    }
    let plan_digest = registry::hex(&hasher.finalize());

    Ok(FolderCheck {
        path: trimmed,
        folder_name,
        files,
        dirs,
        total_size,
        total_pieces,
        estimated_minutes,
        fee_estimate,
        has_index,
        skipped_symlinks,
        plan_digest,
    })
}

/// Builds a `store_folder` request after inspecting the folder on disk.
pub fn store_folder_request(
    app: &str,
    raw_path: &str,
    paying_account: &str,
    now: u64,
) -> Result<Value, String> {
    let info = inspect_folder(raw_path)?;
    store_folder_request_from(app, &info, paying_account, now)
}

/// Builds a `store_folder` request from an already-inspected [`FolderCheck`].
pub fn store_folder_request_from(
    app: &str,
    info: &FolderCheck,
    paying_account: &str,
    now: u64,
) -> Result<Value, String> {
    let app = provider::app_name(app)?;
    let (private, id) = provider::account_ref(paying_account)?;
    if private {
        return Err("storing folders on LEZ pays from your main public account".to_owned());
    }
    let account = provider::account_written(false, &id);
    let file_count = info.files.len() as u64;
    let folder_count = info.dirs.len() as u64;
    Ok(json!({
        "id": crate::registry::hex(&crate::registry::fresh_bytes::<16>()?),
        "app": app,
        "kind": STORE_FOLDER,
        "state": "pending",
        "created": now,
        "expires": now.saturating_add(provider::PENDING_FOR_MS),
        "path": info.path,
        "plan_digest": info.plan_digest,
        "folder_name": info.folder_name,
        "filename": info.folder_name,
        "file_count": file_count,
        "folder_count": folder_count,
        "size": info.total_size,
        "pieces": info.total_pieces,
        "estimated_minutes": info.estimated_minutes,
        "time_note": sheet_folder_note(file_count, info.total_pieces, info.estimated_minutes),
        "fee_estimate": info.fee_estimate.to_string(),
        "fee_note": rough_fee_note(info.fee_estimate),
        "has_index": info.has_index,
        "skipped_symlinks": info.skipped_symlinks,
        "account": account,
    }))
}

/// About how many bytes each folder's `# lns-links/1` list will be, in `dirs` order: the
/// header, `# index index.html`, and per entry its name, a CID (53 characters) and a SHA-256
/// (64), as [`format_links_list`] writes them. Known only once the files are stored, so sized
/// from the names.
pub fn links_list_sizes(files: &[FolderFile], dirs: &[String]) -> Vec<u64> {
    dirs.iter()
        .map(|dir| {
            let file_names = files.iter().filter(|f| &f.dir_rel == dir).map(|f| f.name.len() as u64 + 120);
            let sub_names = dirs
                .iter()
                .filter(|d| !d.is_empty() && parent_dir_rel(d) == dir.as_str())
                .map(|d| dir_segment_name(d).len() as u64 + 121);
            let header = (LINKS_HEADER.len() + 1 + "# index ".len() + DEFAULT_INDEX.len() + 1) as u64;
            header + file_names.sum::<u64>() + sub_names.sum::<u64>()
        })
        .collect()
}

/// What the names CLI plans for a folder (`names chunk plan --json`, event `plan`): every file
/// as it will be stored, then each links list, priced together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPlan {
    /// The files' own sizes, and what is stored for them (links lists not counted).
    pub files_size: u64,
    pub files_stored: u64,
    /// Files stored compressed.
    pub compressed_files: u64,
    /// Pieces stored, files and lists.
    pub pieces: u64,
    pub fee: u128,
    pub fee_at_most: u128,
}

/// The plan in `names chunk plan --json`'s output for `files` files, if it printed one.
pub fn parse_folder_plan(output: &str, files: usize) -> Option<FolderPlan> {
    output.lines().map(str::trim).filter(|l| l.starts_with('{')).find_map(|line| {
        let value: Value = serde_json::from_str(line).ok()?;
        if value["event"] != "plan" {
            return None;
        }
        let listed = value["files"].as_array()?;
        if listed.len() != files {
            return None;
        }
        let sum = |key: &str| listed.iter().map(|f| f[key].as_u64()).sum::<Option<u64>>();
        Some(FolderPlan {
            files_size: sum("original_size")?,
            files_stored: sum("stored_size")?,
            compressed_files: listed.iter().filter(|f| f["compressed"] == true).count() as u64,
            pieces: value["total"].as_u64()?,
            fee: value["estimated_total_fee"].as_str()?.parse().ok()?,
            fee_at_most: value["estimated_total_fee_at_most"].as_str()?.parse().ok()?,
        })
    })
}

/// CLI arguments for `names chunk plan --json` over a folder's files and links lists.
pub fn folder_plan_args(info: &FolderCheck) -> Vec<String> {
    let mut args = vec!["chunk".to_owned(), "plan".to_owned(), "--json".to_owned()];
    for size in links_list_sizes(&info.files, &info.dirs) {
        args.push(format!("--extra-bytes={size}"));
    }
    args.push("--".to_owned());
    args.extend(info.files.iter().map(|f| f.abs_path.clone()));
    args
}

/// Asks the names CLI for a folder's plan (at most [`PLAN_PATIENCE`]); `None` when it can't
/// give one (an older CLI, no chain, a timeout).
pub fn ask_folder_plan(setup: &cli::Setup, info: &FolderCheck) -> Option<FolderPlan> {
    let output = cli::run_text(setup, folder_plan_args(info), PLAN_PATIENCE).ok()?;
    parse_folder_plan(&output, info.files.len()).filter(|plan| plan.files_size == info.total_size)
}

/// Puts a folder plan on a `store_folder` request: the fee about and at most, and what
/// compression saves.
pub fn apply_folder_plan(request: &mut Value, plan: &FolderPlan) {
    request["fee_estimate"] = json!(plan.fee.to_string());
    request["fee_at_most"] = json!(plan.fee_at_most.to_string());
    request["fee_note"] = json!(fee_note(plan.fee, Some(plan.fee_at_most)));
    request["stored_size"] = json!(plan.files_stored);
    request["compressed"] = json!(plan.compressed_files > 0);
    if plan.compressed_files > 0 {
        let files = request["file_count"].as_u64().unwrap_or(0);
        request["compress_note"] = json!(format!(
            "{} ({} of {files} {})",
            compress_note(plan.files_size, plan.files_stored),
            plan.compressed_files,
            if files == 1 { "file" } else { "files" }
        ));
    }
}

/// Parsed progress from a `store_folder` job's output log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderProgress {
    pub files_done: u64,
    pub files_total: u64,
    pub folders_done: u64,
    pub folders_total: u64,
    pub current_file: Option<String>,
    pub current_kind: String,
    pub item_sent: u64,
    pub item_in_block: u64,
    pub item_total: u64,
    pub item_phase: String,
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
    pub root_sha256: Option<String>,
    pub fee_spent: Option<String>,
    pub error: Option<String>,
}

/// Formats a plain progress line for a running or finished `store_folder` job.
#[allow(clippy::too_many_arguments)]
pub fn format_folder_progress(
    files_done: u64,
    files_total: u64,
    folders_done: u64,
    folders_total: u64,
    current_file: Option<&str>,
    current_kind: &str,
    current_index: u64,
    item_sent: u64,
    item_in_block: u64,
    item_total: u64,
    item_phase: &str,
    in_block: u64,
    total: u64,
    phase: &str,
    elapsed_s: u64,
    error: Option<&str>,
) -> String {
    let so_far = format_duration(elapsed_s);
    if phase == "done" {
        let f_noun = if files_total == 1 { "file" } else { "files" };
        let p_noun = if total == 1 { "piece" } else { "pieces" };
        return format!("Stored {files_total} {f_noun} in {total} {p_noun} · {so_far}");
    }
    if phase == "failed" {
        return error.unwrap_or("Storing the folder didn't finish").to_owned();
    }
    if let Some(name) = current_file {
        if current_kind == "folder" {
            let idx = current_index.max(folders_done.saturating_add(1)).min(folders_total.max(1));
            let item_part = if item_phase == "manifest" {
                "writing manifest".to_owned()
            } else if item_sent > 0 && item_total > 0 {
                format!("{item_sent} of {item_total} sent · {item_in_block} in a block")
            } else {
                "storing list".to_owned()
            };
            return format!(
                "Folder list {idx} of {folders_total} ({name}): {item_part} · {in_block} of {total} pieces overall · {so_far} so far"
            );
        }
        let idx = current_index.max(files_done.saturating_add(1)).min(files_total.max(1));
        let item_part = if item_phase == "manifest" {
            "writing manifest".to_owned()
        } else if item_sent > 0 && item_total > 0 {
            format!("{item_sent} of {item_total} sent · {item_in_block} in a block")
        } else if item_total > 0 {
            let cur = item_in_block.saturating_add(1).min(item_total);
            format!("piece {cur} of {item_total}")
        } else {
            "storing".to_owned()
        };
        return format!(
            "File {idx} of {files_total} ({name}): {item_part} · {in_block} of {total} pieces overall · {so_far} so far"
        );
    }
    let f_noun = if files_total == 1 { "file" } else { "files" };
    let p_noun = if total == 1 { "piece" } else { "pieces" };
    format!("Storing folder ({files_total} {f_noun}, {total} {p_noun}) · {so_far} so far")
}

/// Parses JSON progress lines emitted by a `store_folder` job.
pub fn parse_folder_progress(
    log: &str,
    expected_files: u64,
    expected_folders: u64,
    expected_total_pieces: u64,
    elapsed_s: u64,
) -> FolderProgress {
    let mut files_done = 0u64;
    let mut files_total = expected_files;
    let mut folders_done = 0u64;
    let mut folders_total = expected_folders;
    let mut current_file: Option<String> = None;
    let mut current_kind = "file".to_owned();
    let mut current_index = 0u64;
    let mut completed_pieces = 0u64;
    let mut item_sent = 0u64;
    let mut item_in_block = 0u64;
    let mut item_total = 0u64;
    let mut item_phase = "pieces".to_owned();
    let mut total = expected_total_pieces;
    let mut phase = "files".to_owned();
    let mut tx: Option<String> = None;
    let mut cid: Option<String> = None;
    let mut hash: Option<String> = None;
    let mut root_sha256: Option<String> = None;
    let mut fee_spent: Option<String> = None;
    let mut error: Option<String> = None;

    for line in log.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(value) = serde_json::from_str::<Value>(line) else { continue };
        match value["event"].as_str() {
            Some("folder_start") => {
                if let Some(f) = value["files"].as_u64() {
                    files_total = f;
                }
                if let Some(d) = value["folders"].as_u64() {
                    folders_total = d;
                }
                if let Some(t) = value["total_pieces"].as_u64() {
                    total = t;
                }
            }
            Some("folder_item") => {
                item_sent = 0;
                item_in_block = 0;
                item_phase = "pieces".to_owned();
                item_total = value["item_pieces"].as_u64().unwrap_or(0);
                if let Some(cp) = value["completed_pieces"].as_u64() {
                    completed_pieces = cp;
                }
                if let Some(t) = value["total_pieces"].as_u64() {
                    total = t;
                }
                current_file = value["name"].as_str().map(str::to_owned);
                current_kind = value["item_kind"].as_str().unwrap_or("file").to_owned();
                if current_kind == "folder" {
                    phase = "folders".to_owned();
                    current_index = value["folder_index"].as_u64().unwrap_or(folders_done + 1);
                    if let Some(d) = value["folders_total"].as_u64() {
                        folders_total = d;
                    }
                    files_done = files_done.max(files_total);
                } else {
                    phase = "files".to_owned();
                    current_index = value["file_index"].as_u64().unwrap_or(files_done + 1);
                    if let Some(f) = value["files_total"].as_u64() {
                        files_total = f;
                    }
                }
            }
            Some("start") => {
                if let Some(t) = value["total"].as_u64() {
                    item_total = t;
                }
            }
            Some("sent") => {
                if let Some(t) = value["total"].as_u64() {
                    item_total = t;
                }
                if let Some(s) = value["sent"].as_u64() {
                    item_sent = item_sent.max(s);
                }
                if let Some(b) = value["in_block"].as_u64() {
                    item_in_block = item_in_block.max(b);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                }
            }
            Some("piece") => {
                if let Some(t) = value["total"].as_u64() {
                    item_total = t;
                }
                if let Some(b) = value["in_block"].as_u64() {
                    item_in_block = item_in_block.max(b);
                } else if let Some(p) = value["piece"].as_u64() {
                    item_in_block = item_in_block.max(p);
                }
                if let Some(s) = value["sent"].as_u64() {
                    item_sent = item_sent.max(s);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                }
            }
            Some("manifest") => {
                item_phase = "manifest".to_owned();
                if item_total > 0 {
                    item_in_block = item_in_block.max(item_total);
                    item_sent = item_sent.max(item_total);
                }
                if let Some(h) = value["tx"].as_str() {
                    tx = Some(h.to_owned());
                }
            }
            Some("done") => {
                item_phase = "done".to_owned();
                if let Some(t) = value["total"].as_u64() {
                    item_total = t;
                    item_in_block = t;
                    item_sent = t;
                }
            }
            Some("folder_item_done") => {
                if let Some(cp) = value["completed_pieces"].as_u64() {
                    completed_pieces = cp;
                } else {
                    completed_pieces = completed_pieces.saturating_add(item_total);
                }
                item_sent = 0;
                item_in_block = 0;
                item_total = 0;
                item_phase = "done".to_owned();
                if value["item_kind"].as_str() == Some("folder") {
                    folders_done = folders_done.saturating_add(1);
                } else {
                    files_done = files_done.saturating_add(1);
                }
            }
            Some("folder_error") => {
                phase = "failed".to_owned();
                if let Some(why) = value["error"].as_str() {
                    error = Some(why.to_owned());
                }
            }
            Some("folder_done") => {
                phase = "done".to_owned();
                if let Some(f) = value["files"].as_u64() {
                    files_total = f;
                }
                if let Some(d) = value["folders"].as_u64() {
                    folders_total = d;
                }
                files_done = files_total;
                folders_done = folders_total;
                if let Some(t) = value["total"].as_u64() {
                    total = t;
                    completed_pieces = t;
                }
                item_sent = 0;
                item_in_block = 0;
                item_total = 0;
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
                if let Some(sha) = value["root_sha256"].as_str() {
                    root_sha256 = Some(sha.to_owned());
                }
                if let Some(fee) = value["fee"].as_str() {
                    fee_spent = Some(fee.to_owned());
                }
            }
            _ => {}
        }
    }

    let (sent, in_block) = if phase == "done" {
        (total, total)
    } else {
        (
            completed_pieces.saturating_add(item_sent).min(total),
            completed_pieces.saturating_add(item_in_block).min(total),
        )
    };
    let text = format_folder_progress(
        files_done,
        files_total,
        folders_done,
        folders_total,
        current_file.as_deref(),
        &current_kind,
        current_index,
        item_sent,
        item_in_block,
        item_total,
        &item_phase,
        in_block,
        total,
        &phase,
        elapsed_s,
        error.as_deref(),
    );

    FolderProgress {
        files_done,
        files_total,
        folders_done,
        folders_total,
        current_file,
        current_kind,
        item_sent,
        item_in_block,
        item_total,
        item_phase,
        sent,
        in_block,
        piece: in_block,
        total,
        phase,
        text,
        tx,
        address: cid.clone(),
        manifest: hash.clone(),
        cid,
        hash,
        root_sha256,
        fee_spent,
        error,
    }
}

/// Outcome of storing one file or links list via `names chunk put`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutOutcome {
    pub cid: String,
    pub hash: String,
    pub total: u64,
    pub fee_spent: Option<String>,
}

fn append_log_line(log_path: &Path, line: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

/// Computes the SHA-256 hex digest of a regular file (capped at `MAX_FILE_BYTES`), checking
/// its exact byte length against `expected_size`.
pub fn sha256_file(path: &Path, expected_size: u64) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|_| "that file wasn't found".to_owned())?;
    if !meta.is_file() {
        return Err("choose a regular file, not a folder".to_owned());
    }
    let mut file =
        std::fs::File::open(path).map_err(|_| "that file couldn't be opened".to_owned())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16_384];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|_| "couldn't read the file".to_owned())?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_FILE_BYTES {
            return Err(format!(
                "that file is larger than the {} limit",
                mib(MAX_FILE_BYTES)
            ));
        }
        hasher.update(&buf[..n]);
    }
    if total != expected_size {
        return Err("that file changed on disk".to_owned());
    }
    Ok(registry::hex(&hasher.finalize()))
}

fn sha256_file_checked(path: &Path, expected_size: u64) -> Result<String, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| "the file is no longer on disk".to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("the file is no longer a regular file".to_owned());
    }
    let mut file = std::fs::File::open(path)
        .map_err(|_| "the file could no longer be opened".to_owned())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16_384];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|_| "couldn't read the file".to_owned())?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_FILE_BYTES {
            return Err(format!("the file grew past the {} limit", mib(MAX_FILE_BYTES)));
        }
        hasher.update(&buf[..n]);
    }
    if total != expected_size {
        return Err("the file changed on disk during the upload".to_owned());
    }
    Ok(registry::hex(&hasher.finalize()))
}

/// Runs one `names chunk put --json` step for `file_path` (same code path as `store_file`),
/// streaming its JSON lines into `log_path` as it runs.
#[allow(clippy::too_many_arguments)]
pub fn run_chunk_put_step(
    setup: &cli::Setup,
    bare_account: &str,
    file_path: &Path,
    mime: &str,
    state_path: &Path,
    expected_pieces: u64,
    max_fee: Option<u128>,
    log_path: &Path,
) -> Result<PutOutcome, String> {
    let file_str = file_path.to_string_lossy().into_owned();
    let args = chunk_put_args(bare_account, mime, state_path, &file_str, max_fee);
    let mut cmd = setup.command(args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Ok(child) => break child,
            Err(error) if error.raw_os_error() == Some(26) && tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => {
                return Err(format!(
                    "could not run the names CLI at {}: {error}",
                    setup.program.display()
                ));
            }
        }
    };
    let stderr_handle = {
        let stderr = child.stderr.take();
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut s) = stderr {
                let _ = s.read_to_string(&mut text);
            }
            text
        })
    };
    let mut item_log = String::new();
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            append_log_line(log_path, &line);
            item_log.push_str(&line);
            item_log.push('\n');
        }
    }
    let code = cli::wait(&mut child, cli::UPLOAD_PATIENCE)?;
    let stderr = stderr_handle.join().unwrap_or_default();
    if code != Some(0) {
        let combined = if !stderr.trim().is_empty() {
            format!("{stderr}\n{item_log}")
        } else {
            item_log
        };
        return Err(cli::failure_cause(&combined));
    }
    let _ = std::fs::remove_file(state_path);
    let prog = parse_store_progress(&item_log, expected_pieces, 0);
    let Some(cid) = prog.cid else {
        return Err("names chunk put finished without returning a CID".to_owned());
    };
    let hash = prog.hash.unwrap_or_default();
    Ok(PutOutcome {
        cid,
        hash,
        total: prog.total.max(expected_pieces),
        fee_spent: prog.fee_spent,
    })
}

/// Executes a checked folder upload plan: stores every regular file in order, then builds and
/// stores each folder's `# lns-links/1` list (`text/vnd.logos.lns-links`) innermost first,
/// returning `(root_cid, root_sha256)`. Stops immediately with a plain reason if any item fails.
pub fn run_folder_plan<F>(
    check: &FolderCheck,
    work_dir: &Path,
    log_path: &Path,
    mut put_file: F,
) -> Result<(String, String), String>
where
    F: FnMut(&Path, &str, &Path, u64) -> Result<PutOutcome, String>,
{
    let files_total = check.files.len() as u64;
    let folders_total = check.dirs.len() as u64;
    let items_total = files_total.saturating_add(folders_total);
    let total_pieces = check.total_pieces;

    append_log_line(
        log_path,
        &json!({
            "event": "folder_start",
            "files": files_total,
            "folders": folders_total,
            "total_items": items_total,
            "total_pieces": total_pieces,
        })
        .to_string(),
    );

    let mut completed_pieces = 0u64;
    let mut total_fee = 0u128;
    let mut fee_known = true;
    let mut file_results: HashMap<String, (String, String)> = HashMap::new();
    let mut dir_results: HashMap<String, (String, String, String)> = HashMap::new();

    // Phase 1: store every regular file in order.
    for (idx, file) in check.files.iter().enumerate() {
        let item_num = (idx as u64) + 1;
        append_log_line(
            log_path,
            &json!({
                "event": "folder_item",
                "item": item_num,
                "items_total": items_total,
                "file_index": item_num,
                "files_total": files_total,
                "item_kind": "file",
                "name": file.rel_path,
                "item_pieces": file.pieces,
                "completed_pieces": completed_pieces,
                "total_pieces": total_pieces,
            })
            .to_string(),
        );
        let file_path = Path::new(&file.abs_path);
        let file_sha = match sha256_file_checked(file_path, file.size).and_then(|sha| {
            if !file.sha256.is_empty() && sha != file.sha256 {
                Err("the file changed on disk since you approved storing it".to_owned())
            } else {
                Ok(sha)
            }
        }) {
            Ok(sha) => sha,
            Err(why) => {
                let msg = format!("couldn't store {}: {why}", file.rel_path);
                append_log_line(
                    log_path,
                    &json!({
                        "event": "folder_error",
                        "item": item_num,
                        "item_kind": "file",
                        "name": file.rel_path,
                        "error": msg,
                    })
                    .to_string(),
                );
                return Err(msg);
            }
        };
        let state_path = work_dir.join(format!("file-{idx}.state.json"));
        let outcome = match put_file(file_path, &file.mime, &state_path, file.pieces) {
            Ok(out) => out,
            Err(why) => {
                let _ = std::fs::remove_file(&state_path);
                let msg = format!("couldn't store {}: {why}", file.rel_path);
                append_log_line(
                    log_path,
                    &json!({
                        "event": "folder_error",
                        "item": item_num,
                        "item_kind": "file",
                        "name": file.rel_path,
                        "error": msg,
                    })
                    .to_string(),
                );
                return Err(msg);
            }
        };
        let _ = std::fs::remove_file(&state_path);
        completed_pieces = completed_pieces.saturating_add(outcome.total.max(file.pieces));
        if let Some(fee) = outcome.fee_spent.as_deref().and_then(|s| s.parse::<u128>().ok()) {
            total_fee = total_fee.saturating_add(fee);
        } else {
            fee_known = false;
        }
        file_results.insert(file.rel_path.clone(), (outcome.cid.clone(), file_sha));
        append_log_line(
            log_path,
            &json!({
                "event": "folder_item_done",
                "item": item_num,
                "items_total": items_total,
                "item_kind": "file",
                "name": file.rel_path,
                "cid": outcome.cid,
                "completed_pieces": completed_pieces,
                "total_pieces": total_pieces,
            })
            .to_string(),
        );
    }

    // Phase 2: write and store each folder's `# lns-links/1` list, innermost first.
    for (d_idx, dir_rel) in check.dirs.iter().enumerate() {
        let folder_num = (d_idx as u64) + 1;
        let item_num = files_total.saturating_add(folder_num);
        let label = if dir_rel.is_empty() {
            "/".to_owned()
        } else {
            format!("{dir_rel}/")
        };

        let mut entries: Vec<LinkEntry> = Vec::new();
        for file in check.files.iter().filter(|f| f.dir_rel == *dir_rel) {
            let (cid, sha) = file_results
                .get(&file.rel_path)
                .ok_or_else(|| format!("missing uploaded CID for {}", file.rel_path))?;
            entries.push(LinkEntry {
                name: file.name.clone(),
                kind: LinkKind::File,
                cid: cid.clone(),
                sha256: Some(sha.clone()),
            });
        }
        for child_dir in check
            .dirs
            .iter()
            .filter(|d| !d.is_empty() && parent_dir_rel(d) == dir_rel.as_str())
        {
            let (cid, _hash, sha) = dir_results
                .get(child_dir)
                .ok_or_else(|| format!("missing uploaded CID for subfolder {child_dir}/"))?;
            entries.push(LinkEntry {
                name: dir_segment_name(child_dir).to_owned(),
                kind: LinkKind::Dir,
                cid: cid.clone(),
                sha256: Some(sha.clone()),
            });
        }

        let list_text = format_links_list(&entries, Some(DEFAULT_INDEX), None).map_err(|why| {
            let msg = format!("couldn't write folder list for {label}: {why}");
            append_log_line(
                log_path,
                &json!({
                    "event": "folder_error",
                    "item": item_num,
                    "item_kind": "folder",
                    "name": label,
                    "error": msg,
                })
                .to_string(),
            );
            msg
        })?;
        let list_bytes = list_text.as_bytes();
        let list_sha = registry::hex(&Sha256::digest(list_bytes));
        let list_pieces = (list_bytes.len() as u64).div_ceil(PIECE_SIZE).max(1);

        let list_dir = work_dir.join(format!("list-{d_idx}"));
        cli::private_dir(&list_dir)
            .map_err(|e| format!("couldn't prepare folder list for {label}: {e}"))?;
        let list_path = list_dir.join("lns-links");
        cli::write_private(&list_path, list_bytes)
            .map_err(|e| format!("couldn't write folder list for {label}: {e}"))?;

        append_log_line(
            log_path,
            &json!({
                "event": "folder_item",
                "item": item_num,
                "items_total": items_total,
                "folder_index": folder_num,
                "folders_total": folders_total,
                "item_kind": "folder",
                "name": label,
                "item_pieces": list_pieces,
                "completed_pieces": completed_pieces,
                "total_pieces": total_pieces,
            })
            .to_string(),
        );

        let state_path = work_dir.join(format!("dir-{d_idx}.state.json"));
        let outcome = match put_file(&list_path, LINKS_CONTENT_TYPE, &state_path, list_pieces) {
            Ok(out) => out,
            Err(why) => {
                let _ = std::fs::remove_file(&state_path);
                let msg = format!("couldn't store folder list for {label}: {why}");
                append_log_line(
                    log_path,
                    &json!({
                        "event": "folder_error",
                        "item": item_num,
                        "item_kind": "folder",
                        "name": label,
                        "error": msg,
                    })
                    .to_string(),
                );
                return Err(msg);
            }
        };
        let _ = std::fs::remove_file(&state_path);
        completed_pieces = completed_pieces.saturating_add(outcome.total.max(list_pieces));
        if let Some(fee) = outcome.fee_spent.as_deref().and_then(|s| s.parse::<u128>().ok()) {
            total_fee = total_fee.saturating_add(fee);
        } else {
            fee_known = false;
        }
        dir_results.insert(
            dir_rel.clone(),
            (outcome.cid.clone(), outcome.hash.clone(), list_sha),
        );
        append_log_line(
            log_path,
            &json!({
                "event": "folder_item_done",
                "item": item_num,
                "items_total": items_total,
                "item_kind": "folder",
                "name": label,
                "cid": outcome.cid,
                "hash": outcome.hash,
                "completed_pieces": completed_pieces,
                "total_pieces": total_pieces,
            })
            .to_string(),
        );
    }

    let (root_cid, root_hash, root_sha) = dir_results
        .get("")
        .cloned()
        .ok_or_else(|| "root folder list was not created".to_owned())?;
    let mut done_ev = json!({
        "event": "folder_done",
        "cid": root_cid,
        "hash": root_hash,
        "address": root_cid,
        "manifest": root_hash,
        "root_sha256": root_sha,
        "files": files_total,
        "folders": folders_total,
        "total": completed_pieces,
    });
    if fee_known {
        done_ev["fee"] = json!(total_fee.to_string());
    }
    append_log_line(log_path, &done_ev.to_string());
    Ok((root_cid, root_sha))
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
        // 2 pieces (65536 + 1 bytes), ~2 min; without the CLI's plan a rough guess at the lowest fees
        let file = temp_file("two", "photo.png", &vec![42u8; 65_537]);
        let req = store_file_request("chunktech", file.to_str().unwrap(), "", VALID_ACCOUNT, 1_000, None).unwrap();
        assert_eq!(req["kind"], STORE_FILE);
        assert_eq!(req["filename"], "photo.png");
        assert_eq!(req["size"], 65_537);
        assert_eq!(req["pieces"], 2);
        assert_eq!(req["estimated_minutes"], 2);
        assert_eq!(req["time_note"], "2 pieces, about 2 min");
        assert_eq!(req["mime"], "image/png");
        assert_eq!(req["fee_estimate"], "1487328");
        // Without the CLI's plan the fee is a rough guess, said so, never called a maximum.
        assert_eq!(req["fee_note"], "about 1,487,328 LEZ (a rough guess: the network's fees weren't read)");
        assert!(req.get("fee_at_most").is_none(), "{req}");
        assert_eq!(req["account"], VALID_ACCOUNT);
        assert_eq!(req["raw_pieces"], 2);
        assert!(req.get("compressed").is_none() && req.get("compress_note").is_none(), "{req}");

        // With the CLI's plan: what is stored, compressed or not.
        let zipped = ChunkPlan { original_size: 65_537, stored_size: 1_200, pieces: 1, compressed: true, version: 2, fee: 1_234_567, fee_at_most: Some(11_433_196) };
        let req = store_file_request("chunktech", file.to_str().unwrap(), "", VALID_ACCOUNT, 1_000, Some(&zipped)).unwrap();
        assert_eq!((req["size"].clone(), req["pieces"].clone(), req["raw_pieces"].clone()), (json!(65_537), json!(1), json!(2)));
        assert_eq!(req["time_note"], "1 piece, about 2 min");
        assert_eq!(req["fee_estimate"], "1234567");
        assert_eq!(req["fee_note"], "about 1,234,567 LEZ, at most 11,433,196 LEZ");
        assert_eq!(req["fee_at_most"], "11433196");
        assert_eq!(req["stored_size"], 1_200);
        assert_eq!(req["compressed"], true);
        assert_eq!(req["compress_note"], "compressed: 64.0 KiB → 1.2 KiB");
        // An older CLI says no maximum: "about" alone.
        let raw = ChunkPlan { compressed: false, stored_size: 65_537, pieces: 2, version: 1, fee_at_most: None, ..zipped.clone() };
        let req = store_file_request("chunktech", file.to_str().unwrap(), "", VALID_ACCOUNT, 1_000, Some(&raw)).unwrap();
        assert_eq!((req["pieces"].clone(), req["compressed"].clone(), req["fee_note"].clone()), (json!(2), json!(false), json!("about 1,234,567 LEZ")));
        assert!(req.get("compress_note").is_none(), "{req}");
        // A plan for another file (the size differs) is not used.
        let stale = ChunkPlan { original_size: 9, ..zipped };
        let req = store_file_request("chunktech", file.to_str().unwrap(), "", VALID_ACCOUNT, 1_000, Some(&stale)).unwrap();
        assert_eq!((req["pieces"].clone(), req["fee_estimate"].clone()), (json!(2), json!("1487328")));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());

        // Empty file refused
        let empty = temp_file("empty", "empty.bin", &[]);
        assert!(store_file_request("chunktech", empty.to_str().unwrap(), "", VALID_ACCOUNT, 1_000, None)
            .unwrap_err()
            .contains("empty"));
        let _ = std::fs::remove_dir_all(empty.parent().unwrap());

        // Relative path refused
        assert!(store_file_request("chunktech", "relative/file.bin", "", VALID_ACCOUNT, 1_000, None)
            .unwrap_err()
            .contains("full path"));

        // 0.21.17: up to 128 MiB, as the gateway and LNS Browser read. At the edge: exactly
        // 128 MiB is taken, one byte more refused. Sparse files (set_len): nothing 128 MiB long
        // is written, and the size check reads only the file's length.
        let edge = sparse_file("edge", "edge.bin", MAX_FILE_BYTES);
        let taken = inspect_file(edge.to_str().unwrap(), "").expect("128 MiB is taken");
        assert_eq!((taken.size, taken.pieces), (MAX_FILE_BYTES, 2_048));
        let _ = std::fs::remove_dir_all(edge.parent().unwrap());
        let huge = sparse_file("huge", "huge.bin", MAX_FILE_BYTES + 1);
        assert!(store_file_request("chunktech", huge.to_str().unwrap(), "", VALID_ACCOUNT, 1_000, None)
            .unwrap_err()
            .contains("larger than the 128 MiB limit"));
        let _ = std::fs::remove_dir_all(huge.parent().unwrap());
        assert_eq!(MAX_FILE_BYTES, 128 * 1024 * 1024);
        assert!(MAX_FILE_BYTES.div_ceil(PIECE_SIZE) <= 4_096, "a file at the limit fits a manifest (lez_chunk_core::MAX_PIECES)");
    }

    /// A file `len` bytes long that takes no space: only its length is set.
    fn sparse_file(tag: &str, name: &str, len: u64) -> std::path::PathBuf {
        let path = temp_file(tag, name, &[]);
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(len).unwrap();
        path
    }

    #[test]
    fn the_clis_plan_is_read_from_its_dry_run_line() {
        let line = r#"{"event":"dry_run","filename":"site.tar","total_size":748544,"original_size":748544,"stored_size":86832,"compressed":true,"encoding":"zstd","version":2,"total":2,"estimated_total_fee":"1919000","raw":{"total":12}}"#;
        let plan = parse_chunk_plan(&format!("local r0vm simulation unavailable\n{line}\n")).unwrap();
        assert_eq!(plan, ChunkPlan { original_size: 748_544, stored_size: 86_832, pieces: 2, compressed: true, version: 2, fee: 1_919_000, fee_at_most: None });
        // CLI 0.20.5 also says the most it can be charged.
        let with_most = line.replace(r#""raw":"#, r#""estimated_total_fee_at_most":"21000000","raw":"#);
        assert_eq!(parse_chunk_plan(&with_most).unwrap().fee_at_most, Some(21_000_000));
        assert_eq!(fee_note(1_919_000, Some(21_000_000)), "about 1,919,000 LEZ, at most 21,000,000 LEZ");
        assert_eq!(fee_note(1_919_000, Some(1_919_000)), "about 1,919,000 LEZ");
        assert_eq!(compress_note(plan.original_size, plan.stored_size), "compressed: 731.0 KiB → 84.8 KiB");
        assert_eq!(format_size(512), "512 bytes");
        assert_eq!(format_size(3 * 1024 * 1024 / 2), "1.5 MiB");
        // A CLI from before format v2 prints no stored size: no plan.
        assert_eq!(parse_chunk_plan(r#"{"event":"dry_run","total_size":10,"total":1,"estimated_total_fee":"5"}"#), None);
        assert_eq!(parse_chunk_plan(r#"{"event":"start","total":2}"#), None);
        assert_eq!(parse_chunk_plan("not json"), None);
        assert_eq!(
            chunk_plan_args("ACC", "text/html", "/tmp/a b.html"),
            ["chunk", "put", "--from", "ACC", "--mime", "text/html", "--dry-run", "--json", "--", "/tmp/a b.html"]
        );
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

    /// 0.21.16: between batches the upload pauses for a Send from the same account, and its
    /// line says so until it carries on.
    #[test]
    fn an_upload_paused_for_a_send_says_so_until_it_resumes() {
        let log = "{\"event\":\"start\",\"total\":2,\"turns\":true}\n\
                   {\"event\":\"sent\",\"piece\":1,\"total\":2,\"sent\":1,\"in_block\":0,\"tx\":\"aa\"}\n\
                   {\"event\":\"piece\",\"piece\":1,\"total\":2,\"sent\":1,\"in_block\":1,\"tx\":\"aa\"}\n\
                   {\"event\":\"paused\",\"for\":\"send\"}\n";
        let paused = parse_store_progress(log, 2, 40);
        assert!(paused.text.starts_with("Paused for your Send · 1 of 2 sent"), "{}", paused.text);
        assert_eq!(paused.phase, "pieces");
        let resumed = parse_store_progress(&format!("{log}{{\"event\":\"resumed\"}}\n"), 2, 50);
        assert!(!resumed.text.contains("Paused"), "{}", resumed.text);
    }

    // ── Ported `ref/browser-links.rs` parser/formatter test helper ──────────────────────

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct RefLinksList {
        index: String,
        title: Option<String>,
        entries: Vec<LinkEntry>,
        by_name: BTreeMap<String, LinkEntry>,
    }

    fn parse_links_list_ref(text: &str) -> Result<RefLinksList, String> {
        if text.len() > MAX_LINKS_LIST_BYTES {
            return Err("Links list exceeds maximum size".to_owned());
        }
        if text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
        {
            return Err("Links list contains invalid control characters".to_owned());
        }
        let mut lines = text.split('\n');
        let first = lines.next().unwrap_or("").trim_end_matches('\r').trim();
        if first != LINKS_HEADER {
            return Err(format!("Links list must start with '{LINKS_HEADER}'"));
        }
        let mut index_name = DEFAULT_INDEX.to_owned();
        let mut has_index_directive = false;
        let mut title: Option<String> = None;
        let mut by_name: BTreeMap<String, LinkEntry> = BTreeMap::new();

        for (idx, raw_line) in lines.enumerate() {
            let line_no = idx + 2;
            let trimmed = raw_line.trim_end_matches('\r').trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(comment) = trimmed.strip_prefix('#') {
                let rest = comment.trim();
                if rest == "index" || rest.starts_with("index ") || rest.starts_with("index\t") {
                    let val = rest[5..].trim();
                    if !is_valid_segment_name(val) {
                        return Err(format!("Line {line_no}: invalid # index name '{val}'"));
                    }
                    if has_index_directive {
                        return Err(format!("Line {line_no}: duplicate # index directive"));
                    }
                    index_name = val.to_owned();
                    has_index_directive = true;
                } else if rest.starts_with("title ") || rest.starts_with("title\t") {
                    let val = rest[5..].trim().to_owned();
                    if !val.is_empty() {
                        title = Some(val);
                    }
                }
                continue;
            }
            let parts: Vec<&str> = trimmed
                .split(|c| c == ' ' || c == '\t')
                .filter(|p| !p.is_empty())
                .collect();
            if parts.len() < 2 || parts.len() > 3 {
                return Err(format!("Line {line_no}: bad field count"));
            }
            let raw_name = parts[0];
            let cid = parts[1];
            let (kind, name) = if let Some(stripped) = raw_name.strip_suffix('/') {
                (LinkKind::Dir, stripped)
            } else {
                (LinkKind::File, raw_name)
            };
            if !is_valid_segment_name(name) {
                return Err(format!("Line {line_no}: invalid entry name '{raw_name}'"));
            }
            decode_cid(cid).map_err(|e| format!("Line {line_no}: invalid CID '{cid}': {e}"))?;
            let sha256 = if parts.len() == 3 {
                if !is_valid_sha256(parts[2]) {
                    return Err(format!("Line {line_no}: invalid SHA-256 '{}'", parts[2]));
                }
                Some(parts[2].to_ascii_lowercase())
            } else {
                None
            };
            if by_name.contains_key(name) {
                return Err(format!("Line {line_no}: duplicate entry '{name}'"));
            }
            by_name.insert(
                name.to_owned(),
                LinkEntry {
                    name: name.to_owned(),
                    kind,
                    cid: cid.to_owned(),
                    sha256,
                },
            );
        }
        let entries: Vec<LinkEntry> = by_name.values().cloned().collect();
        Ok(RefLinksList {
            index: index_name,
            title,
            entries,
            by_name,
        })
    }

    fn format_links_list_ref(list: &RefLinksList) -> String {
        let mut out = vec![LINKS_HEADER.to_owned()];
        if let Some(ref t) = list.title {
            if !t.is_empty() {
                out.push(format!("# title {t}"));
            }
        }
        if !list.index.is_empty() {
            out.push(format!("# index {}", list.index));
        }
        for entry in list.by_name.values() {
            let suffix = if entry.kind == LinkKind::Dir { "/" } else { "" };
            let mut line = format!("{}{} {}", entry.name, suffix, entry.cid);
            if let Some(ref sha) = entry.sha256 {
                if !sha.is_empty() {
                    line.push(' ');
                    line.push_str(&sha.to_ascii_lowercase());
                }
            }
            out.push(line);
        }
        format!("{}\n", out.join("\n"))
    }

    fn temp_folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("names-chunk-folder-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cid_for_byte(tag: u8) -> (String, String) {
        let raw = [tag; 32];
        (encode_cid(&raw), registry::hex(&raw))
    }

    #[test]
    fn links_list_writer_matches_browser_links_parser_byte_for_byte_including_nested_folders() {
        let root = temp_folder("nested-site");
        let work = temp_folder("nested-work");
        let outside = temp_folder("nested-outside");
        std::fs::write(outside.join("secret.txt"), b"must not be followed").unwrap();

        std::fs::write(root.join("index.html"), b"<h1>Hello</h1>").unwrap();
        std::fs::write(root.join("style.css"), b"body{color:#111}").unwrap();
        std::fs::write(root.join(".DS_Store"), b"skip me").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/config"), b"skip dotdir").unwrap();
        std::fs::create_dir_all(root.join("docs/img")).unwrap();
        std::fs::write(root.join("docs/guide.html"), b"<p>Guide</p>").unwrap();
        std::fs::write(root.join("docs/img/logo.png"), b"\x89PNG\r\n\x1a\nlogo").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();

        let check = inspect_folder(root.to_str().unwrap()).unwrap();
        assert_eq!(check.files.len(), 4);
        assert_eq!(check.skipped_symlinks, 1);
        assert!(check.has_index);
        // Innermost first: docs/img -> docs -> root ""
        assert_eq!(check.dirs, vec!["docs/img", "docs", ""]);
        assert_eq!(
            check.files.iter().map(|f| f.rel_path.as_str()).collect::<Vec<_>>(),
            vec!["docs/guide.html", "docs/img/logo.png", "index.html", "style.css"]
        );
        // 4 file pieces + 3 folder list pieces = 7 pieces
        assert_eq!(check.total_pieces, 7);
        let sizes = links_list_sizes(&check.files, &check.dirs);
        assert_eq!(sizes.len(), 3);
        // Root lists index.html, style.css and docs/: header 33, 10+120, 9+120, 4+121.
        assert_eq!(sizes[2], 33 + 130 + 129 + 125);
        let rough: u128 = check.files.iter().map(|f| rough_fee(f.size)).chain(sizes.iter().map(|&n| rough_fee(n))).sum();
        assert_eq!(check.fee_estimate, rough);

        // The CLI's folder plan: one call, every file, then each list.
        let args = folder_plan_args(&check);
        assert_eq!(&args[..3], ["chunk", "plan", "--json"]);
        assert_eq!(args.iter().filter(|a| a.starts_with("--extra-bytes=")).count(), 3);
        let dash = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args[dash + 1..].len(), 4);
        let out = r#"{"event":"plan","files":[{"original_size":12,"stored_size":12,"compressed":false},{"original_size":12,"stored_size":12,"compressed":false},{"original_size":14,"stored_size":10,"compressed":true},{"original_size":16,"stored_size":16,"compressed":false}],"extra":[],"total":7,"estimated_total_fee":"800000","estimated_total_fee_at_most":"30000000"}"#;
        let plan = parse_folder_plan(out, 4).unwrap();
        assert_eq!(plan, FolderPlan { files_size: 54, files_stored: 50, compressed_files: 1, pieces: 7, fee: 800_000, fee_at_most: 30_000_000 });
        assert_eq!(parse_folder_plan(out, 3), None, "a plan for other files is not used");
        let mut req = json!({ "file_count": 4 });
        apply_folder_plan(&mut req, &plan);
        assert_eq!(req["fee_note"], "about 800,000 LEZ, at most 30,000,000 LEZ");
        assert_eq!(req["compress_note"], "compressed: 54 bytes → 50 bytes (1 of 4 files)");

        let log_path = work.join("job.log");
        let mut uploaded: Vec<(String, String, Vec<u8>, String)> = Vec::new();
        let mut seq = 1u8;
        let (root_cid, root_sha) = run_folder_plan(&check, &work, &log_path, |path, mime, _state, pieces| {
            let bytes = std::fs::read(path).unwrap();
            let (cid, hash) = cid_for_byte(seq);
            seq += 1;
            uploaded.push((
                path.file_name().unwrap().to_string_lossy().into_owned(),
                mime.to_owned(),
                bytes,
                cid.clone(),
            ));
            Ok(PutOutcome {
                cid,
                hash,
                total: pieces,
                fee_spent: Some((pieces * 2_800_000).to_string()),
            })
        })
        .unwrap();

        // 4 files first, then 3 folder lists (innermost first) with LINKS_CONTENT_TYPE
        assert_eq!(uploaded.len(), 7);
        assert_eq!(uploaded[0].0, "guide.html");
        assert_eq!(uploaded[0].1, "text/html; charset=utf-8");
        assert_eq!(uploaded[1].0, "logo.png");
        assert_eq!(uploaded[1].1, "image/png");
        assert_eq!(uploaded[2].0, "index.html");
        assert_eq!(uploaded[3].0, "style.css");
        assert_eq!(uploaded[3].1, "text/css; charset=utf-8");

        for list_upload in &uploaded[4..] {
            assert_eq!(list_upload.0, "lns-links");
            assert_eq!(list_upload.1, LINKS_CONTENT_TYPE);
            let raw = std::str::from_utf8(&list_upload.2).unwrap();
            let parsed = parse_links_list_ref(raw).expect("browser-links parser accepts generated bytes");
            assert_eq!(
                format_links_list_ref(&parsed),
                raw,
                "generated links list must match browser-links format byte-for-byte"
            );
        }

        // Verify exact nested chain: root -> docs/ -> img/ -> logo.png
        let img_list_raw = std::str::from_utf8(&uploaded[4].2).unwrap();
        let img_list = parse_links_list_ref(img_list_raw).unwrap();
        let img_list_sha = registry::hex(&Sha256::digest(&uploaded[4].2));
        assert_eq!(img_list.entries.len(), 1);
        assert_eq!(img_list.by_name["logo.png"].kind, LinkKind::File);
        assert_eq!(img_list.by_name["logo.png"].cid, uploaded[1].3);
        assert_eq!(
            img_list.by_name["logo.png"].sha256.as_deref(),
            Some(registry::hex(&Sha256::digest(b"\x89PNG\r\n\x1a\nlogo")).as_str())
        );

        let docs_list_raw = std::str::from_utf8(&uploaded[5].2).unwrap();
        let docs_list = parse_links_list_ref(docs_list_raw).unwrap();
        let docs_list_sha = registry::hex(&Sha256::digest(&uploaded[5].2));
        assert_eq!(docs_list.entries.len(), 2);
        assert_eq!(docs_list.by_name["guide.html"].kind, LinkKind::File);
        assert_eq!(docs_list.by_name["guide.html"].cid, uploaded[0].3);
        assert_eq!(docs_list.by_name["img"].kind, LinkKind::Dir);
        assert_eq!(docs_list.by_name["img"].cid, uploaded[4].3);
        assert_eq!(docs_list.by_name["img"].sha256.as_deref(), Some(img_list_sha.as_str()));

        let root_list_raw = std::str::from_utf8(&uploaded[6].2).unwrap();
        let root_list = parse_links_list_ref(root_list_raw).unwrap();
        assert_eq!(root_cid, uploaded[6].3);
        assert_eq!(root_sha, registry::hex(&Sha256::digest(&uploaded[6].2)));
        assert_eq!(root_list.entries.len(), 3);
        assert_eq!(root_list.by_name["docs"].kind, LinkKind::Dir);
        assert_eq!(root_list.by_name["docs"].cid, uploaded[5].3);
        assert_eq!(root_list.by_name["docs"].sha256.as_deref(), Some(docs_list_sha.as_str()));
        assert_eq!(root_list.by_name["index.html"].cid, uploaded[2].3);
        assert_eq!(root_list.by_name["style.css"].cid, uploaded[3].3);
        assert!(!root_list.by_name.contains_key("link.txt"), "symlink must be skipped");
        assert!(!root_list.by_name.contains_key(".DS_Store"), "dotfile must be skipped");

        // Verify job log parses cleanly to done
        let log_text = std::fs::read_to_string(&log_path).unwrap();
        let prog = parse_folder_progress(&log_text, 4, 3, 7, 90);
        assert_eq!(prog.phase, "done");
        assert_eq!(prog.cid.as_deref(), Some(root_cid.as_str()));
        assert_eq!(prog.root_sha256.as_deref(), Some(root_sha.as_str()));
        assert_eq!(prog.files_done, 4);
        assert_eq!(prog.folders_done, 3);
        assert_eq!(prog.fee_spent.as_deref(), Some("19600000"));
        assert_eq!(prog.text, "Stored 4 files in 7 pieces · 1:30");

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(work);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[test]
    fn store_folder_enforces_caps_and_skips_symlinks_with_plain_reasons() {
        // 1. Too many files (> 64)
        let many = temp_folder("cap-many");
        for i in 0..=MAX_FOLDER_FILES {
            std::fs::write(many.join(format!("f{i:03}.txt")), b"x").unwrap();
        }
        let err = store_folder_request("chunktech", many.to_str().unwrap(), VALID_ACCOUNT, 1_000).unwrap_err();
        assert!(err.contains("64-file limit"), "{err}");
        let _ = std::fs::remove_dir_all(many);

        // 2. Single file > 128 MiB (sparse: nothing that long is written)
        let big_one = temp_folder("cap-big-file");
        let huge = std::fs::File::create(big_one.join("huge.bin")).unwrap();
        huge.set_len(MAX_FILE_BYTES + 1).unwrap();
        let err = inspect_folder(big_one.to_str().unwrap()).unwrap_err();
        assert!(err.contains("128 MiB per-file limit"), "{err}");
        let _ = std::fs::remove_dir_all(big_one);

        // 3. Total folder > 128 MiB (3 x 50 MiB = 150 MiB, each under the per-file limit)
        let big_total = temp_folder("cap-big-total");
        for i in 0..3 {
            std::fs::File::create(big_total.join(format!("part{i}.bin"))).unwrap().set_len(50 * 1024 * 1024).unwrap();
        }
        let err = inspect_folder(big_total.to_str().unwrap()).unwrap_err();
        assert!(err.contains("128 MiB total limit"), "{err}");
        let _ = std::fs::remove_dir_all(big_total);

        // 4. Symlink skipped; folder with only symlink + dotfile has no regular files; adding one regular file succeeds
        let sym_dir = temp_folder("cap-symlink");
        let target = temp_file("cap-symlink-target", "real.txt", b"outside");
        std::os::unix::fs::symlink(&target, sym_dir.join("escape.txt")).unwrap();
        std::fs::write(sym_dir.join(".hidden"), b"dot").unwrap();
        let err = inspect_folder(sym_dir.to_str().unwrap()).unwrap_err();
        assert!(err.contains("no regular files"), "{err}");

        std::fs::write(sym_dir.join("index.html"), b"hi").unwrap();
        let req = store_folder_request("chunktech", sym_dir.to_str().unwrap(), VALID_ACCOUNT, 1_000).unwrap();
        assert_eq!(req["kind"], STORE_FOLDER);
        assert_eq!(req["file_count"], 1);
        assert_eq!(req["folder_count"], 1);
        assert_eq!(req["pieces"], 2);
        assert_eq!(req["skipped_symlinks"], 1);
        assert_eq!(req["has_index"], true);

        // Root itself being a symlink is refused
        let root_link = std::env::temp_dir().join(format!("names-chunk-rootlink-{}", std::process::id()));
        let _ = std::fs::remove_file(&root_link);
        std::os::unix::fs::symlink(&sym_dir, &root_link).unwrap();
        let err = inspect_folder(root_link.to_str().unwrap()).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        let _ = std::fs::remove_file(&root_link);
        let _ = std::fs::remove_dir_all(sym_dir);
        let _ = std::fs::remove_dir_all(target.parent().unwrap());

        // 5. Nesting depth > 32 refused
        let deep = temp_folder("cap-depth");
        let mut cur = deep.clone();
        for i in 0..=MAX_FOLDER_DEPTH {
            cur = cur.join(format!("d{i}"));
        }
        std::fs::create_dir_all(&cur).unwrap();
        std::fs::write(cur.join("leaf.txt"), b"deep").unwrap();
        let err = inspect_folder(deep.to_str().unwrap()).unwrap_err();
        assert!(err.contains("32-level limit"), "{err}");
        let _ = std::fs::remove_dir_all(deep);

        // 6. Empty file, invalid segment name (space), relative path refused
        let bad = temp_folder("cap-bad-entry");
        std::fs::write(bad.join("empty.txt"), b"").unwrap();
        assert!(inspect_folder(bad.to_str().unwrap()).unwrap_err().contains("empty"));
        let _ = std::fs::remove_file(bad.join("empty.txt"));
        std::fs::write(bad.join("my photo.png"), b"png").unwrap();
        assert!(inspect_folder(bad.to_str().unwrap()).unwrap_err().contains("no spaces"));
        let _ = std::fs::remove_dir_all(bad);
        assert!(inspect_folder("relative/folder").unwrap_err().contains("full path"));
    }

    #[test]
    fn store_folder_mid_failure_stops_immediately_without_writing_links_lists() {
        let root = temp_folder("mid-fail");
        let work = temp_folder("mid-fail-work");
        std::fs::write(root.join("a.txt"), b"first").unwrap();
        std::fs::write(root.join("b.txt"), b"second").unwrap();
        std::fs::write(root.join("c.txt"), b"third").unwrap();

        let check = inspect_folder(root.to_str().unwrap()).unwrap();
        let log_path = work.join("job.log");
        let mut calls: Vec<(String, String)> = Vec::new();
        let err = run_folder_plan(&check, &work, &log_path, |path, mime, _state, pieces| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            calls.push((name.clone(), mime.to_owned()));
            if name == "b.txt" {
                return Err("not enough LEZ".to_owned());
            }
            let (cid, hash) = cid_for_byte(calls.len() as u8);
            Ok(PutOutcome {
                cid,
                hash,
                total: pieces,
                fee_spent: Some("2800000".to_owned()),
            })
        })
        .unwrap_err();

        assert!(err.contains("b.txt") && err.contains("not enough LEZ"), "{err}");
        // Stopped right after b.txt: c.txt and lns-links were NEVER uploaded
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[0].0, "a.txt");
        assert_eq!(calls[1].0, "b.txt");
        assert!(!calls.iter().any(|(_, m)| m == LINKS_CONTENT_TYPE));

        let log_text = std::fs::read_to_string(&log_path).unwrap();
        let prog = parse_folder_progress(&log_text, 3, 1, 4, 25);
        assert_eq!(prog.phase, "failed");
        assert_eq!(prog.cid, None);
        assert_eq!(prog.files_done, 1);
        assert!(prog.error.as_deref().unwrap_or_default().contains("b.txt"));

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(work);
    }

    #[test]
    fn content_hashes_detect_same_size_changes_and_put_args_pass_max_fee() {
        let file = temp_file("hash-swap", "data.bin", b"aaaaaaaa");
        let r1 = store_file_request(
            "chunktech",
            file.to_str().unwrap(),
            "",
            VALID_ACCOUNT,
            1_000,
            None,
        )
        .unwrap();
        std::fs::write(&file, b"bbbbbbbb").unwrap();
        let r2 = store_file_request(
            "chunktech",
            file.to_str().unwrap(),
            "",
            VALID_ACCOUNT,
            1_000,
            None,
        )
        .unwrap();
        assert_eq!(r1["size"], r2["size"]);
        assert_ne!(
            r1["sha256"], r2["sha256"],
            "same-size content change must change sha256"
        );
        let _ = std::fs::remove_dir_all(file.parent().unwrap());

        let dir = temp_folder("digest-swap");
        std::fs::write(dir.join("a.txt"), b"1111").unwrap();
        let f1 = inspect_folder(dir.to_str().unwrap()).unwrap();
        std::fs::write(dir.join("a.txt"), b"2222").unwrap();
        let f2 = inspect_folder(dir.to_str().unwrap()).unwrap();
        assert_eq!(f1.total_size, f2.total_size);
        assert_ne!(
            f1.plan_digest, f2.plan_digest,
            "same-size folder edit must change plan_digest"
        );
        let _ = std::fs::remove_dir_all(dir);

        let args = chunk_put_args(
            "ACC",
            "text/plain",
            Path::new("/tmp/s.json"),
            "/tmp/f.txt",
            Some(9_000_000),
        );
        assert!(
            args.windows(2).any(|w| w == ["--max-fee", "9000000"]),
            "{args:?}"
        );
        let no_cap = chunk_put_args(
            "ACC",
            "text/plain",
            Path::new("/tmp/s.json"),
            "/tmp/f.txt",
            None,
        );
        assert!(!no_cap.iter().any(|a| a == "--max-fee"), "{no_cap:?}");
    }
}
