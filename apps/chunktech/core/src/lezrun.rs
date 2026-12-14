//! The LEZ Wallet path's approval and batch runner (`lez_*` methods of [`Module`]).
//!
//! - `lez_prepare_file` / `lez_prepare_folder`: the same plan as the Names path; its transactions
//!   are kept under `<data dir>/lez/<upload id>/<batch>-<index>.bin` (mode 0600).
//! - `lez_quote`: the approval screen's facts: the account, its balance, and the fee from dry runs
//!   of the first piece and the first manifest. Nothing is sent.
//! - `lez_start`: the approval. Only after it does `lez_step` send anything.
//! - `lez_step`: one step, at most one send or one status poll, so ChunkTech's single call thread
//!   is never held for long and the app can show each step. Pieces go in order, each waited for in
//!   a block before the next (the account's nonce orders them); a manifest goes once the pieces it
//!   names are in blocks, with their hashes written in. The state is saved before every send, so a
//!   ChunkTech restart carries on where it was. A send that gave no answer is never sent again by
//!   itself: the upload stops and says so, and only the user's "Send it again" (`lez_start`) does.
//! - `lez_faucet`: test LEZ for the chosen account from the faucet Names Wallet uses.

use crate::lezpay::{
    self, account_hex, base58_of_hex, faucet_answer, faucet_body, faucet_key, grouped, hex32, item_message,
    program_hex, ready_account, safe_upload_id, status_value, write_batch, Failure, Lez, LezHost, LezItem, LezRun,
    FAUCET_URL, FAUCET_WAIT,
};
use crate::{now_ms, reply, Module};
use serde_json::{json, Value};
use std::path::PathBuf;

/// A quote older than this is checked again before Approve.
const QUOTE_FRESH_MS: u64 = 15 * 60 * 1000;

impl Module {
    pub(crate) fn lez_dir(&self, upload_id: &str) -> PathBuf {
        self.data_dir.join("lez").join(upload_id)
    }

    /// Keeps a prepared batch's transactions for the runner (and drops those of uploads no longer
    /// kept).
    pub(crate) fn lez_keep_batch(&self, upload_id: &str, calls: &[Value]) -> Result<Vec<LezItem>, String> {
        let id = safe_upload_id(upload_id)?;
        let kept = self.store.ids();
        if let Ok(entries) = std::fs::read_dir(self.data_dir.join("lez")) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !kept.contains(&name) && name != id {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        let dir = self.lez_dir(id);
        let _ = std::fs::remove_dir_all(&dir);
        write_batch(&dir, 0, calls)
    }

    /// The LEZ path's prepare reply: no `calls_json` (nothing goes to Names Wallet).
    pub(crate) fn lez_reply_shape(out: &mut Value) {
        if let Some(map) = out.as_object_mut() {
            map.remove("calls_json");
            map.remove("options_json");
            map.insert("payer".into(), json!("lez"));
        }
    }

    /// `{state: missing|old|locked|ready, version, line, accounts: [{account, hex, balance}]}`.
    pub fn lez_status(&mut self, host: &dyn LezHost) -> String {
        reply(Ok(status_value(&Lez::new(host))))
    }

    pub fn lez_prepare_file(&mut self, path: &str, mime: &str, program_id: &str) -> String {
        reply(self.prepare_file_as(path, mime, program_id, true))
    }

    pub fn lez_prepare_folder(&mut self, path: &str, program_id: &str) -> String {
        reply(self.prepare_folder_as(path, program_id, true))
    }

    fn lez_upload(&self, upload_id: &str) -> Result<(String, crate::pending::PendingUpload, LezRun), String> {
        let id = safe_upload_id(upload_id)?.to_owned();
        let upload = self.store.get(&id).ok_or("That upload wasn't found. Choose the file again.")?.clone();
        if upload.payer != "lez" {
            return Err("That upload is signed in Names Wallet, not LEZ Wallet.".to_owned());
        }
        let run = upload.lez.clone().ok_or("That upload has no LEZ Wallet plan. Choose the file again.")?;
        Ok((id, upload, run))
    }

    fn lez_save(&mut self, id: &str, run: LezRun, state: Option<&str>, progress: Option<String>, error: Option<Option<String>>) -> Result<Value, String> {
        let upload = self.store.get_mut(id).ok_or("That upload wasn't found.")?;
        upload.completed_calls = run.items.iter().filter(|i| i.confirmed).count();
        upload.lez = Some(run);
        if let Some(state) = state {
            upload.state = state.to_owned();
        }
        if let Some(progress) = progress {
            upload.progress = progress;
        }
        if let Some(error) = error {
            upload.error = error;
        }
        let view = upload.view();
        self.store.save()?;
        Ok(view)
    }

    /// The approval screen's facts. Nothing is sent: two dry runs and two reads.
    pub fn lez_quote(&mut self, host: &dyn LezHost, upload_id: &str, account: &str) -> String {
        reply((|| {
            let (id, upload, mut run) = self.lez_upload(upload_id)?;
            if run.approved {
                return Err("This upload is approved and sending already.".to_owned());
            }
            if upload.state == "done" {
                return Err("This upload is stored already.".to_owned());
            }
            let lez = Lez::new(host);
            let hex = ready_account(&lez, account)?;
            let dir = self.lez_dir(&id);
            let piece_at = run.items.iter().position(|i| i.tx_refs.is_empty()).ok_or("the upload has no pieces")?;
            let manifest_at = run.items.iter().position(|i| !i.tx_refs.is_empty());
            let program = program_hex(if run.items[piece_at].program.is_empty() { &upload.program_id } else { &run.items[piece_at].program })?;

            let dry = |index: usize| -> Result<lezpay::SendOutcome, String> {
                let message = item_message(&dir, run.batch, &run.items, index, true)?;
                lez.send_one(&hex, &program, &message, true).map_err(|f| format!("{}. Nothing was sent.", f.text()))
            };
            let piece = dry(piece_at)?;
            if !piece.ok {
                let version = lez.version().unwrap_or_default();
                return Err(format!("The fee check failed: {}. Nothing was sent.", lezpay::send_error_line(&piece.error, &version)));
            }
            if let Some(why) = &piece.revert {
                return Err(format!("The fee check says the chain would refuse this piece: {why}. Nothing was sent."));
            }
            let manifest = match manifest_at {
                Some(at) => dry(at).ok().filter(|m| m.ok && m.revert.is_none()),
                None => None,
            };
            let piece_fee = piece.fee_at_head.or(piece.max_fee).ok_or("The fee check gave no fee. Nothing was sent.")?;
            let piece_cap = piece.max_fee.unwrap_or(piece_fee).max(piece_fee);
            let manifest_fee = manifest.as_ref().and_then(|m| m.fee_at_head.or(m.max_fee)).unwrap_or(piece_fee);
            let manifest_cap = manifest.as_ref().and_then(|m| m.max_fee).unwrap_or(piece_cap).max(manifest_fee);

            let pieces = run.items.iter().filter(|i| i.tx_refs.is_empty()).count() as u128;
            let manifests = run.items.iter().filter(|i| !i.tx_refs.is_empty()).count() as u128;
            // A folder also stores one links list (a piece and a manifest) per folder, later.
            let lists = if upload.kind == "folder" { upload.folder_dirs.len() as u128 } else { 0 };
            let transactions = pieces + manifests + 2 * lists;
            let about = piece_fee * (pieces + lists) + manifest_fee * (manifests + lists);
            let at_most = piece_cap * (pieces + lists) + manifest_cap * (manifests + lists);
            let balance = lez.balance(&hex).ok().flatten();
            let enough = balance.map(|b| b >= at_most);
            let quote = json!({
                "account": base58_of_hex(&hex),
                "transactions": transactions as u64,
                "pieces": (pieces + lists) as u64,
                "fee_about": about.to_string(),
                "fee_at_most": at_most.to_string(),
                "fee_line": format!("about {} LEZ, at most {} LEZ", grouped(about), grouped(at_most)),
                "piece_fee": piece_fee.to_string(),
                "manifest_checked": manifest.is_some(),
                "balance": balance.map(|b| b.to_string()),
                "balance_line": balance.map(|b| format!("{} LEZ", grouped(b))),
                "enough": enough,
                "checked_ms": now_ms(),
            });
            run.account = base58_of_hex(&hex);
            run.account_hex = hex;
            run.quote = quote.clone();
            run.quote_ms = now_ms();
            let progress = format!("Checked: {} transactions, about {} LEZ. Approve to send.", transactions, grouped(about));
            let mut view = self.lez_save(&id, run, None, Some(progress), None)?;
            view["quote"] = quote;
            Ok(view)
        })())
    }

    /// The approval (or, for an upload that stopped, the user's "Send it again"). Sends nothing
    /// itself: the next `lez_step` does.
    pub fn lez_start(&mut self, host: &dyn LezHost, upload_id: &str, account: &str) -> String {
        reply((|| {
            let (id, upload, mut run) = self.lez_upload(upload_id)?;
            if upload.state == "done" {
                return Err("This upload is stored already.".to_owned());
            }
            let hex = account_hex(account)?;
            if run.quote.is_null() || run.account_hex != hex {
                return Err("Check the fee for this account first (nothing is sent before you approve).".to_owned());
            }
            if !run.approved && now_ms().saturating_sub(run.quote_ms) > QUOTE_FRESH_MS {
                return Err("The fee check is old. Check the fee again, then approve.".to_owned());
            }
            ready_account(&Lez::new(host), account)?;
            let resend = run.stuck.take().is_some();
            if let Some(item) = run.items.get_mut(run.next) {
                if item.tx.is_none() {
                    item.sending_ms = None;
                }
            }
            if !run.approved {
                run.started_ms = now_ms();
            }
            run.approved = true;
            run.last_note = None;
            let progress = if resend {
                "Sending it again…".to_owned()
            } else {
                format!("Approved. Sending {} of {}…", run.next + 1, run.items.len())
            };
            self.lez_save(&id, run, Some("running"), Some(progress), Some(None))
        })())
    }

    /// Stops sending (what is in a block stays there). `lez_start` carries on later.
    pub fn lez_stop(&mut self, upload_id: &str) -> String {
        reply((|| {
            let (id, upload, mut run) = self.lez_upload(upload_id)?;
            if upload.state == "done" {
                return Ok(upload.view());
            }
            run.approved = false;
            let sent = run.items.iter().filter(|i| i.confirmed).count();
            let progress = format!("Stopped after {sent} of {} transactions. Nothing more is sent until you approve again.", run.items.len());
            self.lez_save(&id, run, Some("stopped"), Some(progress), None)
        })())
    }

    /// One step of an approved upload: at most one send or one status poll.
    pub fn lez_step(&mut self, host: &dyn LezHost, upload_id: &str) -> String {
        reply(self.lez_step_inner(host, upload_id))
    }

    fn lez_step_inner(&mut self, host: &dyn LezHost, upload_id: &str) -> Result<Value, String> {
        let (id, upload, mut run) = self.lez_upload(upload_id)?;
        if upload.state == "done" || !run.approved || run.stuck.is_some() {
            return Ok(upload.view());
        }
        let lez = Lez::new(host);
        match lez.sequencer_addr() {
            Ok(addr) if addr.is_empty() => {
                return self.lez_save(&id, run, Some("paused"), Some("Paused: LEZ Wallet is locked. Open LEZ Wallet and unlock it; ChunkTech carries on by itself.".to_owned()), None);
            }
            Err(f) => {
                return self.lez_save(&id, run, Some("paused"), Some(format!("Paused: {}. ChunkTech carries on when LEZ Wallet answers.", f.text())), None);
            }
            Ok(_) => {}
        }
        if run.next >= run.items.len() {
            return self.lez_finish_batch(&id, run);
        }
        let count = run.items.len();
        let at = run.next;
        let label = run.items[at].label.clone();
        let what = if label.is_empty() { format!("transaction {}", at + 1) } else { label.clone() };

        if let Some(tx) = run.items[at].tx.clone() {
            match lez.poll(&tx) {
                Ok(true) => {
                    run.items[at].confirmed = true;
                    run.next += 1;
                    run.confirmed_total += 1;
                    run.last_note = None;
                    if run.next >= count {
                        return self.lez_finish_batch(&id, run);
                    }
                    let progress = format!("{} of {count} in a block. Sending {}…", at + 1, at + 2);
                    return self.lez_save(&id, run, Some("running"), Some(progress), None);
                }
                Ok(false) => {
                    let mins = now_ms().saturating_sub(run.items[at].sent_ms.unwrap_or_else(now_ms)) / 60_000;
                    let progress = if mins >= 2 {
                        format!("Waiting for {} of {count} to be in a block (sent {mins} min ago; this testnet can take 10 minutes or more).", at + 1)
                    } else {
                        format!("Waiting for {} of {count} to be in a block…", at + 1)
                    };
                    return self.lez_save(&id, run, Some("running"), Some(progress), None);
                }
                Err(f) => {
                    run.last_note = Some(f.text());
                    let progress = format!("Waiting for {} of {count}: {}. ChunkTech asks again.", at + 1, f.text());
                    return self.lez_save(&id, run, Some("running"), Some(progress), None);
                }
            }
        }

        if run.items[at].sending_ms.is_some() {
            // Saved as sending, and no answer was recorded (ChunkTech stopped during the send).
            run.stuck = Some(format!("ChunkTech stopped while {what} was being sent, so it can't tell whether it went out. Look at the account's history in LEZ Wallet; press Send it again only if it isn't there."));
            let progress = run.stuck.clone();
            return self.lez_save(&id, run, Some("stuck"), progress, None);
        }

        let dir = self.lez_dir(&id);
        let message = match item_message(&dir, run.batch, &run.items, at, false) {
            Ok(m) => m,
            Err(why) => return self.lez_save(&id, run, Some("failed"), Some(why.clone()), Some(Some(why))),
        };
        let program = program_hex(if run.items[at].program.is_empty() { &upload.program_id } else { &run.items[at].program })?;
        let signer = run.account_hex.clone();
        run.items[at].sending_ms = Some(now_ms());
        self.lez_save(&id, run.clone(), Some("running"), Some(format!("Sending {} of {count}…", at + 1)), None)?;

        match lez.send_one(&signer, &program, &message, false) {
            Ok(out) if out.ok && hex32(&out.tx).is_ok() => {
                let item = &mut run.items[at];
                item.tx = hex32(&out.tx).ok();
                item.sent_ms = Some(now_ms());
                item.sending_ms = None;
                item.max_fee = out.max_fee.map(|f| f.to_string());
                let progress = format!("Sent {} of {count}. Waiting for it to be in a block…", at + 1);
                self.lez_save(&id, run, Some("running"), Some(progress), None)
            }
            Ok(out) if out.ok => {
                run.stuck = Some(format!("LEZ Wallet answered the send of {what} without a transaction hash, so ChunkTech can't follow it. Look at the account's history in LEZ Wallet; press Send it again only if it isn't there."));
                let progress = run.stuck.clone();
                self.lez_save(&id, run, Some("stuck"), progress, None)
            }
            Ok(out) => {
                // LEZ Wallet answered with an error: the send didn't go through it.
                run.items[at].sending_ms = None;
                run.approved = false;
                let why = lezpay::send_error_line(&out.error, &lez.version().unwrap_or_default());
                let progress = format!("Stopped: LEZ Wallet couldn't send {what}: {why}. Fix that (for example Get test LEZ), then press Check the fee again.");
                self.lez_save(&id, run, Some("stopped"), Some(progress), Some(Some(why)))
            }
            Err(Failure::NotLoaded) => {
                run.items[at].sending_ms = None;
                self.lez_save(&id, run, Some("paused"), Some("Paused: LEZ Wallet isn't running. Open LEZ Wallet and unlock it; ChunkTech carries on by itself.".to_owned()), None)
            }
            Err(Failure::Refused(why)) => {
                run.items[at].sending_ms = None;
                run.approved = false;
                let progress = format!("Stopped: LEZ Wallet refused the send of {what}: {why}.");
                self.lez_save(&id, run, Some("stopped"), Some(progress), Some(Some(why)))
            }
            Err(Failure::NoAnswer(why)) => {
                run.stuck = Some(format!("LEZ Wallet didn't answer the send of {what} ({why}), so ChunkTech can't tell whether it went out. Look at the account's history in LEZ Wallet; press Send it again only if it isn't there."));
                let progress = run.stuck.clone();
                self.lez_save(&id, run, Some("stuck"), progress, None)
            }
        }
    }

    /// Every transaction of the batch is in a block: the CID (or, for a folder, the next links
    /// lists) come from the same code the Names path uses.
    fn lez_finish_batch(&mut self, id: &str, mut run: LezRun) -> Result<Value, String> {
        let items: Vec<Value> = run
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| json!({ "index": i, "state": "done", "tx": item.tx }))
            .collect();
        let status = json!({ "state": "done", "completed": items.len(), "count": items.len(), "items": items });
        self.lez_save(id, run.clone(), None, None, None)?;
        let out = self.store.apply_names_status(id, &status)?;
        if let Some(calls_json) = out["next_batch"]["calls_json"].as_str() {
            let calls: Vec<Value> = serde_json::from_str(calls_json).map_err(|e| format!("the folder's next step couldn't be read: {e}"))?;
            let batch = run.batch + 1;
            run.items = write_batch(&self.lez_dir(id), batch, &calls)?;
            run.batch = batch;
            run.next = 0;
            let progress = format!("Files stored. Now the folder index ({} transactions)…", run.items.len());
            let mut view = self.lez_save(id, run, Some("running"), Some(progress), None)?;
            if let Some(ready) = out.get("ready_set_text").filter(|r| !r.is_null()) {
                view["ready_set_text"] = ready.clone();
            }
            return Ok(view);
        }
        let total = run.confirmed_total;
        run.approved = false;
        let progress = format!("Stored on LEZ ({total} transactions in blocks, paid with LEZ Wallet).");
        let mut view = self.lez_save(id, run, Some("done"), Some(progress), None)?;
        let _ = std::fs::remove_dir_all(self.lez_dir(id));
        if let Some(ready) = out.get("ready_set_text").filter(|r| !r.is_null()) {
            view["ready_set_text"] = ready.clone();
        }
        Ok(view)
    }

    /// Test LEZ for `account` from the faucet Names Wallet uses. The first call starts the ask (on a
    /// thread of its own: the faucet answers once its transfer is in a block); calls while it is
    /// under way answer `{code: "pending", retry: true}`; the first call after it ended takes its
    /// answer (`{ok, tx, amount, …}` or `{ok: false, code, reason}`), once.
    pub fn lez_faucet(&mut self, host: &dyn LezHost, account: &str) -> String {
        reply((|| {
            let hex = account_hex(account)?;
            {
                let mut asks = self.faucet.lock().map_err(|_| "the faucet ask broke; restart ChunkTech")?;
                match asks.get(&hex).map(|v| v["code"] == "pending") {
                    Some(true) => return Ok(asks.get(&hex).cloned().unwrap_or(Value::Null)),
                    Some(false) => return Ok(asks.remove(&hex).unwrap_or(Value::Null)),
                    None => {}
                }
            }
            let lez = Lez::new(host);
            let hex = ready_account(&lez, account)?;
            let key = faucet_key(&lez, &hex)?;
            let b58 = base58_of_hex(&hex);
            let pending = json!({ "ok": false, "code": "pending", "retry": true, "account": b58, "reason": "Asking the faucet… the test LEZ come once its transfer is in a block." });
            self.faucet.lock().map_err(|_| "the faucet ask broke; restart ChunkTech")?.insert(hex.clone(), pending.clone());
            let asks = self.faucet.clone();
            let http = self.http.clone();
            let body = faucet_body(&key, &b58);
            let spawned = std::thread::Builder::new().name("chunktech-faucet".into()).spawn(move || {
                let answer = match http.post_json(FAUCET_URL, &body, FAUCET_WAIT).and_then(|(status, text)| faucet_answer(status, &text)) {
                    Ok(mut value) => {
                        if value.get("ok").is_none() && value.get("tx").is_some() {
                            value["ok"] = json!(true);
                        }
                        value
                    }
                    Err(why) => json!({ "ok": false, "code": "failed", "retry": false, "reason": why }),
                };
                if let Ok(mut map) = asks.lock() {
                    map.insert(hex, answer);
                }
            });
            if let Err(e) = spawned {
                self.faucet.lock().map_err(|_| "the faucet ask broke; restart ChunkTech")?.remove(&account_hex(account)?);
                return Err(format!("couldn't ask the faucet: {e}"));
            }
            Ok(pending)
        })())
    }
}
