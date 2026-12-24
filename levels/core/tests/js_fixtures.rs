//! Test fixtures shared between `level_directory_core` (Rust) and
//! `levels/js/directory.mjs` (pure JS for Qt V4 / Node).
//!
//! The fixtures live in `levels/js/fixtures.json`. On the first run (or with
//! `WRITE_FIXTURES=1`) this test writes the file; on every subsequent run it
//! asserts that the saved file still matches the Rust crate byte-for-byte.

use std::path::Path;

use borsh::BorshSerialize;
use lee_core::account::AccountId;
use level_directory_core::{
    Directory, Entry, Instruction, KIND_GAME, KIND_LEVEL, MAX_BYTES, MAX_HEIGHT, MAX_WIDTH,
    Message, Seen, VERSION, dir_address, dir_seed, entry_address, entry_seed, seen_address,
    seen_seed,
};
use serde_json::{Value, json};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../js/fixtures.json");

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn borsh_hex<T: BorshSerialize>(value: &T) -> String {
    hex(&borsh::to_vec(value).expect("borsh serialization"))
}

#[allow(clippy::too_many_arguments)]
fn entry_case(
    program: AccountId,
    author: AccountId,
    name_id: [u8; 32],
    index: u64,
    count: u64,
    kind: u8,
    cid: &str,
    key: &str,
    title: &str,
    name: &str,
    width: u32,
    height: u16,
    bytes: u32,
    difficulty: u8,
    at: u64,
    hidden: bool,
) -> Value {
    let dir = Directory {
        version: VERSION,
        count,
    };
    let entry = Entry {
        version: VERSION,
        index,
        cid: cid.into(),
        kind,
        key: key.into(),
        title: title.into(),
        name_id,
        name: name.into(),
        author,
        width,
        height,
        bytes,
        difficulty,
        at,
        hidden,
    };
    let seen = Seen {
        version: VERSION,
        index,
    };
    let share = Message::Instruction(Instruction::Share {
        name_id,
        kind,
        cid: cid.into(),
        key: key.into(),
        title: title.into(),
        name: name.into(),
        width,
        height,
        bytes,
        difficulty,
        now: at,
    });
    let hide = Message::Instruction(Instruction::Hide { index });

    json!({
        "program": program.to_string(),
        "dir_seed_hex": hex(dir_seed().as_bytes()),
        "dir_address": dir_address(&program).to_string(),
        "entry_seed_hex": hex(entry_seed(index).as_bytes()),
        "entry_address": entry_address(&program, index).to_string(),
        "seen_seed_hex": hex(seen_seed(cid).as_bytes()),
        "seen_address": seen_address(&program, cid).to_string(),
        "directory": {
            "version": dir.version,
            "count": dir.count,
        },
        "directory_hex": borsh_hex(&dir),
        "entry": {
            "version": entry.version,
            "index": entry.index,
            "cid": entry.cid,
            "kind": entry.kind,
            "key": entry.key,
            "title": entry.title,
            "name_id": hex(&entry.name_id),
            "name": entry.name,
            "author": entry.author.to_string(),
            "width": entry.width,
            "height": entry.height,
            "bytes": entry.bytes,
            "difficulty": entry.difficulty,
            "at": entry.at,
            "hidden": entry.hidden,
        },
        "entry_hex": borsh_hex(&entry),
        "seen": {
            "version": seen.version,
            "index": seen.index,
        },
        "seen_hex": borsh_hex(&seen),
        "share": {
            "name_id": hex(&name_id),
            "kind": kind,
            "cid": cid,
            "key": key,
            "title": title,
            "name": name,
            "width": width,
            "height": height,
            "bytes": bytes,
            "difficulty": difficulty,
            "now": at,
        },
        "share_msg_hex": borsh_hex(&share),
        "hide_index": index,
        "hide_msg_hex": borsh_hex(&hide),
    })
}

fn fixtures() -> Value {
    let counting: [u8; 32] = std::array::from_fn(|i| i as u8); // leading zero byte -> leading '1'
    let zeros_then: [u8; 32] = std::array::from_fn(|i| if i < 3 { 0 } else { 0xff - i as u8 });
    let name_id_a: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(7).wrapping_add(3));
    let name_id_b: [u8; 32] = std::array::from_fn(|i| 0xf0u8.wrapping_sub(i as u8));

    let overflow_dir_2_53 = Directory {
        version: VERSION,
        count: 1u64 << 53,
    };
    let overflow_dir_2_53_plus_1 = Directory {
        version: VERSION,
        count: (1u64 << 53) + 1,
    };
    let overflow_dir_max = Directory {
        version: VERSION,
        count: u64::MAX,
    };
    let overflow_entry = Entry {
        version: VERSION,
        index: (1u64 << 53) + 1,
        cid: "zOverflow1".into(),
        kind: KIND_LEVEL,
        key: "overflow".into(),
        title: "Overflow".into(),
        name_id: name_id_a,
        name: "alice".into(),
        author: AccountId::new([1; 32]),
        width: 10,
        height: 10,
        bytes: 100,
        difficulty: 1,
        at: 1_800_000_000_000,
        hidden: false,
    };

    json!({
        "about": "Generated by levels/core/tests/js_fixtures.rs; verified by both Rust and levels/js/directory.test.mjs",
        "cases": [
            entry_case(
                AccountId::new([7; 32]),
                AccountId::new([11; 32]),
                name_id_a,
                0,
                1,
                KIND_LEVEL,
                "zLevelCid0001",
                "forest-1",
                "Forest Run",
                "alice",
                120,
                24,
                4_096,
                3,
                1_800_000_000_000,
                false,
            ),
            entry_case(
                AccountId::new(counting),
                AccountId::new(zeros_then),
                name_id_b,
                1,
                42,
                KIND_GAME,
                "zGameCidUnicode9999",
                "sky_tower-2",
                "Skÿ Tøwer ★ 2",
                "jefdiesel",
                MAX_WIDTH,
                MAX_HEIGHT,
                MAX_BYTES,
                0,
                1_793_735_537_880,
                true,
            ),
            entry_case(
                AccountId::new(zeros_then),
                AccountId::new([0xfe; 32]),
                [0xaa; 32],
                (1u64 << 32) + 7,
                (1u64 << 32) + 8,
                KIND_LEVEL,
                "zHighIndex4294967303",
                "hi-u64",
                "Past 32-bit Boundary",
                "bob",
                1,
                1,
                1,
                5,
                1,
                false,
            ),
            entry_case(
                AccountId::new([0x42; 32]),
                AccountId::new([0x24; 32]),
                [0x00; 32],
                (1u64 << 53) - 1,
                (1u64 << 53) - 1,
                KIND_GAME,
                "zMaxSafeInt53",
                "max-safe",
                "Max Safe JS Integer",
                "maxdev",
                1024,
                512,
                131_072,
                4,
                (1u64 << 53) - 1,
                false,
            ),
        ],
        "overflow": {
            "dir_2_53_hex": borsh_hex(&overflow_dir_2_53),
            "dir_2_53_plus_1_hex": borsh_hex(&overflow_dir_2_53_plus_1),
            "dir_u64_max_hex": borsh_hex(&overflow_dir_max),
            "entry_2_53_plus_1_hex": borsh_hex(&overflow_entry),
        }
    })
}

#[test]
fn js_fixtures_match_rust_core() {
    let made = fixtures();
    let path = Path::new(FILE);
    if std::env::var_os("WRITE_FIXTURES").is_some() || !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create levels/js directory");
        }
        std::fs::write(path, serde_json::to_string_pretty(&made).unwrap() + "\n")
            .expect("write levels/js/fixtures.json");
        return;
    }
    let saved: Value = serde_json::from_str(
        &std::fs::read_to_string(path).expect("read levels/js/fixtures.json"),
    )
    .expect("fixtures.json is valid JSON");
    assert_eq!(
        saved, made,
        "levels/js/fixtures.json is out of date: remove it or rerun with WRITE_FIXTURES=1"
    );
}
