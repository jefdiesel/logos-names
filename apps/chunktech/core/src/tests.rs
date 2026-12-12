//! Unit tests for `chunktech_core`: CID round-trip, Borsh `tx_refs` offset verification,
//! zstd auto-compression, folder walking & `# lns-links/1`, pending store, and `set_text` CID payloads.

use super::*;
use crate::chunking::{build_file_calls, manifest_piece_txs_offset, prepare_bytes_auto};
use crate::cid::{decode_cid, encode_cid, parse_chunk_address, set_cid_request_args};
use crate::folder::{format_links_list, inspect_folder, is_valid_segment_name, LinkEntry, LinkKind, LINKS_HEADER};
use lez_chunk_core::{Instruction, ENCODING_ZSTD, VERSION_2};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "chunktech-core-test-{tag}-{}-{}",
        std::process::id(),
        now_ms()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn cid_round_trips_and_parses_all_forms() {
    let hash = [0x42u8; 32];
    let cid = encode_cid(&hash);
    assert!(cid.starts_with('z'));
    assert_eq!(decode_cid(&cid).unwrap(), hash);

    let hex64 = hex::encode(hash);
    assert_eq!(parse_chunk_address(&cid).unwrap(), (cid.clone(), hex64.clone()));
    assert_eq!(parse_chunk_address(&format!("lezchunk:{hex64}")).unwrap(), (cid.clone(), hex64.clone()));
    assert_eq!(parse_chunk_address(&format!("0x{hex64}")).unwrap(), (cid.clone(), hex64.clone()));
    assert_eq!(parse_chunk_address(&hex64).unwrap(), (cid, hex64));
    assert!(parse_chunk_address("lezchunk:short").is_err());
}

#[test]
fn manifest_tx_refs_offsets_patch_borsh_piece_txs_exactly() {
    // 2 pieces using a small piece size so we test multiple tx_refs slots.
    let data = vec![0x5Au8; 100];
    let prepared = lez_chunk_core::prepare(&data, 64, lez_chunk_core::ENCODING_NONE).unwrap();
    assert_eq!(prepared.bundle.total, 2);

    let filename = "hello-world.bin";
    let mime = "application/octet-stream";
    let (calls, manifest_idx) = build_file_calls(&prepared, filename, mime, DEFAULT_CHUNK_PROGRAM, 0).unwrap();
    assert_eq!(calls.len(), 3);
    assert_eq!(manifest_idx, 2);

    let mut manifest_bytes = hex::decode(calls[2]["instruction_hex"].as_str().unwrap()).unwrap();
    let tx_refs = calls[2]["tx_refs"].as_array().unwrap();
    assert_eq!(tx_refs.len(), 2);
    assert_eq!(tx_refs[0]["offset"].as_u64().unwrap() as usize, manifest_piece_txs_offset(filename, mime));
    assert_eq!(tx_refs[0]["from_item"].as_u64().unwrap(), 0);
    assert_eq!(tx_refs[1]["offset"].as_u64().unwrap() as usize, manifest_piece_txs_offset(filename, mime) + 32);
    assert_eq!(tx_refs[1]["from_item"].as_u64().unwrap(), 1);

    let tx0 = [0x11u8; 32];
    let tx1 = [0x22u8; 32];
    let off0 = tx_refs[0]["offset"].as_u64().unwrap() as usize;
    let off1 = tx_refs[1]["offset"].as_u64().unwrap() as usize;
    manifest_bytes[off0..off0 + 32].copy_from_slice(&tx0);
    manifest_bytes[off1..off1 + 32].copy_from_slice(&tx1);

    let decoded: Instruction = borsh::from_slice(&manifest_bytes).expect("patched Borsh manifest must decode cleanly");
    match decoded {
        Instruction::Manifest(m) => {
            assert_eq!(m.filename, filename);
            assert_eq!(m.mime, mime);
            assert_eq!(m.piece_txs, vec![tx0, tx1]);
            lez_chunk_core::validate_manifest(&m).unwrap();
        }
        _ => panic!("expected Manifest"),
    }
}

#[test]
fn zstd_auto_compresses_compressible_files_into_v2_calls() {
    let compressible = "Logos ChunkTech compressible text ".repeat(500).into_bytes();
    let prepared = prepare_bytes_auto(&compressible, chunking::DEFAULT_V2_PIECE_SIZE).unwrap();
    assert_eq!(prepared.encoding, ENCODING_ZSTD);
    assert!(prepared.bundle.total_size < compressible.len() as u64);

    let (calls, manifest_idx) = build_file_calls(&prepared, "notes.txt", "text/plain; charset=utf-8", DEFAULT_CHUNK_PROGRAM, 0).unwrap();
    let manifest_bytes = hex::decode(calls[manifest_idx]["instruction_hex"].as_str().unwrap()).unwrap();
    let decoded: Instruction = borsh::from_slice(&manifest_bytes).unwrap();
    match decoded {
        Instruction::Manifest(m) => {
            assert_eq!(m.version, VERSION_2);
            assert_eq!(m.encoding, ENCODING_ZSTD);
            assert_eq!(m.original_size, compressible.len() as u64);
        }
        _ => panic!("expected Manifest"),
    }
}

#[test]
fn folder_walk_skips_dotfiles_and_formats_lns_links_v1() {
    let dir = temp_dir("folder");
    let site = dir.join("mysite");
    fs::create_dir_all(site.join("assets")).unwrap();
    fs::write(site.join("index.html"), b"<h1>Hi</h1>").unwrap();
    fs::write(site.join("assets").join("style.css"), b"body{}").unwrap();
    fs::write(site.join(".hidden"), b"ignore me").unwrap();

    let check = inspect_folder(site.to_str().unwrap()).unwrap();
    assert_eq!(check.folder_name, "mysite");
    assert!(check.has_index);
    assert_eq!(check.files.len(), 2);
    assert_eq!(check.dirs, vec!["assets".to_owned(), "".to_owned()]);

    let cid = encode_cid(&[0x99u8; 32]);
    let sha = "a".repeat(64);
    let list = format_links_list(
        Some("index.html"),
        &[LinkEntry {
            kind: LinkKind::File,
            name: "index.html".to_owned(),
            cid: cid.clone(),
            sha256: sha.clone(),
            size: 11,
        }],
    )
    .unwrap();
    let text = String::from_utf8(list).unwrap();
    assert_eq!(text, format!("{LINKS_HEADER}\n# index index.html\nindex.html {cid} {sha}\n"));
    assert!(!is_valid_segment_name("bad\u{202E}name"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn module_end_to_end_file_upload_and_pending_point_name() {
    let dir = temp_dir("e2e");
    let sample = dir.join("hello.txt");
    fs::write(&sample, b"hello permanent LEZ").unwrap();

    let mut module = Module::new(dir.join("data"));
    let prep: Value = serde_json::from_str(&module.prepare_file(sample.to_str().unwrap(), "", "")).unwrap();
    assert_eq!(prep["success"], true, "{prep}");
    let upload_id = prep["value"]["upload_id"].as_str().unwrap().to_owned();
    let calls: Value = serde_json::from_str(prep["value"]["calls_json"].as_str().unwrap()).unwrap();
    assert_eq!(calls.as_array().unwrap().len(), 2); // 1 piece + 1 manifest

    // Link a pending LNS name before the upload finishes.
    let pending_point: Value = serde_json::from_str(&module.prepare_point_name(
        "mycat.lez",
        &format!("pending:{upload_id}"),
        true,
    ))
    .unwrap();
    assert_eq!(pending_point["success"], true);
    assert_eq!(pending_point["value"]["ready"], false);

    // Attach Names request and deliver final confirmed status.
    let attached: Value = serde_json::from_str(&module.attach_request(&upload_id, "req-1")).unwrap();
    assert_eq!(attached["value"]["state"], "pending");

    let piece_tx = "11".repeat(32);
    let manifest_tx = "22".repeat(32);
    let expected_cid = encode_cid(&[0x22u8; 32]);
    let done_status = json!({
        "state": "done",
        "completed": 2,
        "count": 2,
        "tx": manifest_tx,
        "fee_spent": "12345",
        "items": [
            { "index": 0, "state": "done", "tx": piece_tx },
            { "index": 1, "state": "done", "tx": manifest_tx }
        ]
    });
    let updated: Value = serde_json::from_str(&module.update_upload(&upload_id, &done_status.to_string())).unwrap();
    assert_eq!(updated["success"], true, "{updated}");
    assert_eq!(updated["value"]["state"], "done");
    assert_eq!(updated["value"]["cid"], expected_cid);
    assert_eq!(updated["value"]["ready_set_text"]["name"], "mycat");
    assert_eq!(updated["value"]["ready_set_text"]["key"], "cid");
    assert_eq!(updated["value"]["ready_set_text"]["value"], expected_cid);

    let direct = set_cid_request_args("MyCat.LEZ", &expected_cid, false).unwrap();
    assert_eq!(direct["name"], "mycat");
    assert_eq!(direct["key"], "cid");
    assert_eq!(direct["value"], expected_cid);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn segment_name_validation_rejects_spaces_and_special_chars() {
    assert!(is_valid_segment_name("index.html"));
    assert!(is_valid_segment_name("style-v2.min.css"));
    for bad in [
        "",
        ".",
        "..",
        "my file.txt",
        "tab\tname",
        "a/b",
        "a\\b",
        "a?b",
        "a#b",
        "a<b>c",
        "a\"b",
        "a'b",
        "bad\u{202E}name",
        "ctrl\nname",
    ] {
        assert!(!is_valid_segment_name(bad), "expected {bad:?} to be rejected");
    }
}

#[test]
fn file_and_folder_validation_refuses_bad_inputs_and_decodes_file_urls() {
    let dir = temp_dir("validate");
    let empty_file = dir.join("empty.txt");
    fs::write(&empty_file, b"").unwrap();
    assert!(chunking::inspect_file(empty_file.to_str().unwrap(), "").is_err());
    assert!(chunking::inspect_file("relative/path.txt", "").is_err());
    assert!(chunking::inspect_file(dir.join("missing.txt").to_str().unwrap(), "").is_err());

    let spaced_dir = dir.join("hello world");
    fs::create_dir_all(&spaced_dir).unwrap();
    let sample = spaced_dir.join("note.txt");
    fs::write(&sample, b"hello").unwrap();
    let url = format!("file://{}/hello%20world/note.txt", dir.display());
    let checked = chunking::inspect_file(&url, "").unwrap();
    assert_eq!(checked.filename, "note.txt");
    assert_eq!(checked.mime, "text/plain; charset=utf-8");

    let empty_dir = dir.join("empty-site");
    fs::create_dir_all(&empty_dir).unwrap();
    assert!(inspect_folder(empty_dir.to_str().unwrap()).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn folder_end_to_end_nested_dirs_links_lists_and_pending_name() {
    let dir = temp_dir("folder-e2e");
    let site = dir.join("demo-site");
    fs::create_dir_all(site.join("assets")).unwrap();
    fs::write(site.join("index.html"), b"<h1>Hello LEZ</h1>").unwrap();
    fs::write(site.join("assets").join("app.js"), b"console.log(1);").unwrap();

    let mut module = Module::new(dir.join("data"));
    let prep: Value = serde_json::from_str(&module.prepare_folder(site.to_str().unwrap(), "")).unwrap();
    assert_eq!(prep["success"], true, "{prep}");
    let upload_id = prep["value"]["upload_id"].as_str().unwrap().to_owned();
    assert_eq!(prep["value"]["file_count"], 2);
    assert_eq!(prep["value"]["folder_count"], 2);
    assert_eq!(prep["value"]["has_index"], true);

    // Phase 1: 2 small files => 2 calls each (piece + manifest) = 4 calls total.
    let phase1_calls: Value = serde_json::from_str(prep["value"]["calls_json"].as_str().unwrap()).unwrap();
    assert_eq!(phase1_calls.as_array().unwrap().len(), 4);

    // Bind a pending LNS name before phase 1 finishes.
    let bound: Value = serde_json::from_str(&module.prepare_point_name(
        "demosite.lez",
        &format!("pending:{upload_id}"),
        false,
    ))
    .unwrap();
    assert_eq!(bound["success"], true, "{bound}");
    assert_eq!(bound["value"]["ready"], false);

    // Finish Phase 1 (both files confirmed).
    let p1_status = json!({
        "state": "done",
        "completed": 4,
        "count": 4,
        "items": [
            { "index": 0, "state": "done", "tx": "10".repeat(32) },
            { "index": 1, "state": "done", "tx": "11".repeat(32) },
            { "index": 2, "state": "done", "tx": "20".repeat(32) },
            { "index": 3, "state": "done", "tx": "21".repeat(32) }
        ]
    });
    let after_files: Value = serde_json::from_str(&module.update_upload(&upload_id, &p1_status.to_string())).unwrap();
    assert_eq!(after_files["success"], true, "{after_files}");
    // Next batch should be the child directory (`assets`) links list first.
    let assets_batch = after_files["value"]["next_batch"].clone();
    assert!(assets_batch["calls_json"].is_string(), "{after_files}");
    let assets_calls: Value = serde_json::from_str(assets_batch["calls_json"].as_str().unwrap()).unwrap();
    assert_eq!(assets_calls.as_array().unwrap().len(), 2);

    // Finish child directory links list batch -> should produce root directory links list batch.
    let p2_status = json!({
        "state": "done",
        "completed": 2,
        "count": 2,
        "items": [
            { "index": 0, "state": "done", "tx": "30".repeat(32) },
            { "index": 1, "state": "done", "tx": "31".repeat(32) }
        ]
    });
    let after_assets: Value = serde_json::from_str(&module.update_upload(&upload_id, &p2_status.to_string())).unwrap();
    assert_eq!(after_assets["success"], true, "{after_assets}");
    let root_batch = after_assets["value"]["next_batch"].clone();
    assert!(root_batch["calls_json"].is_string(), "{after_assets}");
    let root_calls: Value = serde_json::from_str(root_batch["calls_json"].as_str().unwrap()).unwrap();
    assert_eq!(root_calls.as_array().unwrap().len(), 2);

    // Verify the root `# lns-links/1` payload (handling either raw or zstd-compressed storage)
    // contains both `assets/` and `index.html`.
    let root_piece_bytes = hex::decode(root_calls[0]["instruction_hex"].as_str().unwrap()).unwrap();
    let root_manifest_bytes = hex::decode(root_calls[1]["instruction_hex"].as_str().unwrap()).unwrap();
    let root_piece_data = match borsh::from_slice::<Instruction>(&root_piece_bytes).unwrap() {
        Instruction::Piece { data, .. } => data,
        _ => panic!("expected Piece for root links list"),
    };
    let root_manifest = match borsh::from_slice::<Instruction>(&root_manifest_bytes).unwrap() {
        Instruction::Manifest(m) => m,
        _ => panic!("expected Manifest for root links list"),
    };
    let decoded_links = lez_chunk_core::verify_raw_pieces(&root_manifest, &[&root_piece_data]).unwrap();
    let text = String::from_utf8(decoded_links).unwrap();
    assert!(text.starts_with("# lns-links/1\n# index index.html\n"), "{text}");
    assert!(text.contains(&format!("assets/ {}", encode_cid(&[0x31; 32]))), "{text}");
    assert!(text.contains("index.html "), "{text}");

    // Finish root links list batch -> upload completes with root CID and `ready_set_text`.
    let p3_status = json!({
        "state": "done",
        "completed": 2,
        "count": 2,
        "items": [
            { "index": 0, "state": "done", "tx": "40".repeat(32) },
            { "index": 1, "state": "done", "tx": "41".repeat(32) }
        ]
    });
    let done: Value = serde_json::from_str(&module.update_upload(&upload_id, &p3_status.to_string())).unwrap();
    let expected_root_cid = encode_cid(&[0x41; 32]);
    assert_eq!(done["value"]["state"], "done", "{done}");
    assert_eq!(done["value"]["cid"], expected_root_cid);
    assert!(done["value"]["next_batch"].is_null());
    assert_eq!(done["value"]["ready_set_text"]["name"], "demosite");
    assert_eq!(done["value"]["ready_set_text"]["key"], "cid");
    assert_eq!(done["value"]["ready_set_text"]["value"], expected_root_cid);

    // Pending store persists across reload and removes on `forget_upload`.
    let mut reloaded = Module::new(dir.join("data"));
    let listed: Value = serde_json::from_str(&reloaded.list_pending()).unwrap();
    assert_eq!(listed["value"].as_array().unwrap().len(), 1);
    let forgot: Value = serde_json::from_str(&reloaded.forget_upload(&upload_id)).unwrap();
    assert_eq!(forgot["value"]["removed"], true);
    let listed2: Value = serde_json::from_str(&reloaded.list_pending()).unwrap();
    assert!(listed2["value"].as_array().unwrap().is_empty());

    let _ = fs::remove_dir_all(&dir);
}
