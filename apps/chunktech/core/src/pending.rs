//! Persistent pending upload store (`<data_dir>/pending.json`, atomic mode 0600 write).
//!
//! Tracks active and completed ChunkTech uploads (files and folders), maps Names Wallet
//! `request_status` responses into ChunkTech progress & CIDs, and holds pending-name bindings
//! until an upload finishes.

use crate::cid::{encode_cid, set_cid_request_args};
use crate::folder::{build_ready_links_batch, FolderFile};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_KEPT_UPLOADS: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingNameBinding {
    pub name: String,
    pub register_if_free: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingUpload {
    pub upload_id: String,
    /// `"file"` or `"folder"`
    pub kind: String,
    pub program_id: String,
    pub names_request_id: Option<String>,
    pub filename: String,
    pub size: u64,
    pub stored_size: u64,
    pub compressed: bool,
    pub compress_note: String,
    pub pieces: u64,
    pub total_calls: usize,
    /// For `"file"`: index in Names' `calls` batch holding the Manifest transaction.
    pub manifest_item_index: Option<usize>,
    /// For `"folder"`: phase `"files"` | `"links"` | `"done"`.
    pub folder_phase: Option<String>,
    pub folder_files: Vec<FolderFile>,
    pub folder_dirs: Vec<String>,
    /// Current batch's `(rel_path_or_dir, manifest_item_index, optional_sha, optional_size)` mapping.
    pub pending_manifests: Vec<(String, usize, Option<String>, Option<u64>)>,
    /// Completed file CIDs (`rel_path -> cid`).
    pub file_cids: BTreeMap<String, String>,
    /// Completed folder links-list CIDs (`dir_rel -> (cid, sha256, size)`).
    pub dir_cids: BTreeMap<String, (String, String, u64)>,
    pub has_index: bool,
    pub skipped_symlinks: Vec<String>,
    /// Optional LNS name waiting for this upload to finish before issuing `propose_set_text`.
    pub pending_name: Option<PendingNameBinding>,
    /// `"prepared" | "pending" | "running" | "done" | "failed" | "rejected" | "cancelled" | "expired"`
    pub state: String,
    pub completed_calls: usize,
    pub paused: bool,
    pub progress: String,
    pub cid: Option<String>,
    pub hash: Option<String>,
    pub root_sha256: Option<String>,
    pub fee_spent: Option<String>,
    pub error: Option<String>,
    pub created_ms: u64,
    /// Who signs and pays: "" = Names Wallet (every upload before 0.2.0), "lez" = LEZ Wallet.
    #[serde(default)]
    pub payer: String,
    /// A LEZ Wallet upload's run (account, approval, the batch's transactions).
    #[serde(default)]
    pub lez: Option<crate::lezpay::LezRun>,
}

impl PendingUpload {
    pub fn view(&self) -> Value {
        json!({
            "upload_id": self.upload_id,
            "kind": self.kind,
            "program_id": self.program_id,
            "request_id": self.names_request_id,
            "filename": self.filename,
            "folder_name": if self.kind == "folder" { json!(self.filename) } else { Value::Null },
            "file_count": if self.kind == "folder" { json!(self.folder_files.len()) } else { Value::Null },
            "folder_count": if self.kind == "folder" { json!(self.folder_dirs.len()) } else { Value::Null },
            "size": self.size,
            "stored_size": self.stored_size,
            "compressed": self.compressed,
            "compress_note": self.compress_note,
            "pieces": self.pieces,
            "total": self.total_calls,
            "completed": self.completed_calls,
            "paused": self.paused,
            "state": self.state,
            "progress": self.progress,
            "cid": self.cid,
            "address": self.cid,
            "hash": self.hash,
            "root_sha256": self.root_sha256,
            "fee_spent": self.fee_spent,
            "has_index": self.has_index,
            "skipped_symlinks": self.skipped_symlinks,
            "error": self.error,
            "payer": if self.payer == "lez" { "lez" } else { "names" },
            "lez": self.lez.as_ref().map(crate::lezpay::LezRun::view),
        })
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoreFile {
    uploads: Vec<PendingUpload>,
}

pub struct PendingStore {
    path: PathBuf,
    uploads: Vec<PendingUpload>,
}

impl PendingStore {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("pending.json");
        let uploads = fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<StoreFile>(&t).ok())
            .map(|f| f.uploads)
            .unwrap_or_default();
        Self { path, uploads }
    }

    pub fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create data dir: {e}"))?;
        }
        let data = serde_json::to_vec_pretty(&StoreFile {
            uploads: self.uploads.clone(),
        })
        .map_err(|e| format!("cannot serialize pending store: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        write_private_file(&tmp, &data)?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("cannot save pending store: {e}"))
    }

    pub fn insert(&mut self, upload: PendingUpload) -> Result<(), String> {
        self.uploads.retain(|u| u.upload_id != upload.upload_id);
        self.uploads.push(upload);
        while self.uploads.len() > MAX_KEPT_UPLOADS {
            self.uploads.remove(0);
        }
        self.save()
    }

    pub fn get(&self, upload_id: &str) -> Option<&PendingUpload> {
        self.uploads.iter().find(|u| u.upload_id == upload_id)
    }

    pub fn get_mut(&mut self, upload_id: &str) -> Option<&mut PendingUpload> {
        self.uploads.iter_mut().find(|u| u.upload_id == upload_id)
    }

    pub fn forget(&mut self, upload_id: &str) -> Result<bool, String> {
        let before = self.uploads.len();
        self.uploads.retain(|u| u.upload_id != upload_id);
        let removed = self.uploads.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn list(&self) -> Vec<Value> {
        self.uploads.iter().map(PendingUpload::view).collect()
    }

    /// The ids of every upload kept.
    pub fn ids(&self) -> Vec<String> {
        self.uploads.iter().map(|u| u.upload_id.clone()).collect()
    }

    /// Updates `upload_id` from a Names Wallet `request_status` JSON object.
    /// Returns the updated upload view, plus:
    /// - `next_batch`: `{ calls_json, summary, options_json }` if a folder upload finished one
    ///   phase and needs to submit `# lns-links/1` folder lists next.
    /// - `ready_set_text`: `{ name, key, value, summary, options_json }` if the upload finished
    ///   and had a pending LNS name bound to it.
    pub fn apply_names_status(&mut self, upload_id: &str, status: &Value) -> Result<Value, String> {
        let upload = self
            .get_mut(upload_id)
            .ok_or_else(|| format!("unknown upload {upload_id}"))?;

        let st = status["state"].as_str().unwrap_or("pending").to_owned();
        let completed = status["completed"].as_u64().unwrap_or(0) as usize;
        let paused = status["paused"] == true;
        let progress = status["progress"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let fee_spent = status["fee_spent"].as_str().map(str::to_owned);
        let err = status["error"].as_str().map(str::to_owned);

        upload.completed_calls = completed;
        upload.paused = paused;
        if !progress.is_empty() {
            upload.progress = progress;
        }
        if let Some(f) = fee_spent {
            upload.fee_spent = Some(f);
        }
        if let Some(e) = err {
            upload.error = Some(e);
        }

        let mut next_batch: Option<Value> = None;
        let mut ready_set_text: Option<Value> = None;

        if st == "done" {
            let items = status["items"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();

            if upload.kind == "file" {
                let idx = upload.manifest_item_index.unwrap_or(items.len().saturating_sub(1));
                let tx_hex = items
                    .get(idx)
                    .and_then(|i| i["tx"].as_str())
                    .or_else(|| status["tx"].as_str())
                    .ok_or("Names Wallet finished the batch without a manifest transaction hash")?;
                let hash_bytes = lez_chunk_core::hex_decode_32(tx_hex.trim().trim_start_matches("0x"))
                    .map_err(|e| format!("invalid manifest transaction hash: {e}"))?;
                let cid = encode_cid(&hash_bytes);
                upload.cid = Some(cid.clone());
                upload.hash = Some(hex::encode(hash_bytes));
                upload.state = "done".to_owned();
                upload.progress = format!("Stored on LEZ ({} transactions confirmed).", upload.total_calls);
                if let Some(binding) = upload.pending_name.take() {
                    ready_set_text = Some(set_cid_request_args(
                        &binding.name,
                        &cid,
                        binding.register_if_free,
                    )?);
                }
            } else {
                // Folder upload: collect manifests from the finished phase.
                let phase = upload.folder_phase.clone().unwrap_or_else(|| "files".to_owned());
                let manifests = std::mem::take(&mut upload.pending_manifests);
                for (key, idx, sha_opt, size_opt) in manifests {
                    let tx_hex = items
                        .get(idx)
                        .and_then(|i| i["tx"].as_str())
                        .ok_or_else(|| format!("missing confirmed manifest hash for {key}"))?;
                    let hash_bytes = lez_chunk_core::hex_decode_32(tx_hex.trim().trim_start_matches("0x"))
                        .map_err(|e| format!("invalid manifest hash for {key}: {e}"))?;
                    let cid = encode_cid(&hash_bytes);
                    if phase == "files" {
                        upload.file_cids.insert(key, cid);
                    } else {
                        let sha = sha_opt.unwrap_or_default();
                        let sz = size_opt.unwrap_or(0);
                        upload.dir_cids.insert(key, (cid, sha, sz));
                    }
                }

                // Check if more `# lns-links/1` folder lists need to be stored.
                if let Some((calls, dir_manifests)) = build_ready_links_batch(
                    &upload.folder_files,
                    &upload.folder_dirs,
                    &upload.file_cids,
                    &upload.dir_cids,
                    &upload.program_id,
                )? {
                    upload.folder_phase = Some("links".to_owned());
                    upload.total_calls = calls.len();
                    upload.completed_calls = 0;
                    upload.names_request_id = None;
                    upload.pending_manifests = dir_manifests
                        .into_iter()
                        .map(|(dir, idx, sha, sz)| (dir, idx, Some(sha), Some(sz)))
                        .collect();
                    upload.state = "pending".to_owned();
                    upload.progress = format!(
                        "Files stored. Approve folder index ({} {}) in Names Wallet.",
                        calls.len(),
                        if calls.len() == 1 { "transaction" } else { "transactions" }
                    );
                    next_batch = Some(json!({
                        "calls_json": Value::Array(calls).to_string(),
                        "summary": format!("Store folder links list for {} on LEZ via lez-chunk", upload.filename),
                        "options_json": "{}",
                    }));
                } else {
                    // Root folder list (`""`) is now stored!
                    let (root_cid, root_sha, _) = upload
                        .dir_cids
                        .get("")
                        .cloned()
                        .ok_or("root folder links list CID missing")?;
                    let root_hash = crate::cid::decode_cid(&root_cid).map(hex::encode).ok();
                    upload.folder_phase = Some("done".to_owned());
                    upload.cid = Some(root_cid.clone());
                    upload.hash = root_hash;
                    upload.root_sha256 = Some(root_sha);
                    upload.state = "done".to_owned();
                    upload.progress = format!(
                        "Stored {} {} on LEZ.",
                        upload.folder_files.len(),
                        if upload.folder_files.len() == 1 { "file" } else { "files" }
                    );
                    if let Some(binding) = upload.pending_name.take() {
                        ready_set_text = Some(set_cid_request_args(
                            &binding.name,
                            &root_cid,
                            binding.register_if_free,
                        )?);
                    }
                }
            }
        } else {
            upload.state = st;
        }

        let mut out = upload.view();
        if let Some(nb) = next_batch {
            out["next_batch"] = nb;
        }
        if let Some(st_req) = ready_set_text {
            out["ready_set_text"] = st_req;
        }
        self.save()?;
        Ok(out)
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        f.write_all(bytes)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}
