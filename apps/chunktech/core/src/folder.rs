//! Folder walking, `# lns-links/1` links list formatting, and multi-file `calls` batch building.

use crate::chunking::{
    build_file_calls, decode_local_path, format_size, guess_mime, prepare_bytes_auto,
    DEFAULT_V2_PIECE_SIZE, MAX_FILE_BYTES,
};
use crate::cid::{decode_cid, DEFAULT_CHUNK_PROGRAM};
use lez_chunk_core::MAX_FILENAME;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const MAX_FOLDER_FILES: usize = 64;
pub const MAX_FOLDER_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_FOLDER_DEPTH: usize = 32;
pub const LINKS_HEADER: &str = "# lns-links/1";
pub const LINKS_CONTENT_TYPE: &str = "text/vnd.logos.lns-links";
pub const MAX_LINKS_LIST_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_INDEX: &str = "index.html";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkKind {
    File,
    Dir,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkEntry {
    pub kind: LinkKind,
    pub name: String,
    pub cid: String,
    pub sha256: String,
    pub size: u64,
}

/// Returns true if `c` is a control or Unicode bidirectional formatting character.
pub fn is_bidi_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Validates one relative path segment (filename or directory name inside `# lns-links/1`).
pub fn is_valid_segment_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_FILENAME || name == "." || name == ".." {
        return false;
    }
    !name.chars().any(|c| {
        is_bidi_or_control(c)
            || c.is_whitespace()
            || matches!(c, '/' | '\\' | '?' | '#' | '<' | '>' | '"' | '\'')
    })
}

pub fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Formats a canonical `# lns-links/1` folder list (UTF-8, LF endings, sorted by name),
/// matching the exact wire format LNS Browser reads:
/// ```text
/// # lns-links/1
/// # index index.html
/// docs/ <cid> <sha256>
/// index.html <cid> <sha256>
/// ```
pub fn format_links_list(index: Option<&str>, entries: &[LinkEntry]) -> Result<Vec<u8>, String> {
    let mut lines = Vec::with_capacity(entries.len() + 2);
    lines.push(LINKS_HEADER.to_owned());
    if let Some(idx) = index {
        if !is_valid_segment_name(idx) {
            return Err(format!("invalid index filename: {idx}"));
        }
        lines.push(format!("# index {idx}"));
    }
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut seen = BTreeSet::new();
    for entry in &sorted {
        if !is_valid_segment_name(&entry.name) {
            return Err(format!("invalid entry name: {}", entry.name));
        }
        if !seen.insert(entry.name.as_str()) {
            return Err(format!("duplicate entry name: {}", entry.name));
        }
        decode_cid(&entry.cid).map_err(|e| format!("invalid CID for {}: {e}", entry.name))?;
        if !is_valid_sha256(&entry.sha256) {
            return Err(format!("invalid SHA-256 for {}", entry.name));
        }
        let shown = match entry.kind {
            LinkKind::File => entry.name.clone(),
            LinkKind::Dir => format!("{}/", entry.name),
        };
        lines.push(format!(
            "{shown} {} {}",
            entry.cid,
            entry.sha256.to_ascii_lowercase(),
        ));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    let bytes = text.into_bytes();
    if bytes.len() > MAX_LINKS_LIST_BYTES {
        return Err(format!(
            "links list exceeds {} byte limit",
            MAX_LINKS_LIST_BYTES
        ));
    }
    Ok(bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderFile {
    pub rel_path: String,
    pub parent_dir: String,
    pub name: String,
    pub abs_path: String,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderCheck {
    pub root_path: String,
    pub folder_name: String,
    pub files: Vec<FolderFile>,
    /// All relative directory paths ordered deepest-first (root `""` is last).
    pub dirs: Vec<String>,
    pub total_size: u64,
    pub has_index: bool,
    pub skipped_symlinks: Vec<String>,
}

fn dir_depth(rel: &str) -> usize {
    if rel.is_empty() {
        0
    } else {
        rel.split('/').count()
    }
}

pub fn parent_dir_rel(rel: &str) -> &str {
    match rel.rsplit_once('/') {
        Some((parent, _)) => parent,
        None => "",
    }
}

pub fn dir_segment_name(rel: &str) -> &str {
    match rel.rsplit_once('/') {
        Some((_, seg)) => seg,
        None => rel,
    }
}

fn walk_folder(
    root: &Path,
    dir: &Path,
    rel_dir: &str,
    depth: usize,
    files: &mut Vec<FolderFile>,
    dirs: &mut BTreeSet<String>,
    total_size: &mut u64,
    skipped_symlinks: &mut Vec<String>,
) -> Result<(), String> {
    if depth > MAX_FOLDER_DEPTH {
        return Err(format!(
            "Folder nesting exceeds the maximum depth of {MAX_FOLDER_DEPTH}."
        ));
    }
    dirs.insert(rel_dir.to_owned());
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("Cannot read folder {}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Cannot read folder entry: {e}"))?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            return Err("Folder contains a non-UTF-8 filename.".to_owned());
        };
        if name.starts_with('.') {
            continue;
        }
        if !is_valid_segment_name(name) {
            return Err(format!("Unsupported filename in folder: {name}"));
        }
        let path = entry.path();
        let rel = if rel_dir.is_empty() {
            name.to_owned()
        } else {
            format!("{rel_dir}/{name}")
        };
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Cannot inspect {rel}: {e}"))?;
        if meta.file_type().is_symlink() {
            skipped_symlinks.push(rel);
            continue;
        }
        if meta.is_dir() {
            walk_folder(
                root,
                &path,
                &rel,
                depth + 1,
                files,
                dirs,
                total_size,
                skipped_symlinks,
            )?;
        } else if meta.is_file() {
            let size = meta.len();
            if size == 0 {
                return Err(format!("Empty file '{rel}' can't be stored on LEZ."));
            }
            if size > MAX_FILE_BYTES {
                return Err(format!(
                    "File '{rel}' is {}, over the {} per-file limit.",
                    format_size(size),
                    format_size(MAX_FILE_BYTES)
                ));
            }
            if files.len() >= MAX_FOLDER_FILES {
                return Err(format!(
                    "Folder has more than {MAX_FOLDER_FILES} files (the current limit)."
                ));
            }
            *total_size = total_size.saturating_add(size);
            if *total_size > MAX_FOLDER_BYTES {
                return Err(format!(
                    "Folder exceeds the {} total size limit.",
                    format_size(MAX_FOLDER_BYTES)
                ));
            }
            let bytes = fs::read(&path).map_err(|e| format!("Cannot read {rel}: {e}"))?;
            let hash = hex::encode(Sha256::digest(&bytes));
            files.push(FolderFile {
                rel_path: rel,
                parent_dir: rel_dir.to_owned(),
                name: name.to_owned(),
                abs_path: path.to_string_lossy().into_owned(),
                mime: guess_mime(&path).to_owned(),
                size,
                sha256: hash,
            });
        }
    }
    Ok(())
}

/// Walks and validates a local folder for publishing as an LNS site.
pub fn inspect_folder(raw_path: &str) -> Result<FolderCheck, String> {
    let path_str = decode_local_path(raw_path, "Choose a folder to publish on LEZ.")?;
    let root = Path::new(&path_str);
    let meta = fs::metadata(root).map_err(|e| format!("Cannot read folder: {e}"))?;
    if !meta.is_dir() {
        return Err("Choose a folder, not a single file.".to_owned());
    }
    let folder_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("site")
        .to_owned();

    let mut files = Vec::new();
    let mut dirs_set = BTreeSet::new();
    let mut total_size = 0u64;
    let mut skipped_symlinks = Vec::new();

    walk_folder(
        root,
        root,
        "",
        0,
        &mut files,
        &mut dirs_set,
        &mut total_size,
        &mut skipped_symlinks,
    )?;

    if files.is_empty() {
        return Err("This folder has no regular files to store.".to_owned());
    }

    // Keep only directories that contain at least one file (directly or via a child dir).
    let mut non_empty_dirs = BTreeSet::new();
    for f in &files {
        let mut cur = f.parent_dir.as_str();
        loop {
            non_empty_dirs.insert(cur.to_owned());
            if cur.is_empty() {
                break;
            }
            cur = parent_dir_rel(cur);
        }
    }
    let mut dirs: Vec<String> = non_empty_dirs.into_iter().collect();
    // Deepest directories first so child folder CIDs are known before building parent lists.
    dirs.sort_by(|a, b| dir_depth(b).cmp(&dir_depth(a)).then_with(|| a.cmp(b)));

    let has_index = files.iter().any(|f| f.rel_path == DEFAULT_INDEX);

    Ok(FolderCheck {
        root_path: path_str,
        folder_name,
        files,
        dirs,
        total_size,
        has_index,
        skipped_symlinks,
    })
}

/// Output of preparing Phase 1 (all files in a folder) as one `calls` batch.
pub struct PreparedFolderFiles {
    pub check: FolderCheck,
    pub calls: Vec<Value>,
    /// `(file.rel_path, manifest_item_index)` for extracting each file's CID once Phase 1 lands.
    pub file_manifest_indices: Vec<(String, usize)>,
    pub total_stored_bytes: u64,
    pub total_pieces: u64,
}

/// Builds one Names Wallet `calls` batch containing every file's pieces + manifest in `check`.
pub fn prepare_folder_files_batch(
    check: FolderCheck,
    program_id: &str,
) -> Result<PreparedFolderFiles, String> {
    let program = if program_id.trim().is_empty() {
        DEFAULT_CHUNK_PROGRAM
    } else {
        program_id.trim()
    };
    let mut calls = Vec::new();
    let mut file_manifest_indices = Vec::with_capacity(check.files.len());
    let mut total_stored_bytes = 0u64;
    let mut total_pieces = 0u64;

    for file in &check.files {
        let data = fs::read(&file.abs_path)
            .map_err(|e| format!("Cannot read {}: {e}", file.rel_path))?;
        let prepared = prepare_bytes_auto(&data, DEFAULT_V2_PIECE_SIZE)?;
        total_stored_bytes = total_stored_bytes.saturating_add(prepared.bundle.total_size);
        total_pieces = total_pieces.saturating_add(u64::from(prepared.bundle.total));
        let base_idx = calls.len();
        let (file_calls, manifest_idx) =
            build_file_calls(&prepared, &file.name, &file.mime, program, base_idx)?;
        calls.extend(file_calls);
        file_manifest_indices.push((file.rel_path.clone(), manifest_idx));
    }

    Ok(PreparedFolderFiles {
        check,
        calls,
        file_manifest_indices,
        total_stored_bytes,
        total_pieces,
    })
}

/// Builds a `calls` batch for the next ready `# lns-links/1` folder level whose child entries
/// all have known CIDs (allowing all sibling directories at the same depth to go in one batch).
pub fn build_ready_links_batch(
    files: &[FolderFile],
    dirs: &[String],
    file_cids: &BTreeMap<String, String>,
    dir_cids: &BTreeMap<String, (String, String, u64)>,
    program_id: &str,
) -> Result<Option<(Vec<Value>, Vec<(String, usize, String, u64)>)>, String> {
    let program = if program_id.trim().is_empty() {
        DEFAULT_CHUNK_PROGRAM
    } else {
        program_id.trim()
    };
    let mut ready_dirs: Vec<&String> = Vec::new();
    for dir in dirs {
        if dir_cids.contains_key(dir) {
            continue;
        }
        // Check that all direct child dirs already have CIDs.
        let child_dirs_ready = dirs
            .iter()
            .filter(|d| !d.is_empty() && parent_dir_rel(d) == dir.as_str())
            .all(|d| dir_cids.contains_key(d));
        if child_dirs_ready {
            ready_dirs.push(dir);
        }
    }
    if ready_dirs.is_empty() {
        return Ok(None);
    }

    let mut calls = Vec::new();
    let mut dir_manifest_indices = Vec::with_capacity(ready_dirs.len());
    for dir in ready_dirs {
        let mut entries = Vec::new();
        for f in files.iter().filter(|f| f.parent_dir == *dir) {
            let cid = file_cids
                .get(&f.rel_path)
                .ok_or_else(|| format!("missing CID for file {}", f.rel_path))?;
            entries.push(LinkEntry {
                kind: LinkKind::File,
                name: f.name.clone(),
                cid: cid.clone(),
                sha256: f.sha256.clone(),
                size: f.size,
            });
        }
        for child_dir in dirs
            .iter()
            .filter(|d| !d.is_empty() && parent_dir_rel(d) == dir.as_str())
        {
            let (cid, sha, size) = dir_cids
                .get(child_dir)
                .ok_or_else(|| format!("missing CID for folder {child_dir}"))?;
            entries.push(LinkEntry {
                kind: LinkKind::Dir,
                name: dir_segment_name(child_dir).to_owned(),
                cid: cid.clone(),
                sha256: sha.clone(),
                size: *size,
            });
        }
        let has_index = entries
            .iter()
            .any(|e| e.kind == LinkKind::File && e.name == DEFAULT_INDEX);
        let list_bytes = format_links_list(has_index.then_some(DEFAULT_INDEX), &entries)?;
        let list_sha = hex::encode(Sha256::digest(&list_bytes));
        let list_size = list_bytes.len() as u64;
        let prepared = prepare_bytes_auto(&list_bytes, DEFAULT_V2_PIECE_SIZE)?;
        let label_name = if dir.is_empty() {
            "lns-links".to_owned()
        } else {
            format!("{}/lns-links", dir_segment_name(dir))
        };
        let base_idx = calls.len();
        let (dir_calls, manifest_idx) = build_file_calls(
            &prepared,
            &label_name,
            LINKS_CONTENT_TYPE,
            program,
            base_idx,
        )?;
        calls.extend(dir_calls);
        dir_manifest_indices.push((dir.clone(), manifest_idx, list_sha, list_size));
    }

    Ok(Some((calls, dir_manifest_indices)))
}
