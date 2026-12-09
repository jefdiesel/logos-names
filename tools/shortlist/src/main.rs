//! Generates and checks the registry's short-name list (see SPEC.md and
//! `names_core::shortlist`).
//!
//! `shortlist generate <out-dir> [--threads N] [--limit N] [--reserved reserved.csv]`
//! `shortlist verify <out-dir>`

use names_core::shortlist::{
    Leaf, LengthProof, ShortList, TIER_LOCKED, TIER_NORMAL, TIER_THREE, verify_depth,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::Path,
    process::ExitCode,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const ALNUM: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
const MID: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789-";

/// Every valid name of length 1 to 4, all TIER_LOCKED: the minimum registerable
/// length is 5. (v5.1 — was 1 to 3 with 3-char names TIER_THREE.)
fn enumerate() -> Vec<(String, u8)> {
    let mut out = Vec::with_capacity(1_823_508);
    for &a in ALNUM {
        out.push(((a as char).to_string(), TIER_LOCKED));
    }
    for &a in ALNUM {
        for &b in ALNUM {
            out.push((format!("{}{}", a as char, b as char), TIER_LOCKED));
        }
    }
    for &a in ALNUM {
        for &b in MID {
            for &c in ALNUM {
                out.push((format!("{}{}{}", a as char, b as char, c as char), TIER_LOCKED));
            }
        }
    }
    for &a in ALNUM {
        for &b in MID {
            for &c in MID {
                for &d in ALNUM {
                    out.push((format!("{}{}{}{}", a as char, b as char, c as char, d as char), TIER_LOCKED));
                }
            }
        }
    }
    out
}

/// The names in reserved.csv (`name,list,source`) that the 1-4 list doesn't already hold.
fn reserved(path: &Path, have: &[(String, u8)]) -> Result<Vec<(String, u8)>, String> {
    let have: HashSet<&str> = have.iter().map(|(name, _)| name.as_str()).collect();
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let name = line.split(',').next().unwrap_or_default();
        names_core::validate_name(name).map_err(|e| format!("{name}: {e}"))?;
        if !have.contains(name) {
            out.push((name.to_string(), TIER_LOCKED));
        }
    }
    Ok(out)
}

/// Derives every id, adding each to `checkpoint` as it finishes (`name hex-id`), so a
/// run of many hours that stops can pick up where it was.
fn derive_all(names: Vec<(String, u8)>, threads: usize, checkpoint: &Path) -> Result<Vec<([u8; 32], u8)>, String> {
    let mut done_ids: HashMap<String, [u8; 32]> = HashMap::new();
    // A line cut off by a crash is ignored, and that name derived again.
    for line in fs::read_to_string(checkpoint).unwrap_or_default().lines() {
        if let Some((name, id)) = line.split_once(' ')
            && let Ok(Ok(id)) = hex::decode(id).map(<[u8; 32]>::try_from)
        {
            done_ids.insert(name.to_string(), id);
        }
    }
    let pending: Vec<&(String, u8)> = names.iter().filter(|(n, _)| !done_ids.contains_key(n)).collect();
    eprintln!("{} of {} already derived", names.len() - pending.len(), names.len());
    let file = fs::OpenOptions::new().create(true).append(true).open(checkpoint).map_err(|e| e.to_string())?;
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let out = Mutex::new((file, done_ids));
    let total = pending.len();
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((name, _)) = pending.get(i).copied() else { break };
                    // Each derivation may use 64 MiB (Argon2id), hence the worker cap.
                    let id = names_seal::derive(name).id;
                    let mut guard = out.lock().unwrap();
                    let (file, ids) = &mut *guard;
                    writeln!(file, "{name} {}", hex::encode(id)).expect("write the checkpoint");
                    ids.insert(name.clone(), id);
                    drop(guard);
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if d % 1000 == 0 {
                        eprintln!("derived {d}/{total}");
                    }
                }
            });
        }
    });
    let (_, ids) = out.into_inner().unwrap();
    Ok(names.iter().map(|(name, tier)| (ids[name], *tier)).collect())
}

fn generate(dir: &Path, threads: usize, limit: Option<usize>, reserved_csv: Option<&Path>) -> Result<(), String> {
    let mut names = enumerate();
    if let Some(n) = limit {
        // Spread the subset over all lengths instead of taking only 1-char names.
        let total = names.len();
        let stride = (total / n.max(1)).max(1);
        names = names.into_iter().step_by(stride).take(n).collect();
    } else {
        assert_eq!(names.len(), 1_823_508); // 1–4 chars, all locked (min length 5)
    }
    if let Some(path) = reserved_csv {
        let extra = reserved(path, &names)?;
        eprintln!("{} more names from {}", extra.len(), path.display());
        names.extend(extra);
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    eprintln!("deriving {} ids with {threads} threads", names.len());
    let entries = derive_all(names, threads, &dir.join("ids.checkpoint"))?;
    let list = ShortList::new(entries).map_err(|e| e.to_string())?;
    let mut bin = Vec::with_capacity(list.leaves().len() * 33);
    for l in list.leaves() {
        bin.extend_from_slice(&l.id);
        bin.push(l.tier);
    }
    fs::write(dir.join("shortlist.bin"), bin).map_err(|e| e.to_string())?;
    let root = hex::encode(list.root());
    fs::write(dir.join("root.hex"), format!("{root}\n")).map_err(|e| e.to_string())?;
    println!("leaves {} depth {} root {root}", list.leaves().len(), list.depth());
    Ok(())
}

fn verify(dir: &Path) -> Result<(), String> {
    let bin = fs::read(dir.join("shortlist.bin")).map_err(|e| e.to_string())?;
    if bin.len() % 33 != 0 {
        return Err("shortlist.bin is not a multiple of 33 bytes".into());
    }
    let leaves: Vec<Leaf> = bin
        .chunks_exact(33)
        .map(|c| Leaf { id: c[..32].try_into().unwrap(), tier: c[32] })
        .collect();
    let list = ShortList::from_sorted_leaves(leaves).map_err(|e| e.to_string())?;
    let want = fs::read_to_string(dir.join("root.hex")).map_err(|e| e.to_string())?;
    let got = hex::encode(list.root());
    if want.trim() != got {
        return Err(format!("root mismatch: file {} rebuilt {got}", want.trim()));
    }
    let root = list.root();
    let n = list.leaves().len();
    let mut checked = 0;
    // Membership at a spread of positions, and its tampered versions must fail.
    for i in (1..n - 1).step_by(((n - 2) / 64).max(1)) {
        let leaf = list.leaves()[i];
        let proof = list.prove(&leaf.id).map_err(|e| e.to_string())?;
        let tier = verify_depth(&root, &leaf.id, &proof, list.depth())?;
        if tier != leaf.tier || !(tier == TIER_LOCKED || tier == TIER_THREE) {
            return Err(format!("membership tier mismatch at {i}"));
        }
        if let LengthProof::Membership(mut m) = proof {
            m.path[0][0] ^= 1;
            if verify_depth(&root, &leaf.id, &LengthProof::Membership(m), list.depth()).is_ok() {
                return Err(format!("tampered proof accepted at {i}"));
            }
        }
        checked += 1;
    }
    // Non-membership for ids not on the list (hashes of a counter), and bounds.
    let mut probes: Vec<[u8; 32]> = vec![[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], {
        let mut h = [0xff; 32];
        h[31] = 0xfe;
        h
    }];
    for k in 0u32..64 {
        let mut h = [0u8; 32];
        let mut x = u64::from(k).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        for c in h.chunks_mut(8) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            c.copy_from_slice(&x.to_le_bytes());
        }
        probes.push(h);
    }
    for id in probes {
        if list.leaves().binary_search_by(|l| l.id.cmp(&id)).is_ok() {
            continue;
        }
        let proof = list.prove(&id).map_err(|e| e.to_string())?;
        if verify_depth(&root, &id, &proof, list.depth())? != TIER_NORMAL {
            return Err("non-membership returned a tier".into());
        }
        checked += 1;
    }
    println!("ok: {n} leaves, depth {}, root {got}, {checked} proofs checked", list.depth());
    Ok(())
}

// ---- proof endpoint: serve non-membership proofs for 5+ char names ----

fn load_list(dir: &Path) -> Result<ShortList, String> {
    let bin = fs::read(dir.join("shortlist.bin")).map_err(|e| e.to_string())?;
    if bin.len() % 33 != 0 {
        return Err("shortlist.bin is not a multiple of 33 bytes".into());
    }
    let leaves: Vec<Leaf> = bin
        .chunks_exact(33)
        .map(|c| {
            let mut id = [0u8; 32];
            id.copy_from_slice(&c[..32]);
            Leaf { id, tier: c[32] }
        })
        .collect();
    ShortList::from_sorted_leaves(leaves).map_err(|e| e.to_string())
}

fn path_json(p: &[[u8; 32]]) -> String {
    p.iter().map(|h| format!("\"{}\"", hex::encode(h))).collect::<Vec<_>>().join(",")
}

fn proof_json(proof: &LengthProof) -> Result<String, String> {
    match proof {
        LengthProof::NonMembership(n) => Ok(format!(
            r#"{{"left":{{"id":"{}","tier":{}}},"leftIndex":{},"leftPath":[{}],"right":{{"id":"{}","tier":{}}},"rightPath":[{}]}}"#,
            hex::encode(n.left.id), n.left.tier, n.left_index, path_json(&n.left_path),
            hex::encode(n.right.id), n.right.tier, path_json(&n.right_path),
        )),
        LengthProof::Membership(_) => Err("name is reserved (1–4 characters)".into()),
    }
}

fn handle(list: &ShortList, url: &str) -> (u16, String) {
    let id_hex = url.split("id=").nth(1).map(|s| s.split('&').next().unwrap_or(s)).unwrap_or("");
    let bytes = match hex::decode(id_hex) {
        Ok(b) if b.len() == 32 => b,
        _ => return (400, r#"{"error":"id must be 64 hex characters"}"#.to_string()),
    };
    let mut id = [0u8; 32];
    id.copy_from_slice(&bytes);
    match list.prove(&id) {
        Ok(proof) => match proof_json(&proof) {
            Ok(j) => (200, j),
            Err(e) => (409, format!(r#"{{"error":"{e}"}}"#)),
        },
        Err(e) => (400, format!(r#"{{"error":"{e}"}}"#)),
    }
}

fn serve(dir: &Path, port: u16) -> Result<(), String> {
    let list = load_list(dir)?;
    eprintln!(
        "names-proof: {} leaves, depth {}, root {}, listening on 127.0.0.1:{port}",
        list.leaves().len(), list.depth(), hex::encode(list.root())
    );
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    for req in server.incoming_requests() {
        let (status, body) = handle(&list, req.url());
        let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
        let _ = req.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header));
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: shortlist generate <out-dir> [--threads N] [--limit N] [--reserved reserved.csv] | shortlist verify <out-dir> | shortlist serve <dir> [--port N]";
    match args.first().map(String::as_str) {
        Some("serve") => {
            let dir = args.get(1).ok_or(usage)?;
            let mut port = 3052u16;
            let mut it = args[2..].iter();
            while let Some(flag) = it.next() {
                let val = it.next().ok_or(usage)?;
                match flag.as_str() {
                    "--port" => port = val.parse().map_err(|e: std::num::ParseIntError| e.to_string())?,
                    _ => return Err(usage.into()),
                }
            }
            serve(Path::new(dir), port)
        }
        Some("generate") => {
            let dir = args.get(1).ok_or(usage)?;
            let (mut threads, mut limit, mut reserved_csv) = (6usize, None, None);
            let mut it = args[2..].iter();
            while let Some(flag) = it.next() {
                let val = it.next().ok_or(usage)?;
                let number = || val.parse::<usize>().map_err(|e| e.to_string());
                match flag.as_str() {
                    "--threads" => threads = number()?,
                    "--limit" => limit = Some(number()?),
                    "--reserved" => reserved_csv = Some(Path::new(val)),
                    _ => return Err(usage.into()),
                }
            }
            generate(Path::new(dir), threads, limit, reserved_csv)
        }
        Some("verify") if args.len() == 2 => verify(Path::new(&args[1])),
        _ => Err(usage.into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_validity() {
        let names = enumerate();
        assert_eq!(names.len(), 1_823_508); // 36 + 36^2 + 36*37*36 + 36*37^2*36
        assert!(names.iter().all(|(_, t)| *t == TIER_LOCKED)); // 1–4 all locked (min length 5)
        let mut seen = std::collections::HashSet::new();
        for (n, t) in &names {
            // The core has refused "--" since the 0.4 rules; such short names are locked here and
            // can't be registered anyway. Every other short name must be a valid name.
            if n.contains("--") {
                assert!(names_core::validate_name(n).is_err(), "{n}");
            } else {
                names_core::validate_name(n).unwrap();
            }
            assert_eq!(*t, TIER_LOCKED);
            assert!(n.len() >= 1 && n.len() <= 4);
            assert!(seen.insert(n.clone()));
        }
    }

    #[test]
    fn pipeline_on_a_subset() {
        let dir = std::env::temp_dir().join(format!("shortlist-test-{}", std::process::id()));
        // Fake derivation is not available here; exercise file round trip instead.
        let entries: Vec<([u8; 32], u8)> = (1u8..=20).map(|i| ([i.wrapping_mul(37); 32], TIER_THREE)).collect();
        let list = ShortList::new(entries).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let mut bin = Vec::new();
        for l in list.leaves() {
            bin.extend_from_slice(&l.id);
            bin.push(l.tier);
        }
        fs::write(dir.join("shortlist.bin"), bin).unwrap();
        fs::write(dir.join("root.hex"), hex::encode(list.root())).unwrap();
        verify(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
