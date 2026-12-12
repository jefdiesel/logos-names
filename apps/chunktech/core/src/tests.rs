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
    assert!(text.starts_with(&format!("{LINKS_HEADER}\nindex\tindex.html\nfile\tindex.html\t{cid}\t{sha}\t11\n")));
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
