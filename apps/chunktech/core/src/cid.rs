//! `lez-chunk` CIDv1 encoding/decoding and LNS `cid` text record payload helpers.

use serde_json::{json, Value};

/// Default LEZ v0.4.1 `lez-chunk` format v2 program ID (`networks/lez-testnet.json`).
pub const DEFAULT_CHUNK_PROGRAM: &str = "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb";

/// Legacy format v1 `lez-chunk` program ID (read-compatible).
pub const LEGACY_CHUNK_PROGRAM: &str = "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE";

/// LNS text record key storing a file or folder root's `lez-chunk` CID.
pub const CID_TEXT_KEY: &str = "cid";

/// Earlier LNS text record key cleared when setting `cid` on an existing name.
pub const OLD_CHUNK_TEXT_KEY: &str = "chunk";

/// Address prefix for hex manifest transaction hashes (`lezchunk:<64 hex>`).
pub const ADDRESS_PREFIX: &str = "lezchunk:";

/// Prefix used when binding a name-pointing request to an in-flight upload ID.
pub const PENDING_UPLOAD_PREFIX: &str = "pending:";

/// Encodes a 32-byte manifest transaction hash as a `lez-chunk` CIDv1 (`z…`).
pub fn encode_cid(manifest_tx_hash: &[u8; 32]) -> String {
    lez_chunk_core::encode_cid(manifest_tx_hash)
}

/// Decodes a `lez-chunk` CIDv1 (`z…`) into its 32-byte manifest transaction hash.
pub fn decode_cid(cid: &str) -> Result<[u8; 32], String> {
    lez_chunk_core::decode_cid(cid)
}

/// Parses a `lez-chunk` CID (`z…`), `lezchunk:<64 hex>`, `0x<64 hex>`, or bare 64-char hex.
/// Returns `(canonical_cid, lowercase_hex_64)`.
pub fn parse_chunk_address(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('z') {
        let bytes = decode_cid(trimmed)?;
        let canonical = encode_cid(&bytes);
        return Ok((canonical, hex::encode(bytes)));
    }
    let hex_part = trimmed
        .strip_prefix(ADDRESS_PREFIX)
        .or_else(|| trimmed.strip_prefix("LEZCHUNK:"))
        .unwrap_or(trimmed);
    let hex_part = hex_part
        .strip_prefix("0x")
        .or_else(|| hex_part.strip_prefix("0X"))
        .unwrap_or(hex_part);
    let bytes = lez_chunk_core::hex_decode_32(hex_part)
        .map_err(|_| "Enter a file CID (z…), lezchunk:<64 hex>, or 64 hex characters.".to_owned())?;
    let cid = encode_cid(&bytes);
    Ok((cid, hex::encode(bytes)))
}

/// Parses a `"pending:<upload_id>"` reference; returns `Some(upload_id)` when valid.
pub fn parse_pending_ref(raw: &str) -> Option<&str> {
    let rest = raw.trim().strip_prefix(PENDING_UPLOAD_PREFIX)?;
    if rest.is_empty()
        || rest.len() > 64
        || !rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    Some(rest)
}

/// Shortens a CID for compact UI display (`zz3MgqSM51…VEAxNp`).
pub fn short_cid(cid: &str) -> String {
    if cid.len() <= 20 {
        return cid.to_owned();
    }
    format!("{}…{}", &cid[..10], &cid[cid.len() - 6..])
}

/// Normalizes a typed LNS name (`"@MyCat.LEZ"`, `"lns://mycat"`, `"mycat"` -> `"mycat"`).
pub fn normalize_name(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some(rest) = s.strip_prefix("lns://") {
        s = rest.to_owned();
    } else if let Some(rest) = s.strip_prefix("lns:") {
        s = rest.to_owned();
    }
    if let Some(rest) = s.strip_prefix('@') {
        s = rest.to_owned();
    }
    if let Some(rest) = s.strip_suffix(".lez") {
        s = rest.to_owned();
    }
    s
}

/// Validates a normalized LNS name (top-level or 1-level subname).
pub fn validate_name(raw: &str) -> Result<String, String> {
    let name = normalize_name(raw);
    if name.is_empty() {
        return Err("Enter an LNS name, such as mycat.".to_owned());
    }
    let check_label = |label: &str| -> Result<(), String> {
        if label.is_empty() || label.len() > 32 {
            return Err("A name label is 1 to 32 characters (a-z, 0-9, or '-').".to_owned());
        }
        if !label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            return Err("Use only lowercase letters (a-z), digits (0-9), or '-'.".to_owned());
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err("A name can't start or end with '-'.".to_owned());
        }
        if label.contains("--") {
            return Err("A name can't contain '--'.".to_owned());
        }
        Ok(())
    };
    if let Some((sub, parent)) = name.split_once('.') {
        if parent.contains('.') {
            return Err("Subnames may only have one level (label.parent).".to_owned());
        }
        check_label(sub)?;
        check_label(parent)?;
    } else {
        check_label(&name)?;
        if name.len() <= 2 {
            return Err("1- and 2-character names are reserved; choose at least 3 characters.".to_owned());
        }
    }
    Ok(name)
}

/// Builds the arguments for Names Wallet's generic `propose_set_text(name, key, value, summary, options_json)`
/// call to point `name` at a ChunkTech `lez-chunk` CID (clearing any legacy `chunk` text record).
pub fn set_cid_request_args(name: &str, cid_or_addr: &str, register_if_free: bool) -> Result<Value, String> {
    let clean_name = validate_name(name)?;
    let (cid, hex) = parse_chunk_address(cid_or_addr)?;
    let summary = format!("Point {clean_name}.lez at file {}", short_cid(&cid));
    let options = json!({
        "clear_keys": [OLD_CHUNK_TEXT_KEY],
        "register_if_free": register_if_free,
        "term": "1y",
    });
    Ok(json!({
        "name": clean_name,
        "key": CID_TEXT_KEY,
        "value": cid,
        "hex": hex,
        "summary": summary,
        "options_json": options.to_string(),
    }))
}
