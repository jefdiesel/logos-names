//! File inspection, zstd auto-compression, `lez-chunk` v1/v2 instruction encoding, and
//! Names Wallet `calls` batch building (with `tx_refs` for single-approval uploads).

use crate::cid::DEFAULT_CHUNK_PROGRAM;
use lez_chunk_core::{
    Instruction, Prepared, ENCODING_NONE, ENCODING_ZSTD, MAX_FILENAME, MAX_MIME, MAX_PIECE,
    MAX_PIECE_V1, VERSION_1, VERSION_2,
};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

/// Maximum file size ChunkTech uploads (128 MiB).
pub const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// Default v2 piece size (448 KiB: fits under LEZ's 500 KB storage-gas block target).
pub const DEFAULT_V2_PIECE_SIZE: u32 = MAX_PIECE as u32;

/// Minimum compression savings (%) before zstd is selected in auto mode.
pub const AUTO_COMPRESS_MIN_GAIN: u64 = 5;

/// Rough v2 pieces-per-block rate for duration estimation (one 448 KiB piece per block,
/// or up to 15 64 KiB pieces per block).
pub const PIECES_PER_BLOCK_V1: u64 = 15;

/// Floor LEZ storage fee per byte (8 base units/byte).
pub const MIN_BASE_FEE: u128 = 8;

/// Decodes a local path or `file://` URL from a file dialog into a filesystem path.
pub fn decode_local_path(raw: &str, empty_err: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(empty_err.to_owned());
    }
    let path = if let Some(rest) = trimmed.strip_prefix("file://localhost/") {
        format!("/{}", percent_decode(rest))
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        percent_decode(rest)
    } else {
        trimmed.to_owned()
    };
    if !path.starts_with('/') {
        return Err("Give the full path (starting with /).".to_owned());
    }
    if path.contains('\0') {
        return Err("The path contains an invalid character.".to_owned());
    }
    Ok(path)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Guesses a MIME content type from a file's extension.
pub fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("csv") => "text/csv; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("pdf") => "application/pdf",
        Some("wasm") => "application/wasm",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("xml") => "application/xml",
        Some("zip") => "application/zip",
        Some("gz") => "application/gzip",
        Some("tar") => "application/x-tar",
        _ => "application/octet-stream",
    }
}

/// Validated local file metadata.
#[derive(Debug, Clone)]
pub struct FileCheck {
    pub path: String,
    pub filename: String,
    pub mime: String,
    pub size: u64,
}

/// Inspects and validates a local file for upload.
pub fn inspect_file(raw_path: &str, raw_mime: &str) -> Result<FileCheck, String> {
    let path_str = decode_local_path(raw_path, "Choose a file to store on LEZ.")?;
    let path = Path::new(&path_str);
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read file: {e}"))?;
    if !meta.is_file() {
        return Err("Choose a regular file, not a folder or special file.".to_owned());
    }
    let size = meta.len();
    if size == 0 {
        return Err("Empty files can't be stored on LEZ.".to_owned());
    }
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "This file is {}, over the {} limit.",
            format_size(size),
            format_size(MAX_FILE_BYTES)
        ));
    }
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "File name must be valid UTF-8.".to_owned())?
        .to_owned();
    if filename.len() > MAX_FILENAME || filename.chars().any(char::is_control) {
        return Err(format!("File name must be at most {MAX_FILENAME} bytes with no control characters."));
    }
    let mime = if raw_mime.trim().is_empty() {
        guess_mime(path).to_owned()
    } else {
        let m = raw_mime.trim().to_owned();
        if m.len() > MAX_MIME || m.chars().any(char::is_control) {
            return Err(format!("MIME type must be at most {MAX_MIME} bytes with no control characters."));
        }
        m
    };
    Ok(FileCheck { path: path_str, filename, mime, size })
}

/// Chooses raw vs zstd (saving >= 5%) and prepares pieces using `lez_chunk_core`.
pub fn prepare_bytes_auto(data: &[u8], piece_size: u32) -> Result<Prepared, String> {
    let raw = lez_chunk_core::prepare(data, piece_size, ENCODING_NONE)?;
    if let Ok(compressed) = lez_chunk_core::prepare(data, piece_size, ENCODING_ZSTD) {
        let raw_len = raw.bundle.total_size;
        let cmp_len = compressed.bundle.total_size;
        if cmp_len < raw_len {
            let saved_pct = (raw_len - cmp_len).saturating_mul(100) / raw_len.max(1);
            if saved_pct >= AUTO_COMPRESS_MIN_GAIN {
                return Ok(compressed);
            }
        }
    }
    Ok(raw)
}

/// Exact Borsh byte offset of `piece_txs[0]` inside `borsh::to_vec(&Instruction::Manifest(m))`:
/// 1 (enum tag) + 1 (version) + 32 (root) + 8 (total_size) + 4 (piece_size) + 4 (total)
/// + 32 (file_sha256) + 4 + filename.len() + 4 + mime.len() + 4 (Vec len) = 94 + filename + mime.
pub fn manifest_piece_txs_offset(filename: &str, mime: &str) -> usize {
    94 + filename.len() + mime.len()
}

/// Encodes one prepared file (`Prepared`) into an ordered list of Names Wallet `calls` JSON
/// objects: `total` `Instruction::Piece` calls followed by 1 `Instruction::Manifest` call whose
/// `tx_refs` patch each `piece_txs[i]` slot from the confirmed piece transactions.
///
/// `base_index` is the starting index in the enclosing `calls` array (0 for a single file;
/// cumulative offset when packing multiple files into one batch for a folder).
pub fn build_file_calls(
    prepared: &Prepared,
    filename: &str,
    mime: &str,
    program_id: &str,
    base_index: usize,
) -> Result<(Vec<Value>, usize), String> {
    let program = if program_id.trim().is_empty() {
        DEFAULT_CHUNK_PROGRAM
    } else {
        program_id.trim()
    };
    let total = prepared.bundle.total as usize;
    let mut calls = Vec::with_capacity(total + 1);
    for (i, piece_bytes) in prepared.bundle.pieces.iter().enumerate() {
        let inst = Instruction::Piece {
            root: prepared.bundle.root,
            index: i as u32,
            total: prepared.bundle.total,
            data: piece_bytes.clone(),
        };
        let bytes = borsh::to_vec(&inst).map_err(|e| format!("borsh piece encode: {e}"))?;
        calls.push(json!({
            "program_id": program,
            "accounts": [],
            "instruction_hex": hex::encode(bytes),
            "label": format!("{filename} · piece {} of {total}", i + 1),
        }));
    }

    let version = if prepared.encoding == ENCODING_NONE && (prepared.bundle.piece_size as usize) <= MAX_PIECE_V1 {
        VERSION_1
    } else {
        VERSION_2
    };
    let placeholder_txs = vec![[0u8; 32]; total];
    let manifest = prepared.manifest(version, filename.to_owned(), mime.to_owned(), placeholder_txs)?;
    let manifest_bytes = borsh::to_vec(&Instruction::Manifest(manifest))
        .map_err(|e| format!("borsh manifest encode: {e}"))?;
    let base_off = manifest_piece_txs_offset(filename, mime);
    let tx_refs: Vec<Value> = (0..total)
        .map(|i| {
            json!({
                "offset": base_off + i * 32,
                "from_item": base_index + i,
            })
        })
        .collect();

    let manifest_index = base_index + total;
    calls.push(json!({
        "program_id": program,
        "accounts": [],
        "instruction_hex": hex::encode(manifest_bytes),
        "label": format!("{filename} · manifest"),
        "tx_refs": tx_refs,
    }));

    Ok((calls, manifest_index))
}

/// Complete prepared single-file upload ready to send to Names Wallet `propose_calls`.
pub struct PreparedFileUpload {
    pub check: FileCheck,
    pub prepared: Prepared,
    pub calls: Vec<Value>,
    pub manifest_index: usize,
    pub program_id: String,
    pub summary: String,
    pub fee_about: u128,
    pub fee_at_most: u128,
    pub fee_note: String,
    pub time_note: String,
    pub compress_note: String,
}

/// Inspects, compresses (auto), chunks, and builds the Names Wallet `propose_calls` batch
/// for a single local file.
pub fn prepare_file_upload(raw_path: &str, raw_mime: &str, program_id: &str) -> Result<PreparedFileUpload, String> {
    let check = inspect_file(raw_path, raw_mime)?;
    let data = fs::read(&check.path).map_err(|e| format!("Cannot read file: {e}"))?;
    if data.len() as u64 != check.size {
        return Err("File changed while reading; try again.".to_owned());
    }
    let program = if program_id.trim().is_empty() {
        DEFAULT_CHUNK_PROGRAM.to_owned()
    } else {
        program_id.trim().to_owned()
    };
    let prepared = prepare_bytes_auto(&data, DEFAULT_V2_PIECE_SIZE)?;
    let (calls, manifest_index) = build_file_calls(&prepared, &check.filename, &check.mime, &program, 0)?;

    let pieces = u64::from(prepared.bundle.total);
    let compressed = prepared.encoding == ENCODING_ZSTD;
    let compress_note = if compressed {
        format_compress_note(check.size, prepared.bundle.total_size)
    } else {
        String::new()
    };
    let (fee_about, fee_at_most, fee_note) = estimate_upload_fees(prepared.bundle.total_size, pieces);
    let time_note = sheet_pieces_note(pieces);
    let summary = format!(
        "Store {} ({}, {} {}, {}tx) on LEZ via lez-chunk",
        check.filename,
        format_size(check.size),
        pieces,
        if pieces == 1 { "piece" } else { "pieces" },
        calls.len()
    );

    Ok(PreparedFileUpload {
        check,
        prepared,
        calls,
        manifest_index,
        program_id: program,
        summary,
        fee_about,
        fee_at_most,
        fee_note,
        time_note,
        compress_note,
    })
}

/// Rough fee estimate matching LEZ v2 `lez-chunk` execution + storage floor.
pub fn estimate_upload_fees(stored_bytes: u64, pieces: u64) -> (u128, u128, String) {
    let tx_count = u128::from(pieces.saturating_add(1));
    let billed_bytes = u128::from(stored_bytes).saturating_add(tx_count.saturating_mul(440));
    let exec_cycles = u128::from(pieces)
        .saturating_mul(5_050)
        .saturating_add((u128::from(stored_bytes) * 1525) / 1000)
        .saturating_add(7_900 + u128::from(pieces) * 400);
    let about = billed_bytes
        .saturating_mul(MIN_BASE_FEE)
        .saturating_add(exec_cycles.saturating_mul(10));
    let at_most = about.saturating_mul(3).div_ceil(2).max(about);
    let note = format!("about {} LEZ, at most {} LEZ", grouped_u128(about), grouped_u128(at_most));
    (about, at_most, note)
}

pub fn estimate_blocks(pieces: u64) -> u64 {
    pieces.max(1).saturating_add(1)
}

pub fn sheet_pieces_note(pieces: u64) -> String {
    let mins = estimate_blocks(pieces).max(1);
    format!(
        "{pieces} {}, about {mins} min",
        if pieces == 1 { "piece" } else { "pieces" }
    )
}

pub fn format_compress_note(original: u64, stored: u64) -> String {
    format!("compressed: {} → {}", format_size(original), format_size(stored))
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        let kib = bytes as f64 / 1024.0;
        if kib < 10.0 {
            format!("{kib:.1} KiB")
        } else {
            format!("{} KiB", kib.round() as u64)
        }
    } else {
        let mib = bytes as f64 / (1024.0 * 1024.0);
        if mib < 10.0 {
            format!("{mib:.2} MiB")
        } else {
            format!("{mib:.1} MiB")
        }
    }
}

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
