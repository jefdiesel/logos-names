//! ChunkTech Core (`chunktech_core` v0.2.0).
//!
//! Owns all ChunkTech-specific logic independently of Names Wallet:
//! - File inspection, zstd auto-compression, and `lez-chunk` v1/v2 instruction encoding (`chunking`).
//! - Folder walking and `# lns-links/1` links list formatting (`folder`).
//! - `lez-chunk` CIDv1 encoding/decoding and LNS `cid` text record payloads (`cid`).
//! - Persistent pending upload store (`pending`).
//!
//! ChunkTech asks Names Wallet to sign through Names' frozen generic interface (`WALLET-API.md`):
//! - `propose_calls` for file pieces + manifests (one approval per file via `tx_refs`) and folder batches.
//! - `propose_set_text` for pointing an LNS name's `cid` text record at the stored CID.
//!
//! When Names Wallet is missing, ChunkTech can pay through Basecamp's own LEZ Wallet instead
//! (`lez_core` 0.8.0 or later): `lezpay` holds the calls, `lezrun` the approval and the batch
//! runner (`lez_*` methods). Nothing is sent before `lez_start`, ChunkTech's own approval.

pub mod chunking;
pub mod cid;
pub mod folder;
pub mod lezpay;
mod lezrun;
pub mod pending;

#[cfg(test)]
mod lez_tests;
#[cfg(test)]
mod tests;

use chunking::{estimate_upload_fees, prepare_file_upload, sheet_pieces_note};
use cid::{
    parse_chunk_address, parse_pending_ref, set_cid_request_args, validate_name,
    DEFAULT_CHUNK_PROGRAM,
};
use folder::{inspect_folder, prepare_folder_files_batch};
use lez_chunk_core::ENCODING_ZSTD;
use pending::{PendingNameBinding, PendingStore, PendingUpload};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

static NEXT_UPLOAD_SEQ: AtomicU64 = AtomicU64::new(1);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn fresh_upload_id() -> String {
    let seq = NEXT_UPLOAD_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("ct-{}-{seq}", now_ms())
}

fn reply(result: Result<Value, String>) -> String {
    match result {
        Ok(value) => json!({ "success": true, "value": value, "error": null }).to_string(),
        Err(error) => json!({ "success": false, "value": null, "error": error }).to_string(),
    }
}

/// Stateful ChunkTech Core module behind JSON-in/JSON-out calls (wrapped by `rust-lib`).
pub struct Module {
    store: PendingStore,
    data_dir: PathBuf,
    /// Test-LEZ asks under way or answered, by account hex (`lezrun::lez_faucet`).
    faucet: Arc<Mutex<BTreeMap<String, Value>>>,
    http: Arc<dyn lezpay::Http>,
}

impl Module {
    pub fn new(data_dir: PathBuf) -> Self {
        Self::with_http(data_dir, Arc::new(lezpay::Curl))
    }

    /// With another way to reach the faucet (the tests' stand-in).
    pub fn with_http(data_dir: PathBuf, http: Arc<dyn lezpay::Http>) -> Self {
        Self {
            store: PendingStore::load(&data_dir),
            data_dir,
            faucet: Arc::new(Mutex::new(BTreeMap::new())),
            http,
        }
    }

    pub fn version(&self) -> String {
        reply(Ok(json!({
            "version": VERSION,
            "default_program": DEFAULT_CHUNK_PROGRAM,
            "legacy_program": cid::LEGACY_CHUNK_PROGRAM,
            "max_file_bytes": chunking::MAX_FILE_BYTES,
            "max_folder_files": folder::MAX_FOLDER_FILES,
            "max_folder_bytes": folder::MAX_FOLDER_BYTES,
            "lez_wallet": {
                "module": lezpay::LEZ_MODULE,
                "needed": lezpay::version_text(lezpay::MIN_VERSION),
                "app": lezpay::LEZ_WALLET_APP,
                "faucet": lezpay::FAUCET_URL,
            },
        })))
    }

    /// Inspects, compresses (auto), chunks a file, stores it in the pending store, and returns
    /// `{ upload_id, calls_json, summary, options_json, ... }` for `names.propose_calls(...)`.
    pub fn prepare_file(&mut self, path: &str, mime: &str, program_id: &str) -> String {
        reply(self.prepare_file_as(path, mime, program_id, false))
    }

    /// `prepare_file`, or (`lez`) the same plan paid through LEZ Wallet: its transactions are
    /// kept under `<data dir>/lez/<upload id>/` for the runner instead of going to Names Wallet.
    fn prepare_file_as(&mut self, path: &str, mime: &str, program_id: &str, lez: bool) -> Result<Value, String> {
        {
            let prep = prepare_file_upload(path, mime, program_id)?;
            let upload_id = fresh_upload_id();
            let pieces = u64::from(prep.prepared.bundle.total);
            let total_calls = prep.calls.len();
            let lez_items = if lez { Some(self.lez_keep_batch(&upload_id, &prep.calls)?) } else { None };
            let calls_json = if lez { String::new() } else { Value::Array(prep.calls).to_string() };
            let compressed = prep.prepared.encoding == ENCODING_ZSTD;

            let record = PendingUpload {
                upload_id: upload_id.clone(),
                kind: "file".to_owned(),
                program_id: prep.program_id.clone(),
                names_request_id: None,
                filename: prep.check.filename.clone(),
                size: prep.check.size,
                stored_size: prep.prepared.bundle.total_size,
                compressed,
                compress_note: prep.compress_note.clone(),
                pieces,
                total_calls,
                manifest_item_index: Some(prep.manifest_index),
                folder_phase: None,
                folder_files: Vec::new(),
                folder_dirs: Vec::new(),
                pending_manifests: Vec::new(),
                file_cids: BTreeMap::new(),
                dir_cids: BTreeMap::new(),
                has_index: false,
                skipped_symlinks: Vec::new(),
                pending_name: None,
                state: "prepared".to_owned(),
                completed_calls: 0,
                paused: false,
                progress: if lez {
                    format!("Ready: choose a LEZ Wallet account and check the fee ({}).", prep.time_note)
                } else {
                    format!("Ready to approve in Names Wallet ({}).", prep.time_note)
                },
                cid: None,
                hash: None,
                root_sha256: None,
                fee_spent: None,
                error: None,
                created_ms: now_ms(),
                payer: if lez { "lez".to_owned() } else { String::new() },
                lez: lez_items.map(|items| lezpay::LezRun { items, ..lezpay::LezRun::default() }),
            };
            self.store.insert(record)?;

            let mut out = json!({
                "upload_id": upload_id,
                "kind": "file",
                "program_id": prep.program_id,
                "filename": prep.check.filename,
                "mime": prep.check.mime,
                "size": prep.check.size,
                "stored_size": prep.prepared.bundle.total_size,
                "compressed": compressed,
                "compress_note": prep.compress_note,
                "pieces": pieces,
                "total": total_calls,
                "fee_about": prep.fee_about.to_string(),
                "fee_at_most": prep.fee_at_most.to_string(),
                "fee_note": prep.fee_note,
                "time_note": prep.time_note,
                "calls_json": calls_json,
                "summary": prep.summary,
                "options_json": "{}",
            });
            if lez {
                Self::lez_reply_shape(&mut out);
            }
            Ok(out)
        }
    }

    /// Walks a folder, prepares Phase 1 (all files' pieces + manifests), stores the plan in the
    /// pending store, and returns `{ upload_id, calls_json, summary, options_json, ... }`.
    pub fn prepare_folder(&mut self, path: &str, program_id: &str) -> String {
        reply(self.prepare_folder_as(path, program_id, false))
    }

    /// `prepare_folder`, or (`lez`) the same plan paid through LEZ Wallet.
    fn prepare_folder_as(&mut self, path: &str, program_id: &str, lez: bool) -> Result<Value, String> {
        {
            let check = inspect_folder(path)?;
            let program = if program_id.trim().is_empty() {
                DEFAULT_CHUNK_PROGRAM.to_owned()
            } else {
                program_id.trim().to_owned()
            };
            let prep = prepare_folder_files_batch(check, &program)?;
            let upload_id = fresh_upload_id();
            let total_calls = prep.calls.len();
            let lez_items = if lez { Some(self.lez_keep_batch(&upload_id, &prep.calls)?) } else { None };
            let calls_json = if lez { String::new() } else { Value::Array(prep.calls).to_string() };
            let (fee_about, fee_at_most, fee_note) =
                estimate_upload_fees(prep.total_stored_bytes, prep.total_pieces);
            let time_note = sheet_pieces_note(prep.total_pieces);
            let file_count = prep.check.files.len();
            let folder_count = prep.check.dirs.len();
            let summary = format!(
                "Publish folder {} ({file_count} {}, {total_calls}tx) on LEZ via lez-chunk",
                prep.check.folder_name,
                if file_count == 1 { "file" } else { "files" }
            );

            let record = PendingUpload {
                upload_id: upload_id.clone(),
                kind: "folder".to_owned(),
                program_id: program.clone(),
                names_request_id: None,
                filename: prep.check.folder_name.clone(),
                size: prep.check.total_size,
                stored_size: prep.total_stored_bytes,
                compressed: prep.total_stored_bytes < prep.check.total_size,
                compress_note: String::new(),
                pieces: prep.total_pieces,
                total_calls,
                manifest_item_index: None,
                folder_phase: Some("files".to_owned()),
                folder_files: prep.check.files,
                folder_dirs: prep.check.dirs,
                pending_manifests: prep
                    .file_manifest_indices
                    .into_iter()
                    .map(|(rel, idx)| (rel, idx, None, None))
                    .collect(),
                file_cids: BTreeMap::new(),
                dir_cids: BTreeMap::new(),
                has_index: prep.check.has_index,
                skipped_symlinks: prep.check.skipped_symlinks.clone(),
                pending_name: None,
                state: "prepared".to_owned(),
                completed_calls: 0,
                paused: false,
                progress: if lez {
                    format!("Ready: choose a LEZ Wallet account and check the fee ({time_note}).")
                } else {
                    format!("Ready to approve in Names Wallet ({time_note}).")
                },
                cid: None,
                hash: None,
                root_sha256: None,
                fee_spent: None,
                error: None,
                created_ms: now_ms(),
                payer: if lez { "lez".to_owned() } else { String::new() },
                lez: lez_items.map(|items| lezpay::LezRun { items, ..lezpay::LezRun::default() }),
            };
            self.store.insert(record)?;

            let mut out = json!({
                "upload_id": upload_id,
                "kind": "folder",
                "program_id": program,
                "folder_name": prep.check.folder_name,
                "filename": prep.check.folder_name,
                "file_count": file_count,
                "folder_count": folder_count,
                "size": prep.check.total_size,
                "stored_size": prep.total_stored_bytes,
                "pieces": prep.total_pieces,
                "total": total_calls,
                "has_index": prep.check.has_index,
                "skipped_symlinks": prep.check.skipped_symlinks,
                "fee_about": fee_about.to_string(),
                "fee_at_most": fee_at_most.to_string(),
                "fee_note": fee_note,
                "time_note": time_note,
                "calls_json": calls_json,
                "summary": summary,
                "options_json": "{}",
            });
            if lez {
                Self::lez_reply_shape(&mut out);
            }
            Ok(out)
        }
    }

    pub fn attach_request(&mut self, upload_id: &str, request_id: &str) -> String {
        reply((|| {
            let req = request_id.trim();
            if req.is_empty() {
                return Err("request_id is required".to_owned());
            }
            let upload = self
                .store
                .get_mut(upload_id.trim())
                .ok_or_else(|| format!("unknown upload {upload_id}"))?;
            upload.names_request_id = Some(req.to_owned());
            if upload.state == "prepared" {
                upload.state = "pending".to_owned();
            }
            let view = upload.view();
            self.store.save()?;
            Ok(view)
        })())
    }

    pub fn update_upload(&mut self, upload_id: &str, status_json: &str) -> String {
        reply((|| {
            let status: Value = serde_json::from_str(status_json.trim())
                .map_err(|e| format!("invalid status_json: {e}"))?;
            self.store.apply_names_status(upload_id.trim(), &status)
        })())
    }

    pub fn list_pending(&self) -> String {
        reply(Ok(Value::Array(self.store.list())))
    }

    pub fn forget_upload(&mut self, upload_id: &str) -> String {
        let id = upload_id.trim();
        if let Ok(safe) = lezpay::safe_upload_id(id) {
            let _ = std::fs::remove_dir_all(self.lez_dir(safe));
        }
        reply(self.store.forget(id).map(|removed| json!({ "removed": removed })))
    }

    /// Prepares a Names Wallet generic `propose_set_text` call for pointing `name` at a file CID
    /// (or binds `name` to an in-flight upload when `target` is `"pending:<upload_id>"`).
    pub fn prepare_point_name(
        &mut self,
        name: &str,
        target: &str,
        register_if_free: bool,
    ) -> String {
        reply((|| {
            let clean_name = validate_name(name)?;
            if let Some(upload_id) = parse_pending_ref(target) {
                let upload = self
                    .store
                    .get_mut(upload_id)
                    .ok_or_else(|| "that upload wasn't found".to_owned())?;
                if let Some(cid) = upload.cid.clone() {
                    let set_text = set_cid_request_args(&clean_name, &cid, register_if_free)?;
                    return Ok(json!({ "ready": true, "set_text": set_text }));
                }
                if matches!(upload.state.as_str(), "failed" | "rejected" | "cancelled" | "expired") {
                    return Err("that upload didn't finish; store the file again first".to_owned());
                }
                upload.pending_name = Some(PendingNameBinding {
                    name: clean_name.clone(),
                    register_if_free,
                });
                self.store.save()?;
                return Ok(json!({
                    "ready": false,
                    "waiting_upload": upload_id,
                    "name": clean_name,
                    "progress": format!("Waiting for upload to finish before pointing {clean_name}.lez…"),
                }));
            }
            let set_text = set_cid_request_args(&clean_name, target, register_if_free)?;
            Ok(json!({ "ready": true, "set_text": set_text }))
        })())
    }

    pub fn parse_address(&self, raw: &str) -> String {
        reply(
            parse_chunk_address(raw)
                .map(|(cid, hex)| json!({ "cid": cid, "address": cid, "hex": hex })),
        )
    }
}
