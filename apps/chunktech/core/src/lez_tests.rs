//! Unit tests of the LEZ Wallet path (`lezpay`, `lezrun`) against a stand-in `lez_core`.

use crate::cid::{encode_cid, DEFAULT_CHUNK_PROGRAM};
use crate::lezpay::{
    self,
    account_hex, account_of_commitment, b64url, base58_of_hex, classify_message, clean_remote, faucet_answer,
    parse_version, Failure, Http, LezHost, NoHost, Presence,
};
use crate::{now_ms, Module};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chunktech-lez-test-{tag}-{}-{}", std::process::id(), now_ms()));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn parse(reply: &str) -> Value {
    serde_json::from_str(reply).unwrap()
}

const COMMITMENT: [u8; 32] = [7u8; 32];

fn signer_hex() -> String {
    hex::encode(account_of_commitment(&COMMITMENT))
}

fn program_hex() -> String {
    hex::encode(bs58::decode(DEFAULT_CHUNK_PROGRAM).into_vec().unwrap())
}

/// One recorded send: the eight contract arguments.
#[derive(Debug, Clone)]
struct Sent {
    account_ids: Value,
    root: u64,
    signing: Value,
    message: Vec<u8>,
    payer: String,
    programs: Value,
    fee_params: String,
    dry_run: bool,
}

struct StandIn {
    presence: Presence,
    version: Result<String, Failure>,
    sequencer: RefCell<String>,
    accounts: Value,
    balance: String,
    commitment: String,
    sends: RefCell<Vec<Sent>>,
    /// Scripted answers for real sends (default: success with tx = sha256(message)).
    send_script: RefCell<VecDeque<Result<String, Failure>>>,
    /// Scripted poll answers (default: true).
    poll_script: RefCell<VecDeque<bool>>,
    polls: RefCell<Vec<String>>,
    calls: RefCell<Vec<String>>,
    /// An error every dry run answers with (lez_core 0.8.0's "wallet FFI error 99").
    dry_error: Option<String>,
}

impl StandIn {
    fn ready() -> Self {
        StandIn {
            presence: Presence::Up,
            version: Ok("0.8.0".to_owned()),
            sequencer: RefCell::new("http://sequencer.test:3040".to_owned()),
            accounts: json!([
                { "account_id": signer_hex(), "is_public": true },
                { "account_id": "ab".repeat(32), "is_public": false }
            ]),
            balance: "50000000".to_owned(),
            commitment: hex::encode(COMMITMENT),
            sends: RefCell::new(Vec::new()),
            send_script: RefCell::new(VecDeque::new()),
            poll_script: RefCell::new(VecDeque::new()),
            polls: RefCell::new(Vec::new()),
            calls: RefCell::new(Vec::new()),
            dry_error: None,
        }
    }

    fn real_sends(&self) -> Vec<Sent> {
        self.sends.borrow().iter().filter(|s| !s.dry_run).cloned().collect()
    }

    fn note(&self, method: &str) {
        self.calls.borrow_mut().push(method.to_owned());
    }
}

fn dry_reply(fee: &str) -> String {
    json!({
        "success": true, "tx_hash": "", "secrets": [], "is_dry_run": true,
        "dry_run": { "fee_at_head": fee, "cycles": "100", "revert_reason": null, "wire_bytes": "600" },
        "fee": { "kind": "public", "payer": "x", "gas_limit": "1000", "tip": "0", "max_fee": "3000" },
        "error": ""
    })
    .to_string()
}

impl LezHost for StandIn {
    fn presence(&self) -> Presence {
        self.presence
    }
    fn version(&self, _: Duration) -> Result<String, Failure> {
        self.note("version");
        self.version.clone()
    }
    fn get_sequencer_addr(&self, _: Duration) -> Result<String, Failure> {
        self.note("get_sequencer_addr");
        Ok(self.sequencer.borrow().clone())
    }
    fn list_accounts(&self, _: Duration) -> Result<Value, Failure> {
        self.note("list_accounts");
        Ok(self.accounts.clone())
    }
    fn get_balance(&self, _: &str, is_public: bool, _: Duration) -> Result<String, Failure> {
        self.note("get_balance");
        assert!(is_public);
        Ok(self.balance.clone())
    }
    fn get_public_account_initial_key(&self, _: &str, _: Duration) -> Result<String, Failure> {
        self.note("get_public_account_initial_key");
        Ok(self.commitment.clone())
    }
    fn send_generic_public_transaction(
        &self,
        account_ids: &Value,
        root: u64,
        signing: &Value,
        message: &[u8],
        payer: &str,
        programs: &Value,
        fee_params: &str,
        dry_run: bool,
        _: Duration,
    ) -> Result<String, Failure> {
        self.note("send_generic_public_transaction");
        self.sends.borrow_mut().push(Sent {
            account_ids: account_ids.clone(),
            root,
            signing: signing.clone(),
            message: message.to_vec(),
            payer: payer.to_owned(),
            programs: programs.clone(),
            fee_params: fee_params.to_owned(),
            dry_run,
        });
        if dry_run {
            if let Some(error) = &self.dry_error {
                return Ok(json!({ "success": false, "tx_hash": "", "error": error }).to_string());
            }
            return Ok(dry_reply(if message.first() == Some(&1) { "700" } else { "1000" }));
        }
        if let Some(scripted) = self.send_script.borrow_mut().pop_front() {
            return scripted;
        }
        let tx = hex::encode(Sha256::digest(message));
        Ok(json!({ "success": true, "tx_hash": tx, "secrets": [], "is_dry_run": false, "dry_run": null,
                   "fee": { "kind": "public", "max_fee": "3000" }, "error": "" })
        .to_string())
    }
    fn poll_transaction_status(&self, tx: &str, _: Duration) -> Result<bool, Failure> {
        self.note("poll_transaction_status");
        self.polls.borrow_mut().push(tx.to_owned());
        Ok(self.poll_script.borrow_mut().pop_front().unwrap_or(true))
    }
}

#[test]
fn helpers_encode_and_parse_as_the_contract_needs() {
    // RFC 4648 base64url, unpadded (the SDK's `{"_bytes": …}` form).
    assert_eq!(b64url(b""), "");
    assert_eq!(b64url(b"f"), "Zg");
    assert_eq!(b64url(b"fo"), "Zm8");
    assert_eq!(b64url(b"foo"), "Zm9v");
    assert_eq!(b64url(&[0xfb, 0xff]), "-_8");
    assert_eq!(parse_version("0.8.1"), Some((0, 8, 1)));
    assert_eq!(parse_version("v0.10.2-rc1"), Some((0, 10, 2)));
    assert_eq!(parse_version("{\"version\":\"0.4.3\"}"), Some((0, 4, 3)));
    assert_eq!(parse_version("8"), None);
    let hex = signer_hex();
    let b58 = base58_of_hex(&hex);
    assert_eq!(account_hex(&b58).unwrap(), hex);
    assert_eq!(account_hex(&format!("Public/{b58}")).unwrap(), hex);
    assert_eq!(account_hex(&hex.to_uppercase()).unwrap(), hex);
    assert!(account_hex(&format!("Private/{b58}")).is_err());
    assert!(account_hex("nope").is_err());
    assert_eq!(account_hex(DEFAULT_CHUNK_PROGRAM).unwrap(), program_hex());
    assert_eq!(clean_remote("a\u{202E}b\n  c", 10), "ab c");
    assert_eq!(classify_message(r#"{"code":"unknown_method","message":"no version"}"#), Failure::Refused("no version".into()));
    assert!(matches!(classify_message("Timed out waiting for reply"), Failure::NoAnswer(_)));
}

#[test]
fn status_tells_missing_old_locked_and_ready_and_never_sends() {
    let dir = temp_dir("status");
    let mut module = Module::new(dir.join("data"));
    assert_eq!(parse(&module.lez_status(&NoHost))["value"]["state"], "missing");

    let mut old = StandIn::ready();
    old.version = Ok("0.4.3".into());
    let s = parse(&module.lez_status(&old));
    assert_eq!(s["value"]["state"], "old");
    assert_eq!(s["value"]["version"], "0.4.3");
    assert!(s["value"]["line"].as_str().unwrap().contains("0.8.0"));
    assert_eq!(*old.calls.borrow(), vec!["version".to_owned()], "an old lez_core is asked its version only");

    let mut unknown = StandIn::ready();
    unknown.version = Err(Failure::Refused("unknown method version".into()));
    assert_eq!(parse(&module.lez_status(&unknown))["value"]["state"], "old");

    let mut down = StandIn::ready();
    down.presence = Presence::Down;
    assert_eq!(parse(&module.lez_status(&down))["value"]["state"], "missing");
    assert!(down.calls.borrow().is_empty(), "a module nobody listens for is never called");

    let locked = StandIn::ready();
    *locked.sequencer.borrow_mut() = String::new();
    let s = parse(&module.lez_status(&locked));
    assert_eq!(s["value"]["state"], "locked");
    assert_eq!(s["value"]["line"], "Open LEZ Wallet and unlock it, then press Try again.");

    let ready = StandIn::ready();
    let s = parse(&module.lez_status(&ready));
    assert_eq!(s["value"]["state"], "ready", "{s}");
    let accounts = s["value"]["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 1, "private accounts are left out");
    assert_eq!(accounts[0]["hex"], signer_hex());
    assert_eq!(accounts[0]["account"], base58_of_hex(&signer_hex()));
    assert_eq!(accounts[0]["balance"], "50000000");
    assert!(ready.sends.borrow().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_upload_quotes_waits_for_approval_then_sends_pieces_and_manifest_in_order() {
    let dir = temp_dir("file");
    let sample = dir.join("hello.txt");
    fs::write(&sample, b"hello permanent LEZ, paid with LEZ Wallet").unwrap();
    let mut module = Module::new(dir.join("data"));
    let host = StandIn::ready();
    let account = base58_of_hex(&signer_hex());

    let prep = parse(&module.lez_prepare_file(sample.to_str().unwrap(), "", ""));
    assert_eq!(prep["success"], true, "{prep}");
    assert_eq!(prep["value"]["payer"], "lez");
    assert!(prep["value"].get("calls_json").is_none(), "nothing goes to Names Wallet");
    let id = prep["value"]["upload_id"].as_str().unwrap().to_owned();

    // Not approved: a step sends nothing.
    let step = parse(&module.lez_step(&host, &id));
    assert_eq!(step["value"]["state"], "prepared");
    assert!(host.sends.borrow().is_empty());
    // Approve before a quote: refused.
    assert_eq!(parse(&module.lez_start(&host, &id, &account))["success"], false);

    let quote = parse(&module.lez_quote(&host, &id, &account));
    assert_eq!(quote["success"], true, "{quote}");
    let q = &quote["value"]["quote"];
    assert_eq!(q["transactions"], 2);
    assert_eq!(q["fee_about"], "1700"); // one piece (1000) + one manifest (700)
    assert_eq!(q["fee_at_most"], "6000");
    assert_eq!(q["enough"], true);
    {
        let sends = host.sends.borrow();
        assert_eq!(sends.len(), 2, "two dry runs");
        for s in sends.iter() {
            assert!(s.dry_run);
            assert_eq!(s.account_ids, json!([signer_hex()]));
            assert_eq!(s.root, 0);
            assert_eq!(s.signing, json!([true]));
            assert_eq!(s.payer, "");
            assert_eq!(s.programs, json!([program_hex()]));
            assert_eq!(s.fee_params, "");
        }
        assert_eq!(sends[0].message[0], 0, "the first dry run is a piece");
        assert_eq!(sends[1].message[0], 1, "the second is the manifest");
    }
    assert!(host.real_sends().is_empty(), "the quote sends nothing");

    let started = parse(&module.lez_start(&host, &id, &account));
    assert_eq!(started["value"]["state"], "running", "{started}");
    assert!(host.real_sends().is_empty(), "approval itself sends nothing");

    // Piece: sent, then waited for.
    host.poll_script.borrow_mut().push_back(false);
    let s1 = parse(&module.lez_step(&host, &id));
    assert_eq!(s1["value"]["state"], "running", "{s1}");
    assert_eq!(host.real_sends().len(), 1);
    let piece_tx = hex::encode(Sha256::digest(&host.real_sends()[0].message));
    let s2 = parse(&module.lez_step(&host, &id));
    assert!(s2["value"]["progress"].as_str().unwrap().contains("Waiting"), "{s2}");
    assert_eq!(host.real_sends().len(), 1, "no second send while the piece waits");
    let _ = parse(&module.lez_step(&host, &id)); // poll: in a block
    // Manifest: its piece hash is written in.
    let s4 = parse(&module.lez_step(&host, &id));
    assert_eq!(s4["success"], true, "{s4}");
    let real = host.real_sends();
    assert_eq!(real.len(), 2);
    let manifest = &real[1].message;
    assert_eq!(manifest[0], 1);
    let offset = crate::chunking::manifest_piece_txs_offset("hello.txt", "text/plain; charset=utf-8");
    assert_eq!(hex::encode(&manifest[offset..offset + 32]), piece_tx);
    let done = parse(&module.lez_step(&host, &id));
    assert_eq!(done["value"]["state"], "done", "{done}");
    let manifest_tx = hex::encode(Sha256::digest(manifest));
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&hex::decode(&manifest_tx).unwrap());
    assert_eq!(done["value"]["cid"], encode_cid(&raw));
    assert_eq!(done["value"]["payer"], "lez");
    assert!(!dir.join("data").join("lez").join(&id).exists(), "the kept transactions go once stored");
    // Nothing more is sent.
    let _ = parse(&module.lez_step(&host, &id));
    assert_eq!(host.real_sends().len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_send_without_an_answer_is_never_sent_again_by_itself() {
    let dir = temp_dir("stuck");
    let sample = dir.join("a.bin");
    fs::write(&sample, [1u8, 2, 3, 4, 5]).unwrap();
    let mut module = Module::new(dir.join("data"));
    let host = StandIn::ready();
    let account = base58_of_hex(&signer_hex());
    let id = parse(&module.lez_prepare_file(sample.to_str().unwrap(), "", ""))["value"]["upload_id"].as_str().unwrap().to_owned();
    assert_eq!(parse(&module.lez_quote(&host, &id, &account))["success"], true);
    assert_eq!(parse(&module.lez_start(&host, &id, &account))["success"], true);
    host.send_script.borrow_mut().push_back(Err(Failure::NoAnswer("timed out".into())));
    let s = parse(&module.lez_step(&host, &id));
    assert_eq!(s["value"]["state"], "stuck", "{s}");
    for _ in 0..3 {
        let _ = parse(&module.lez_step(&host, &id));
    }
    assert_eq!(host.real_sends().len(), 1, "no resend by itself");
    // A restart keeps it stuck.
    let mut again = Module::new(dir.join("data"));
    assert_eq!(parse(&again.lez_step(&host, &id))["value"]["state"], "stuck");
    assert_eq!(host.real_sends().len(), 1);
    // The user's "Send it again".
    assert_eq!(parse(&again.lez_start(&host, &id, &account))["value"]["state"], "running");
    let _ = parse(&again.lez_step(&host, &id));
    assert_eq!(host.real_sends().len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_error_answer_stops_and_a_locked_wallet_pauses() {
    let dir = temp_dir("errors");
    let sample = dir.join("a.txt");
    fs::write(&sample, b"abc").unwrap();
    let mut module = Module::new(dir.join("data"));
    let host = StandIn::ready();
    let account = base58_of_hex(&signer_hex());
    let id = parse(&module.lez_prepare_file(sample.to_str().unwrap(), "", ""))["value"]["upload_id"].as_str().unwrap().to_owned();
    parse(&module.lez_quote(&host, &id, &account));
    parse(&module.lez_start(&host, &id, &account));
    *host.sequencer.borrow_mut() = String::new();
    let paused = parse(&module.lez_step(&host, &id));
    assert_eq!(paused["value"]["state"], "paused");
    assert!(host.real_sends().is_empty());
    *host.sequencer.borrow_mut() = "http://sequencer.test:3040".into();
    host.send_script.borrow_mut().push_back(Ok(json!({ "success": false, "tx_hash": "", "error": "insufficient balance" }).to_string()));
    let stopped = parse(&module.lez_step(&host, &id));
    assert_eq!(stopped["value"]["state"], "stopped", "{stopped}");
    assert!(stopped["value"]["progress"].as_str().unwrap().contains("insufficient balance"));
    let _ = parse(&module.lez_step(&host, &id));
    assert_eq!(host.real_sends().len(), 1, "a stopped upload sends nothing more");
    // Try again (a fresh quote is still within its time).
    parse(&module.lez_start(&host, &id, &account));
    let _ = parse(&module.lez_step(&host, &id));
    assert_eq!(host.real_sends().len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn old_or_missing_lez_core_is_never_asked_to_send() {
    let dir = temp_dir("old");
    let sample = dir.join("a.txt");
    fs::write(&sample, b"abc").unwrap();
    let mut module = Module::new(dir.join("data"));
    let account = base58_of_hex(&signer_hex());
    let id = parse(&module.lez_prepare_file(sample.to_str().unwrap(), "", ""))["value"]["upload_id"].as_str().unwrap().to_owned();
    let mut old = StandIn::ready();
    old.version = Ok("0.4.3".into());
    let q = parse(&module.lez_quote(&old, &id, &account));
    assert_eq!(q["success"], false);
    assert!(q["error"].as_str().unwrap().contains("0.8.0"));
    assert!(old.sends.borrow().is_empty());
    assert_eq!(parse(&module.lez_quote(&NoHost, &id, &account))["success"], false);
    // A Names upload can't be driven by the LEZ runner.
    let names_id = parse(&module.prepare_file(sample.to_str().unwrap(), "", ""))["value"]["upload_id"].as_str().unwrap().to_owned();
    assert_eq!(parse(&module.lez_quote(&StandIn::ready(), &names_id, &account))["success"], false);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn folder_upload_runs_its_links_batches_through_the_same_runner() {
    let dir = temp_dir("folder");
    let site = dir.join("site");
    fs::create_dir_all(site.join("assets")).unwrap();
    fs::write(site.join("index.html"), b"<h1>Hello LEZ</h1>").unwrap();
    fs::write(site.join("assets").join("app.js"), b"console.log(1);").unwrap();
    let mut module = Module::new(dir.join("data"));
    let host = StandIn::ready();
    let account = base58_of_hex(&signer_hex());
    let id = parse(&module.lez_prepare_folder(site.to_str().unwrap(), ""))["value"]["upload_id"].as_str().unwrap().to_owned();
    let q = parse(&module.lez_quote(&host, &id, &account));
    assert_eq!(q["value"]["quote"]["transactions"], 8, "{q}"); // 4 file txs + 2 links lists x 2
    parse(&module.lez_start(&host, &id, &account));
    let mut last = Value::Null;
    for _ in 0..40 {
        last = parse(&module.lez_step(&host, &id));
        if last["value"]["state"] == "done" {
            break;
        }
    }
    assert_eq!(last["value"]["state"], "done", "{last}");
    assert_eq!(host.real_sends().len(), 8);
    assert!(last["value"]["cid"].as_str().unwrap().starts_with('z'));
    let _ = fs::remove_dir_all(&dir);
}

struct FakeFaucet {
    bodies: Mutex<Vec<String>>,
}

impl Http for FakeFaucet {
    fn post_json(&self, url: &str, body: &str, _: Duration) -> Result<(u16, String), String> {
        assert_eq!(url, crate::lezpay::FAUCET_URL);
        self.bodies.lock().unwrap().push(body.to_owned());
        Ok((200, json!({ "jsonrpc": "2.0", "id": 1, "result": { "ok": true, "tx": "cd".repeat(32), "amount": "20000000", "block": 12 } }).to_string()))
    }
}

#[test]
fn faucet_asks_with_the_checked_initial_key_and_answers_once() {
    let dir = temp_dir("faucet");
    let fake = Arc::new(FakeFaucet { bodies: Mutex::new(Vec::new()) });
    let mut module = Module::with_http(dir.join("data"), fake.clone());
    let host = StandIn::ready();
    let account = base58_of_hex(&signer_hex());
    let first = parse(&module.lez_faucet(&host, &account));
    assert_eq!(first["value"]["code"], "pending", "{first}");
    let mut answer = Value::Null;
    for _ in 0..200 {
        let r = parse(&module.lez_faucet(&host, &account));
        if r["value"]["code"] != "pending" {
            answer = r;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(answer["value"]["ok"], true, "{answer}");
    assert_eq!(answer["value"]["amount"], "20000000");
    assert_eq!(answer["value"]["block"], "12");
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    let body: Value = serde_json::from_str(&bodies[0]).unwrap();
    assert_eq!(body["method"], "bridge_faucet");
    assert_eq!(body["params"][0], format!("00{}", hex::encode(COMMITMENT)));
    assert_eq!(body["params"][1], format!("Public/{account}"));

    // A key that isn't this account's: the faucet isn't asked.
    let mut wrong = StandIn::ready();
    wrong.commitment = hex::encode([9u8; 32]);
    let r = parse(&module.lez_faucet(&wrong, &account));
    assert_eq!(r["success"], false, "{r}");
    assert_eq!(fake.bodies.lock().unwrap().len(), 1);

    assert_eq!(faucet_answer(429, "").unwrap()["code"], "rate_limited");
    assert_eq!(faucet_answer(503, "").unwrap()["retry"], true);
    assert!(faucet_answer(200, r#"{"error":{"message":"one claim per day"}}"#).unwrap_err().contains("one claim per day"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn uploads_saved_before_0_2_0_still_load_as_names_uploads() {
    let dir = temp_dir("compat");
    fs::create_dir_all(dir.join("data")).unwrap();
    let old = json!({ "uploads": [{
        "upload_id": "ct-1-1", "kind": "file", "program_id": DEFAULT_CHUNK_PROGRAM, "names_request_id": null,
        "filename": "a.txt", "size": 3, "stored_size": 3, "compressed": false, "compress_note": "",
        "pieces": 1, "total_calls": 2, "manifest_item_index": 1, "folder_phase": null, "folder_files": [],
        "folder_dirs": [], "pending_manifests": [], "file_cids": {}, "dir_cids": {}, "has_index": false,
        "skipped_symlinks": [], "pending_name": null, "state": "prepared", "completed_calls": 0, "paused": false,
        "progress": "Ready", "cid": null, "hash": null, "root_sha256": null, "fee_spent": null, "error": null,
        "created_ms": 1
    }]});
    fs::write(dir.join("data").join("pending.json"), old.to_string()).unwrap();
    let module = Module::new(dir.join("data"));
    let listed = parse(&module.list_pending());
    assert_eq!(listed["value"][0]["upload_id"], "ct-1-1");
    assert_eq!(listed["value"][0]["payer"], "names");
    assert!(listed["value"][0]["lez"].is_null());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_lez_core_that_cannot_sign_is_told_plainly_and_never_sent_to() {
    assert!(lezpay::send_error_line("send_generic_public_transaction: wallet FFI error 99", "0.8.0").starts_with(lezpay::CANT_SIGN_LINE));
    assert!(lezpay::send_error_line("send_generic_public_transaction: wallet FFI error 99", "0.8.1").starts_with(lezpay::CANT_SIGN_LINE));
    assert_eq!(lezpay::send_error_line("send_generic_public_transaction: wallet FFI error 99", "0.9.0"), "send_generic_public_transaction: wallet FFI error 99");
    assert_eq!(lezpay::send_error_line("insufficient funds", "0.8.0"), "insufficient funds");
    assert_eq!(lezpay::send_error_line(" ", "0.8.0"), "LEZ Wallet gave no reason");

    let dir = temp_dir("cantsign");
    let sample = dir.join("a.txt");
    fs::write(&sample, b"abc").unwrap();
    let mut module = Module::new(dir.join("data"));
    let account = base58_of_hex(&signer_hex());
    let id = parse(&module.lez_prepare_file(sample.to_str().unwrap(), "", ""))["value"]["upload_id"].as_str().unwrap().to_owned();
    let mut host = StandIn::ready();
    host.dry_error = Some("send_generic_public_transaction: wallet FFI error 99".to_owned());
    let q = parse(&module.lez_quote(&host, &id, &account));
    assert_eq!(q["success"], false);
    let error = q["error"].as_str().unwrap();
    assert!(error.contains("can't sign program calls yet") && error.contains("Nothing was sent"), "{error}");
    // No approval without a passing dry run, and nothing real was sent.
    assert_eq!(parse(&module.lez_start(&host, &id, &account))["success"], false);
    assert!(host.real_sends().is_empty());
    let _ = fs::remove_dir_all(&dir);
}
