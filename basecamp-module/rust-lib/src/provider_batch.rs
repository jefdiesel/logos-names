//! Generic ordered batch of program calls (`calls`, Names 0.23).
//!
//! One approval sheet for an ordered list of public program calls (each validated with the exact
//! same checks as `call`): total count, total fees (about / at most), every account touched across
//! the batch, Program Registry labels/warnings, token trial runs when any item reaches token
//! accounts, and the app's summary marked as the app's own words.
//!
//! After approval, Names sends the items in order on a background thread:
//! - Per-item progress (`pending` → `sending` → `done` | `failed` | `skipped`) is persisted
//!   atomically (mode 0600) in `<batches_dir>/<request_id>.json` so `provider.json` stays small
//!   and an interrupted batch resumes automatically after a restart from the first unfinished item.
//! - Between items, the worker yields the signing account's turn (`names-turns/<account>.lock`,
//!   matching `cli/src/turn.rs`) so the person's own Send can run without nonce collisions,
//!   reporting `"Paused for your Send"` while waiting and resuming once the Send finishes.
//! - Stops immediately at the first failure with a plain message (remaining items are marked
//!   `skipped` and nothing further is sent).
//! - Optional `tx_refs` (`[{offset, from_item}]`) on an item let a later call embed the 32-byte
//!   confirmed transaction hash of an earlier call in the same batch (refused on any item that
//!   reaches token accounts, signer LEZ balance, or `token_setup`).

use crate::cli;
use crate::provider::{self, clean_text, CALL, MAX_TEXT, SIGNER};
use crate::provider_private::grouped;
use crate::registry::{self, AccountId};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Request kind for a batch of ordered program calls.
pub const CALLS: &str = "calls";

/// Maximum calls in one `calls` batch.
///
/// Why 2,000: a 128 MiB upload using LEZ v2 448 KiB payloads is ~293 pieces + 1 manifest, and
/// a multi-file site of up to 64 files totaling 128 MiB stays well under 2,000 transactions.
/// Capping at 2,000 allows large multi-step workflows under one approval while bounding memory,
/// disk usage, and maximum runtime so a buggy or hostile app cannot queue an unbounded tx storm.
pub const MAX_BATCH_CALLS: usize = 2_000;

/// Maximum decoded instruction size for a single item in a `calls` batch (512 KiB).
/// Matches LEZ's 500,000-byte per-block storage-gas target (e.g. a 448 KiB data payload plus
/// Borsh framing) while remaining safely below the 1,000,000-byte block maximum.
pub const MAX_BATCH_INSTRUCTION: usize = 512 * 1024;

/// Maximum total decoded instruction bytes across all items in one `calls` batch (140 MiB).
/// Holds a 128 MiB upload plus manifests and framing while bounding memory and disk use.
pub const MAX_BATCH_TOTAL_BYTES: usize = 140 * 1024 * 1024;

/// Maximum length of an optional per-item human label.
pub const MAX_ITEM_LABEL: usize = 80;

/// Maximum `tx_refs` substitutions on a single item (e.g. up to MAX_BATCH_CALLS - 1).
pub const MAX_TX_REFS_PER_ITEM: usize = MAX_BATCH_CALLS;

/// Job name for a running `calls` batch (cannot collide with any LNS name).
pub const BATCH_JOB: &str = "-batch";

/// Progress prefix while the batch yields its signing account to the person's own Send.
pub const PAUSED_FOR_SEND: &str = "Paused for your Send";

/// Longest a batch stays paused for another process asking for the signing account before
/// carrying on (matches `cli/src/turn.rs::UPLOAD_MAX_PAUSE`).
pub const BATCH_MAX_PAUSE: Duration = Duration::from_secs(20 * 60);

const TURN_POLL: Duration = Duration::from_millis(250);
const TURN_SAY_AGAIN: Duration = Duration::from_secs(60);

/// One 32-byte transaction-hash substitution inside a batch item's instruction bytes:
/// before sending this item, write the 32-byte hash of confirmed item `from_item` at
/// `offset..offset + 32`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxRef {
    pub offset: usize,
    pub from_item: usize,
}

/// One call inside a validated batch, persisted in `<batches_dir>/<request_id>.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchItemState {
    pub index: usize,
    pub label: Option<String>,
    pub program: String,
    pub accounts: Value,
    /// Hex-encoded instruction bytes; cleared once this item is confirmed or the batch is scrubbed.
    pub instruction: String,
    pub instruction_len: usize,
    pub tx_refs: Vec<TxRef>,
    pub reaches_tokens: bool,
    pub token_program: Option<String>,
    pub token_setup: Option<String>,
    /// `"pending" | "sending" | "done" | "failed" | "skipped"`
    pub state: String,
    pub tx: Option<String>,
    pub fee: Value,
    pub error: Option<String>,
}

impl BatchItemState {
    pub fn to_json(&self) -> Value {
        let mut obj = json!({
            "index": self.index,
            "program": self.program,
            "accounts": self.accounts,
            "instruction": self.instruction,
            "instruction_len": self.instruction_len,
            "reaches_tokens": self.reaches_tokens,
            "state": self.state,
        });
        if let Some(label) = &self.label {
            obj["label"] = json!(label);
        }
        if !self.tx_refs.is_empty() {
            obj["tx_refs"] = Value::from(
                self.tx_refs
                    .iter()
                    .map(|r| json!({ "offset": r.offset, "from_item": r.from_item }))
                    .collect::<Vec<_>>(),
            );
        }
        if let Some(tp) = &self.token_program {
            obj["token_program"] = json!(tp);
        }
        if let Some(ts) = &self.token_setup {
            obj["token_setup"] = json!(ts);
        }
        if let Some(tx) = &self.tx {
            obj["tx"] = json!(tx);
        }
        if !self.fee.is_null() {
            obj["fee"] = self.fee.clone();
        }
        if let Some(error) = &self.error {
            obj["error"] = json!(error);
        }
        obj
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let tx_refs = v["tx_refs"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|r| Some(TxRef { offset: r["offset"].as_u64()? as usize, from_item: r["from_item"].as_u64()? as usize }))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            index: v["index"].as_u64()? as usize,
            label: v["label"].as_str().map(str::to_owned),
            program: v["program"].as_str()?.to_owned(),
            accounts: v["accounts"].clone(),
            instruction: v["instruction"].as_str().unwrap_or_default().to_owned(),
            instruction_len: v["instruction_len"].as_u64().unwrap_or(0) as usize,
            tx_refs,
            reaches_tokens: v["reaches_tokens"] == true,
            token_program: v["token_program"].as_str().map(str::to_owned),
            token_setup: v["token_setup"].as_str().map(str::to_owned),
            state: v["state"].as_str().unwrap_or("pending").to_owned(),
            tx: v["tx"].as_str().map(str::to_owned),
            fee: v["fee"].clone(),
            error: v["error"].as_str().map(str::to_owned),
        })
    }

    /// Reconstructs a single-call-shaped request JSON object so `Names::build_public_call_change`
    /// and token trial helpers can operate on any item identically to a standalone `call`.
    pub fn as_call_request(&self, resolved_instruction_hex: &str) -> Value {
        let mut req = json!({
            "kind": CALL,
            "program": self.program,
            "accounts": self.accounts,
            "instruction": resolved_instruction_hex,
            "instruction_len": self.instruction_len,
            "reaches_tokens": self.reaches_tokens,
        });
        if let Some(tp) = &self.token_program {
            req["token_program"] = json!(tp);
        }
        if let Some(ts) = &self.token_setup {
            req["token_setup"] = json!(ts);
        }
        req
    }

    /// App-visible summary of this item (never leaks raw instructions or private wallet details).
    pub fn app_view(&self) -> Value {
        let mut obj = json!({
            "index": self.index,
            "state": self.state,
        });
        if let Some(label) = &self.label {
            obj["label"] = json!(label);
        }
        if let Some(tx) = &self.tx {
            obj["tx"] = json!(tx);
        }
        if let Some(error) = &self.error {
            obj["error"] = json!(error);
        }
        obj
    }
}

/// Full persisted state of one `calls` batch (`<batches_dir>/<request_id>.json`).
#[derive(Debug, Clone)]
pub struct BatchState {
    pub request_id: String,
    pub app: String,
    pub signer: Option<String>,
    pub zone: String,
    pub created: u64,
    pub started: Option<u64>,
    pub finished: Option<u64>,
    pub paused: bool,
    pub stopped_at: Option<usize>,
    pub fee_spent: u128,
    pub items: Vec<BatchItemState>,
    /// Epoch ms after which no call starts (a Basecamp intent's time budget, Names 0.24): the
    /// rest are `skipped` and the batch ends with [`TIME_STOP`]. None: no limit.
    pub stop_at: Option<u64>,
}

impl BatchState {
    pub fn path(batches_dir: &Path, request_id: &str) -> PathBuf {
        batches_dir.join(format!("{request_id}.json"))
    }

    pub fn to_json(&self) -> Value {
        json!({
            "request_id": self.request_id,
            "app": self.app,
            "signer": self.signer,
            "zone": self.zone,
            "created": self.created,
            "started": self.started,
            "finished": self.finished,
            "paused": self.paused,
            "stopped_at": self.stopped_at,
            "fee_spent": self.fee_spent.to_string(),
            "items": self.items.iter().map(BatchItemState::to_json).collect::<Vec<_>>(),
            "stop_at": self.stop_at,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let items = v["items"]
            .as_array()?
            .iter()
            .map(BatchItemState::from_json)
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            request_id: v["request_id"].as_str()?.to_owned(),
            app: v["app"].as_str()?.to_owned(),
            signer: v["signer"].as_str().map(str::to_owned),
            zone: v["zone"].as_str().unwrap_or(crate::zones::HOME).to_owned(),
            created: v["created"].as_u64().unwrap_or(0),
            started: v["started"].as_u64(),
            finished: v["finished"].as_u64(),
            paused: v["paused"] == true,
            stopped_at: v["stopped_at"].as_u64().map(|n| n as usize),
            fee_spent: v["fee_spent"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
            items,
            stop_at: v["stop_at"].as_u64(),
        })
    }

    pub fn save(&self, batches_dir: &Path) -> Result<(), String> {
        cli::private_dir(batches_dir).map_err(|e| format!("cannot create batch folder: {e}"))?;
        let path = Self::path(batches_dir, &self.request_id);
        cli::write_private(&path, self.to_json().to_string().as_bytes())
            .map_err(|e| format!("cannot save batch state: {e}"))
    }

    pub fn load(batches_dir: &Path, request_id: &str) -> Result<Self, String> {
        let path = Self::path(batches_dir, request_id);
        let text = fs::read_to_string(&path).map_err(|e| format!("cannot read batch state: {e}"))?;
        let val: Value = serde_json::from_str(&text).map_err(|e| format!("corrupt batch state: {e}"))?;
        Self::from_json(&val).ok_or_else(|| "unreadable batch state".to_owned())
    }

    /// Removes raw instruction bytes from all items on disk once a batch is decided
    /// (done, failed, rejected, cancelled, or expired) while keeping per-item `tx`/status.
    pub fn scrub_instructions(batches_dir: &Path, request_id: &str) {
        if let Ok(mut state) = Self::load(batches_dir, request_id) {
            let mut changed = false;
            for item in &mut state.items {
                if !item.instruction.is_empty() {
                    item.instruction.clear();
                    changed = true;
                }
            }
            if changed {
                let _ = state.save(batches_dir);
            }
        }
    }

    /// Removes the sidecar file completely (used when decided requests are pruned).
    pub fn remove_file(batches_dir: &Path, request_id: &str) {
        let _ = fs::remove_file(Self::path(batches_dir, request_id));
    }

    pub fn completed_count(&self) -> usize {
        self.items.iter().filter(|i| i.state == "done").count()
    }

    pub fn current_index(&self) -> Option<usize> {
        self.items.iter().find(|i| i.state == "sending").or_else(|| self.items.iter().find(|i| i.state == "pending")).map(|i| i.index)
    }

    pub fn all_done(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|i| i.state == "done")
    }

    pub fn last_tx(&self) -> Option<&str> {
        self.items.iter().rev().find_map(|i| i.tx.as_deref())
    }

    /// Compact app-facing progress snapshot embedded in `request_status` responses.
    pub fn progress_view(&self) -> Value {
        let total = self.items.len();
        let completed = self.completed_count();
        let current = self.current_index();
        let finished = self.all_done() || self.stopped_at.is_some();
        let progress = format_batch_progress(completed, total, current, self.paused, finished, self.stopped_at);
        json!({
            "count": total,
            "completed": completed,
            "current": if finished { Value::Null } else { json!(current) },
            "paused": self.paused,
            "progress": progress,
            "fee_spent": if self.fee_spent > 0 { json!(self.fee_spent.to_string()) } else { Value::Null },
            "items": self.items.iter().map(BatchItemState::app_view).collect::<Vec<_>>(),
        })
    }
}

/// Output of validating a `propose_calls` request before queuing.
#[derive(Debug)]
pub struct ValidatedBatch {
    /// Summary request object kept in `provider.json` (no raw instruction hex).
    pub request: Value,
    /// Full batch state kept in `<batches_dir>/<request_id>.json`.
    pub state: BatchState,
    /// Distinct program IDs called across the batch (for root-allowed and Program Registry checks).
    pub distinct_programs: Vec<AccountId>,
}

/// Parses and validates `tx_refs` for item `index` (`instruction_len` bytes).
fn parse_tx_refs(
    raw: Option<&Value>,
    index: usize,
    instruction_len: usize,
    reaches_tokens: bool,
    touches_signer_lez: bool,
    is_token_setup: bool,
) -> Result<Vec<TxRef>, String> {
    let Some(val) = raw else { return Ok(Vec::new()) };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let arr = val.as_array().ok_or_else(|| format!("call #{}: tx_refs must be a JSON array", index + 1))?;
    if arr.is_empty() {
        return Ok(Vec::new());
    }
    if reaches_tokens || touches_signer_lez || is_token_setup {
        return Err(format!(
            "call #{}: tx_refs is not allowed on a call that reaches token accounts or moves signer LEZ",
            index + 1
        ));
    }
    if arr.len() > MAX_TX_REFS_PER_ITEM {
        return Err(format!("call #{}: at most {MAX_TX_REFS_PER_ITEM} tx_refs per call", index + 1));
    }
    let mut refs = Vec::with_capacity(arr.len());
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(arr.len());
    for entry in arr {
        let obj = entry.as_object().ok_or_else(|| format!("call #{}: each tx_ref must be {{\"offset\", \"from_item\"}}", index + 1))?;
        let offset = obj
            .get("offset")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("call #{}: tx_ref offset must be a non-negative integer", index + 1))? as usize;
        let from_item = obj
            .get("from_item")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("call #{}: tx_ref from_item must be a non-negative integer", index + 1))? as usize;
        if from_item >= index {
            return Err(format!(
                "call #{}: tx_ref from_item ({from_item}) must refer to an earlier call (< {index})",
                index + 1
            ));
        }
        let end = offset.checked_add(32).ok_or_else(|| format!("call #{}: tx_ref offset overflows", index + 1))?;
        if end > instruction_len {
            return Err(format!(
                "call #{}: tx_ref at offset {offset} (+32) exceeds instruction length ({instruction_len})",
                index + 1
            ));
        }
        spans.push((offset, end));
        refs.push(TxRef { offset, from_item });
    }
    spans.sort_unstable();
    for pair in spans.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(format!("call #{}: tx_refs ranges overlap", index + 1));
        }
    }
    Ok(refs)
}

/// Validates an ordered list of calls for `propose_calls`, checking every item with the exact
/// same rules as `call` (`provider::call_request_with_limit`).
///
/// `label_for` resolves the Program Registry label for each distinct program (called once per
/// distinct program, never 2,000 times for a 2,000-item batch).
#[allow(clippy::too_many_arguments)]
pub fn batch_request<L>(
    app: &str,
    calls_json: &str,
    summary: &str,
    prefer_option: Option<String>,
    names_registry: Option<&AccountId>,
    token_program: Option<&AccountId>,
    fee_quote: Option<&Value>,
    now: u64,
    mut label_for: L,
) -> Result<ValidatedBatch, String>
where
    L: FnMut(&AccountId) -> Option<Value>,
{
    let raw: Value = serde_json::from_str(calls_json.trim()).map_err(|e| format!("the calls list is not JSON: {e}"))?;
    let list = raw.as_array().ok_or("calls_json must be a JSON array of calls")?;
    if list.is_empty() {
        return Err("a calls request needs at least one call".to_owned());
    }
    if list.len() > MAX_BATCH_CALLS {
        return Err(format!(
            "a calls request has at most {MAX_BATCH_CALLS} calls (got {})",
            list.len()
        ));
    }

    let mut label_cache: std::collections::HashMap<AccountId, Option<Value>> = std::collections::HashMap::new();
    let mut distinct_programs: Vec<AccountId> = Vec::new();
    let mut program_entries: Vec<Value> = Vec::new();
    let mut items: Vec<BatchItemState> = Vec::with_capacity(list.len());
    let mut total_bytes: usize = 0;
    let mut prefer: Option<String> = prefer_option;
    let mut any_reaches_tokens = false;
    let mut any_touches_signer_lez = false;
    let mut all_effects: Vec<String> = Vec::new();
    let mut effects_seen: BTreeSet<String> = BTreeSet::new();
    let mut all_warnings: Vec<String> = Vec::new();
    let mut warnings_seen: BTreeSet<String> = BTreeSet::new();
    let mut touched_accounts: Vec<Value> = Vec::new();
    let mut touched_seen: BTreeSet<String> = BTreeSet::new();

    for (idx, entry) in list.iter().enumerate() {
        let obj = entry.as_object().ok_or_else(|| format!("call #{}: each call must be a JSON object", idx + 1))?;
        let program_id = obj
            .get("program_id")
            .or_else(|| obj.get("program"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("call #{}: missing \"program_id\"", idx + 1))?;
        let instruction_hex = obj
            .get("instruction_hex")
            .or_else(|| obj.get("instruction"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("call #{}: missing \"instruction_hex\"", idx + 1))?;
        let accounts_json = match obj.get("accounts").or_else(|| obj.get("accounts_json")) {
            None | Some(Value::Null) => "[]".to_owned(),
            Some(Value::String(s)) => s.clone(),
            Some(arr @ Value::Array(_)) => arr.to_string(),
            Some(_) => return Err(format!("call #{}: \"accounts\" must be a JSON array", idx + 1)),
        };
        let item_label = match obj.get("label") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                let cleaned = clean_text(s, MAX_ITEM_LABEL);
                if cleaned.is_empty() { None } else { Some(cleaned) }
            }
            Some(_) => return Err(format!("call #{}: \"label\" must be a string", idx + 1)),
        };

        let prog_id = registry::parse_account(program_id.trim().strip_prefix("Public/").unwrap_or(program_id.trim()))
            .map_err(|e| format!("call #{}: {e}", idx + 1))?;
        let label = label_cache.entry(prog_id).or_insert_with(|| label_for(&prog_id)).clone();

        let checked = provider::call_request_with_limit(
            app,
            program_id,
            &accounts_json,
            instruction_hex,
            "",
            label.as_ref(),
            names_registry,
            token_program,
            MAX_BATCH_INSTRUCTION,
            now,
        )
        .map_err(|e| format!("call #{}: {e}", idx + 1))?;

        let inst_len = checked["instruction_len"].as_u64().unwrap_or(0) as usize;
        total_bytes = total_bytes.saturating_add(inst_len);
        if total_bytes > MAX_BATCH_TOTAL_BYTES {
            return Err(format!(
                "total instruction bytes across calls exceed the {} MiB limit",
                MAX_BATCH_TOTAL_BYTES / (1024 * 1024)
            ));
        }

        if let Some(hint) = checked["account_hint"].as_str() {
            match &prefer {
                Some(existing) if existing != hint => {
                    return Err("all calls in a batch must prefer at most one signer account".to_owned());
                }
                _ => prefer = Some(hint.to_owned()),
            }
        }

        let reaches_tokens = checked["reaches_tokens"] == true;
        let is_token_setup = checked["token_setup"].is_string();
        let touches_signer_lez = checked["accounts"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|a| a["account"] == SIGNER && a["balance"] == true);

        let tx_refs = parse_tx_refs(
            obj.get("tx_refs"),
            idx,
            inst_len,
            reaches_tokens,
            touches_signer_lez,
            is_token_setup,
        )?;

        any_reaches_tokens |= reaches_tokens;
        any_touches_signer_lez |= touches_signer_lez;

        if !distinct_programs.contains(&prog_id) {
            distinct_programs.push(prog_id);
            program_entries.push(json!({
                "program": checked["program"],
                "label": checked["program_label"],
            }));
        }

        for eff in checked["effects"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if effects_seen.insert(eff.to_owned()) {
                all_effects.push(eff.to_owned());
            }
        }
        for warn in checked["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if warnings_seen.insert(warn.to_owned()) {
                all_warnings.push(warn.to_owned());
            }
        }
        for acc in checked["accounts"].as_array().into_iter().flatten() {
            let key = format!(
                "{}|{}|{}|{}",
                acc["account"].as_str().unwrap_or_default(),
                acc["program"].as_str().unwrap_or(checked["program"].as_str().unwrap_or_default()),
                acc["balance"].as_bool().unwrap_or(false),
                acc["seed"].as_str().unwrap_or_default()
            );
            if touched_seen.insert(key) {
                let mut entry = acc.clone();
                if entry.get("program").is_none() || entry["program"].is_null() {
                    entry["program"] = checked["program"].clone();
                }
                touched_accounts.push(entry);
            }
        }

        items.push(BatchItemState {
            index: idx,
            label: item_label,
            program: checked["program"].as_str().unwrap_or_default().to_owned(),
            accounts: checked["accounts"].clone(),
            instruction: checked["instruction"].as_str().unwrap_or_default().to_owned(),
            instruction_len: inst_len,
            tx_refs,
            reaches_tokens,
            token_program: checked["token_program"].as_str().map(str::to_owned),
            token_setup: checked["token_setup"].as_str().map(str::to_owned),
            state: "pending".to_owned(),
            tx: None,
            fee: Value::Null,
            error: None,
        });
    }

    let mut request = provider::base(app, CALLS, now)?;
    let req_id = request["id"].as_str().unwrap_or_default().to_owned();
    let count = items.len();
    let (fee_about, fee_at_most, fee_note) = estimate_batch_fees(total_bytes as u64, count, fee_quote);

    request.insert("count".into(), json!(count));
    request.insert("completed".into(), json!(0));
    request.insert("current".into(), Value::Null);
    request.insert("paused".into(), json!(false));
    request.insert("total_bytes".into(), json!(total_bytes));
    request.insert("programs".into(), Value::from(program_entries));
    request.insert("touched_accounts".into(), Value::from(touched_accounts));
    request.insert("reaches_tokens".into(), json!(any_reaches_tokens));
    request.insert("touches_signer_lez".into(), json!(any_touches_signer_lez));
    request.insert("effects".into(), json!(all_effects));
    request.insert("warnings".into(), json!(all_warnings));
    request.insert("app_summary".into(), json!(clean_text(summary, MAX_TEXT)));
    request.insert("fee_about".into(), json!(fee_about.to_string()));
    request.insert("fee_at_most".into(), json!(fee_at_most.to_string()));
    request.insert("fee_note".into(), json!(fee_note));
    request.insert("progress".into(), json!(format!("{count} {}", if count == 1 { "transaction" } else { "transactions" })));
    if let Some(prefer) = prefer {
        request.insert("account_hint".into(), json!(prefer));
    }

    let state = BatchState {
        request_id: req_id,
        app: app.to_owned(),
        signer: None,
        zone: crate::zones::HOME.to_owned(),
        created: now,
        started: None,
        finished: None,
        paused: false,
        stopped_at: None,
        fee_spent: 0,
        items,
        stop_at: None,
    };

    Ok(ValidatedBatch {
        request: Value::Object(request),
        state,
        distinct_programs,
    })
}

/// Estimates total fees (`about`, `at_most`, `fee_note`) for a batch of `count` calls carrying
/// `total_bytes` of instruction payloads, using the chain's fee quote when available or LEZ's
/// floor rates otherwise.
pub fn estimate_batch_fees(total_bytes: u64, count: usize, quote: Option<&Value>) -> (u128, u128, String) {
    let exec_base = quote
        .and_then(|q| q["base_fee_exec"].as_str().and_then(|s| s.parse::<u128>().ok()))
        .unwrap_or(10)
        .max(1);
    let stor_base = quote
        .and_then(|q| q["base_fee_stor"].as_str().and_then(|s| s.parse::<u128>().ok()))
        .unwrap_or(8)
        .max(8);
    let count_u128 = count as u128;
    // Per-transaction overhead (~440 billed bytes) + instruction bytes, and conservative cycles.
    let billed_bytes = u128::from(total_bytes).saturating_add(count_u128.saturating_mul(440));
    let est_cycles = count_u128
        .saturating_mul(10_000)
        .saturating_add(u128::from(total_bytes).saturating_mul(2));
    let about = billed_bytes
        .saturating_mul(stor_base)
        .saturating_add(est_cycles.saturating_mul(exec_base));
    // Upper bound accounts for gas-limit headroom (2x cycles) and fee growth across blocks (+50%).
    let at_most = about.saturating_mul(3).div_ceil(2).max(about);
    let note = format!("about {} LEZ, at most {} LEZ", grouped(about), grouped(at_most));
    (about, at_most, note)
}

/// Decodes an item's instruction bytes and patches any `tx_refs` from earlier confirmed items'
/// 32-byte transaction hashes.
pub fn resolve_instruction(item: &BatchItemState, prior_txs: &[Option<[u8; 32]>]) -> Result<Vec<u8>, String> {
    let mut bytes = registry::unhex(&item.instruction).map_err(|_| format!("call #{}: unreadable instruction bytes", item.index + 1))?;
    if bytes.is_empty() {
        return Err(format!("call #{}: instruction bytes are empty", item.index + 1));
    }
    for r in &item.tx_refs {
        let hash = prior_txs
            .get(r.from_item)
            .and_then(|h| *h)
            .ok_or_else(|| format!("call #{}: earlier call #{} has no transaction hash yet", item.index + 1, r.from_item + 1))?;
        let end = r.offset.checked_add(32).ok_or("tx_ref offset overflow")?;
        if end > bytes.len() {
            return Err(format!("call #{}: tx_ref offset {} out of bounds", item.index + 1, r.offset));
        }
        bytes[r.offset..end].copy_from_slice(&hash);
    }
    Ok(bytes)
}

/// Parses a 64-char hex transaction hash (optional `0x` prefix) into 32 bytes.
pub fn parse_tx_hash_bytes(tx: &str) -> Option<[u8; 32]> {
    let hex = tx.trim().strip_prefix("0x").unwrap_or(tx.trim());
    let bytes = registry::unhex(hex).ok()?;
    <[u8; 32]>::try_from(bytes).ok()
}

/// Formats a plain-English progress line for a `calls` batch.
pub fn format_batch_progress(
    completed: usize,
    total: usize,
    current: Option<usize>,
    paused: bool,
    finished: bool,
    failed_at: Option<usize>,
) -> String {
    if let Some(idx) = failed_at {
        return format!("Stopped at call {} of {total} ({completed} done)", idx + 1);
    }
    if finished && completed >= total {
        return format!(
            "Done: {total} {} confirmed",
            if total == 1 { "transaction" } else { "transactions" }
        );
    }
    if paused {
        return format!("{PAUSED_FOR_SEND} ({completed} of {total} done)");
    }
    match current {
        Some(idx) => format!("Sending {} of {total} ({completed} done)…", idx + 1),
        None => format!("{completed} of {total} done"),
    }
}

/// Outcome returned by the sender closure for one item in [`run_batch`].
#[derive(Debug, Clone)]
pub struct SentItem {
    pub tx: String,
    pub fee: Value,
    pub fee_paid: u128,
}

/// Generic sequential batch runner:
/// - Resumes automatically from the first item whose `state != "done"`.
/// - Yields the account's turn between items via `wait_turn` (pausing for the person's own Send).
/// - Substitutes any `tx_refs` from earlier confirmed items' transaction hashes.
/// - Persists `BatchState` atomically after each item so a restart never re-sends finished items.
/// - Stops immediately at the first failure, marks remaining pending items `"skipped"`, and returns
///   the plain error message.
pub fn run_batch<W, S>(
    state: &mut BatchState,
    batches_dir: &Path,
    log_path: Option<&Path>,
    mut wait_turn: W,
    mut send_item: S,
) -> Result<(), String>
where
    W: FnMut(&mut BatchState) -> Result<Option<File>, String>,
    S: FnMut(&BatchItemState, &[u8]) -> Result<SentItem, String>,
{
    if state.started.is_none() {
        state.started = Some(provider::now_ms());
    }
    if let Some(log) = log_path {
        append_log_line(log, &json!({ "event": "start", "turns": true, "total": state.items.len() }).to_string());
    }
    state.save(batches_dir)?;

    let mut prior_txs: Vec<Option<[u8; 32]>> = state
        .items
        .iter()
        .map(|item| item.tx.as_deref().and_then(parse_tx_hash_bytes))
        .collect();

    let total = state.items.len();
    for idx in 0..total {
        if state.items[idx].state == "done" {
            continue;
        }
        // Cut off while it was being sent (Basecamp closed): `send_item` gets it as `sending`, and
        // only finds out what became of it.
        let cut_off = state.items[idx].state == "sending";
        if !cut_off && past_stop(state) {
            return Err(stop_for_time(state, idx, batches_dir, log_path));
        }
        // Take the account's turn politely before sending this item; drops automatically at end of loop body.
        let _turn_lock = wait_turn(state)?;
        if !cut_off && past_stop(state) {
            return Err(stop_for_time(state, idx, batches_dir, log_path));
        }

        let resolved = match resolve_instruction(&state.items[idx], &prior_txs) {
            Ok(bytes) => bytes,
            Err(why) => {
                mark_failed(state, idx, &why, batches_dir, log_path);
                return Err(why);
            }
        };

        let item_snapshot = state.items[idx].clone();
        state.items[idx].state = "sending".to_owned();
        state.save(batches_dir)?;

        match send_item(&item_snapshot, &resolved) {
            Ok(sent) => {
                prior_txs[idx] = parse_tx_hash_bytes(&sent.tx);
                state.items[idx].state = "done".to_owned();
                state.items[idx].tx = Some(sent.tx.clone());
                state.items[idx].fee = sent.fee;
                state.items[idx].error = None;
                state.items[idx].instruction.clear();
                state.fee_spent = state.fee_spent.saturating_add(sent.fee_paid);
                state.save(batches_dir)?;
                if let Some(log) = log_path {
                    append_log_line(
                        log,
                        &json!({ "event": "item_done", "index": idx, "total": total, "tx": sent.tx }).to_string(),
                    );
                }
            }
            Err(why) => {
                mark_failed(state, idx, &why, batches_dir, log_path);
                return Err(why);
            }
        }
    }

    state.paused = false;
    state.finished = Some(provider::now_ms());
    state.save(batches_dir)?;
    if let Some(log) = log_path {
        append_log_line(log, &json!({ "event": "done", "total": total }).to_string());
    }
    Ok(())
}

/// Where the names tool leaves the hash of an app's call it sent: a whole request's (`index`
/// None), or one call's of a batch.
pub fn sent_file(batches_dir: &Path, request_id: &str, index: Option<usize>) -> PathBuf {
    batches_dir.join(index.map_or_else(|| format!("{request_id}.sent"), |index| format!("{request_id}.{index}.sent")))
}

/// What the names tool left in a [`sent_file`] (cli/src/module.rs, `Note`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentNote {
    /// Signed and about to be handed to the sequencer: it may or may not have got there.
    Trying(String),
    /// The sequencer took it.
    Sent(String),
    /// It was not sent, or was refused.
    NotSent,
}

pub fn sent_note(file: &Path) -> Option<SentNote> {
    let text = fs::read_to_string(file).ok()?;
    let line = text.strip_suffix('\n')?;
    if line == "none" {
        return Some(SentNote::NotSent);
    }
    let (trying, hash) = line.strip_prefix("trying ").map_or((false, line), |hash| (true, hash));
    parse_tx_hash_bytes(hash)?;
    Some(if trying { SentNote::Trying(hash.to_owned()) } else { SentNote::Sent(hash.to_owned()) })
}

/// How long after a restart a call cut off while it was being sent is given to leave a note: the
/// names tool goes on without Basecamp, and may still be checking the call or waiting for its turn.
/// After 3 minutes without Basecamp it sends nothing any more (`SEND_WITHOUT_PARENT`).
pub const SENT_FILE_WAIT: std::time::Duration = std::time::Duration::from_secs(240);

/// What a call says whose sending was cut off without a trace of its hash.
pub const CUT_OFF: &str = "Basecamp was closed while this was being sent, so it may have gone through. It isn't sent again; check before asking for it again";

/// The same for one whose answer was lost on the way, and that wasn't found on the chain since.
pub const NO_ANSWER: &str = "The network gave no answer while this was being sent, so it may have gone through. It isn't sent again; check before asking for it again";

/// What a call says that the names tool didn't send, or that was refused, after Basecamp closed.
pub const NOT_SENT: &str = "Basecamp was closed before this went out, so it wasn't sent. You can ask for it again";

/// How long a call only known as `Trying` is looked for on the chain, from the first look: Basecamp
/// may be opened again only the next day.
pub const TRYING_WAIT_MS: u64 = 30 * 60 * 1000;

/// What a batch stopped by its time budget ends with (Names 0.24, a Basecamp intent).
pub const TIME_STOP: &str = "stopped before the rest: the time the asking app allows ran out. Nothing else was sent; the app can ask again for the rest";

fn past_stop(state: &BatchState) -> bool {
    state.stop_at.is_some_and(|stop| provider::now_ms() >= stop)
}

/// Ends the batch before item `idx` because its time budget ran out: items not started are
/// `skipped`, nothing is marked failed, and nothing more is sent.
fn stop_for_time(state: &mut BatchState, idx: usize, batches_dir: &Path, log_path: Option<&Path>) -> String {
    for rest in &mut state.items[idx..] {
        if rest.state == "pending" || rest.state == "sending" {
            rest.state = "skipped".to_owned();
        }
    }
    state.paused = false;
    state.stopped_at = Some(idx);
    state.finished = Some(provider::now_ms());
    let _ = state.save(batches_dir);
    if let Some(log) = log_path {
        append_log_line(log, &json!({ "event": "time_stop", "index": idx }).to_string());
    }
    TIME_STOP.to_owned()
}

fn mark_failed(state: &mut BatchState, idx: usize, why: &str, batches_dir: &Path, log_path: Option<&Path>) {
    state.items[idx].state = "failed".to_owned();
    state.items[idx].error = Some(why.to_owned());
    for rest in &mut state.items[idx + 1..] {
        if rest.state == "pending" {
            rest.state = "skipped".to_owned();
        }
    }
    state.paused = false;
    state.stopped_at = Some(idx);
    state.finished = Some(provider::now_ms());
    let _ = state.save(batches_dir);
    if let Some(log) = log_path {
        append_log_line(log, &json!({ "event": "failed", "index": idx, "error": why }).to_string());
    }
}

fn append_log_line(log_path: &Path, line: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "{line}");
    }
}

// ── Per-account turn-taking (compatible with `cli/src/turn.rs`) ──────────────

/// The folder of turn locks for a CLI wallet folder (`<wallet>/names-turns`, matching `cli/src/turn.rs`).
pub fn turns_dir(wallet_dir: &Path) -> PathBuf {
    wallet_dir.join("names-turns")
}

fn pid_alive(pid: u32) -> bool {
    // SAFETY: kill with signal 0 only checks process existence.
    pid == std::process::id() || unsafe { libc::kill(pid as libc::pid_t, 0) } == 0
}

/// Whether another live process is currently asking for `account`'s turn (`<account>.want-<pid>`).
pub fn other_wants_turn(dir: &Path, bare_account: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return false };
    let prefix = format!("{bare_account}.want-");
    let mut found = false;
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(pid) = file.to_str().and_then(|n| n.strip_prefix(&prefix)).and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        if pid_alive(pid) {
            found = true;
        } else {
            let _ = fs::remove_file(entry.path());
        }
    }
    found
}

fn try_lock_turn(path: &Path) -> Result<Option<File>, String> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("cannot open turn lock {}: {e}", path.display()))?;
    // SAFETY: plain non-blocking flock on a descriptor owned by this function.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(None)
    } else {
        Err(format!("cannot lock {}: {err}", path.display()))
    }
}

/// Waits politely for `bare_account`'s turn: while another process asks for the account (such as
/// the person's own Send) or holds its lock, pauses and invokes `on_pause(true)`, then `on_pause(false)`
/// once the lock is acquired. Returns the held lock file, which releases the turn on drop.
pub fn take_polite_turn<F>(
    dir: &Path,
    bare_account: &str,
    max_pause: Duration,
    mut on_pause: F,
) -> Result<File, String>
where
    F: FnMut(bool),
{
    cli::private_dir(dir).map_err(|e| format!("cannot create turn folder: {e}"))?;
    let lock_path = dir.join(format!("{bare_account}.lock"));
    let started = Instant::now();
    let mut paused = false;
    let mut last_said: Option<Instant> = None;

    loop {
        let asked = other_wants_turn(dir, bare_account);
        if !asked || started.elapsed() >= max_pause {
            if let Some(file) = try_lock_turn(&lock_path)? {
                if paused {
                    on_pause(false);
                }
                return Ok(file);
            }
        }
        if !paused || last_said.is_none_or(|t| t.elapsed() >= TURN_SAY_AGAIN) {
            paused = true;
            last_said = Some(Instant::now());
            on_pause(true);
        }
        std::thread::sleep(TURN_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prog(byte: u8) -> String {
        registry::account_text(&[byte; 32])
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "names-batch-test-{tag}-{}-{}",
            std::process::id(),
            provider::now_ms()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn empty_and_over_cap_batches_are_refused() {
        let err = batch_request("demo", "[]", "nothing", None, None, None, None, 100, |_| None).err().unwrap();
        assert!(err.contains("at least one"), "{err}");

        let one = json!({ "program_id": prog(7), "accounts": [], "instruction_hex": "01" });
        let too_many = Value::Array(vec![one; MAX_BATCH_CALLS + 1]).to_string();
        let err = batch_request("demo", &too_many, "too many", None, None, None, None, 100, |_| None).err().unwrap();
        assert!(err.contains("at most"), "{err}");
    }

    #[test]
    fn each_item_is_validated_like_call() {
        let native = registry::account_text(&registry::NATIVE_TOKEN);
        let calls = json!([
            { "program_id": prog(7), "accounts": [], "instruction_hex": "01" },
            { "program_id": native, "accounts": [], "instruction_hex": "01" },
        ])
        .to_string();
        let err = batch_request("demo", &calls, "mixed", None, None, None, None, 100, |_| None).err().unwrap();
        assert!(err.contains("call #2") && err.contains("native token"), "{err}");

        let bad_hex = json!([
            { "program_id": prog(7), "accounts": [], "instruction_hex": "zzzz" },
        ])
        .to_string();
        let err = batch_request("demo", &bad_hex, "bad hex", None, None, None, None, 100, |_| None).err().unwrap();
        assert!(err.contains("call #1") && err.contains("hex"), "{err}");
    }

    #[test]
    fn tx_refs_validated_and_substituted_in_order() {
        let p = prog(9);
        // Out-of-order from_item refused.
        let bad = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "00".repeat(40), "tx_refs": [{"offset": 4, "from_item": 0}] }
        ])
        .to_string();
        assert!(batch_request("demo", &bad, "bad ref", None, None, None, None, 100, |_| None).is_err());

        // Valid 2-item batch: item 1 embeds item 0's confirmed 32-byte tx hash at offset 4.
        let good = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "aa01", "label": "Piece 1" },
            {
                "program_id": p,
                "accounts": [],
                "instruction_hex": format!("01020304{}ff", "00".repeat(32)),
                "label": "Manifest",
                "tx_refs": [{"offset": 4, "from_item": 0}]
            }
        ])
        .to_string();
        let mut validated = batch_request("demo", &good, "Store file", None, None, None, None, 100, |_| None).unwrap();
        assert_eq!(validated.request["count"], 2);
        assert_eq!(validated.request["app_summary"], "Store file");

        let dir = temp_dir("txrefs");
        let piece_hash = "ab".repeat(32);
        let manifest_hash = "cd".repeat(32);
        let mut seen_bytes: Vec<Vec<u8>> = Vec::new();
        run_batch(
            &mut validated.state,
            &dir,
            None,
            |_| Ok(None),
            |item, bytes| {
                seen_bytes.push(bytes.to_vec());
                let tx = if item.index == 0 { piece_hash.clone() } else { manifest_hash.clone() };
                Ok(SentItem { tx, fee: Value::Null, fee_paid: 1_000 })
            },
        )
        .unwrap();

        assert_eq!(seen_bytes[0], vec![0xaa, 0x01]);
        let mut expected_manifest = vec![0x01, 0x02, 0x03, 0x04];
        expected_manifest.extend_from_slice(&[0xab; 32]);
        expected_manifest.push(0xff);
        assert_eq!(seen_bytes[1], expected_manifest);
        assert!(validated.state.all_done());
        assert_eq!(validated.state.fee_spent, 2_000);
        assert_eq!(validated.state.items[1].tx.as_deref(), Some(manifest_hash.as_str()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_time_budget_starts_no_call_after_it_and_survives_a_restart() {
        let p = prog(13);
        let calls = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01" },
            { "program_id": p, "accounts": [], "instruction_hex": "02" },
        ])
        .to_string();
        let dir = temp_dir("time-stop");

        // Already past: nothing is sent, every call is skipped, nothing is failed.
        let mut late = batch_request("demo", &calls, "Two calls", None, None, None, None, 100, |_| None).unwrap();
        late.state.stop_at = Some(1);
        late.state.save(&dir).unwrap();
        assert_eq!(BatchState::load(&dir, &late.state.request_id).unwrap().stop_at, Some(1), "kept across a restart");
        let mut sent = Vec::new();
        let err = run_batch(&mut late.state, &dir, None, |_| Ok(None), |item, _| {
            sent.push(item.index);
            Ok(SentItem { tx: format!("{:064x}", item.index + 1), fee: Value::Null, fee_paid: 1 })
        })
        .unwrap_err();
        assert_eq!(err, TIME_STOP);
        assert!(sent.is_empty());
        assert!(late.state.items.iter().all(|item| item.state == "skipped"), "{:?}", late.state.items);
        assert_eq!(late.state.stopped_at, Some(0));
        assert!(late.state.finished.is_some());

        // Runs out while waiting for the account's turn before call 2: call 1 was sent, call 2 is skipped.
        let mut mid = batch_request("demo", &calls, "Two calls", None, None, None, None, 100, |_| None).unwrap();
        mid.state.stop_at = Some(provider::now_ms() + 60_000);
        let mut turns = 0;
        let mut sent = Vec::new();
        let err = run_batch(
            &mut mid.state,
            &dir,
            None,
            |state| {
                turns += 1;
                if turns == 2 {
                    state.stop_at = Some(1);
                }
                Ok(None)
            },
            |item, _| {
                sent.push(item.index);
                Ok(SentItem { tx: format!("{:064x}", item.index + 1), fee: Value::Null, fee_paid: 1 })
            },
        )
        .unwrap_err();
        assert_eq!(err, TIME_STOP);
        assert_eq!(sent, vec![0]);
        assert_eq!(mid.state.items[0].state, "done");
        assert_eq!(mid.state.items[1].state, "skipped");

        // No budget: as before.
        let mut free = batch_request("demo", &calls, "Two calls", None, None, None, None, 100, |_| None).unwrap();
        run_batch(&mut free.state, &dir, None, |_| Ok(None), |item, _| Ok(SentItem { tx: format!("{:064x}", item.index + 1), fee: Value::Null, fee_paid: 1 })).unwrap();
        assert!(free.state.all_done());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stops_at_first_failure_and_resumes_after_restart() {
        let p = prog(11);
        let calls = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01" },
            { "program_id": p, "accounts": [], "instruction_hex": "02" },
            { "program_id": p, "accounts": [], "instruction_hex": "03" },
        ])
        .to_string();
        let mut validated = batch_request("demo", &calls, "Three calls", None, None, None, None, 100, |_| None).unwrap();
        let dir = temp_dir("fail-resume");

        // Fail on item #2 (index 1): item #3 must be skipped and never sent.
        let mut sent_indices = Vec::new();
        let err = run_batch(
            &mut validated.state,
            &dir,
            None,
            |_| Ok(None),
            |item, _| {
                sent_indices.push(item.index);
                if item.index == 1 {
                    return Err("sequencer refused call 2".to_owned());
                }
                Ok(SentItem { tx: format!("{:064x}", item.index + 1), fee: Value::Null, fee_paid: 500 })
            },
        )
        .unwrap_err();
        assert_eq!(err, "sequencer refused call 2");
        assert_eq!(sent_indices, vec![0, 1]);
        assert_eq!(validated.state.items[0].state, "done");
        assert_eq!(validated.state.items[1].state, "failed");
        assert_eq!(validated.state.items[2].state, "skipped");

        // Simulate restart mid-batch: reload persisted state where item 0 is done, items 1 & 2 pending.
        let mut reloaded = BatchState::load(&dir, &validated.state.request_id).unwrap();
        reloaded.items[1].state = "pending".to_owned();
        reloaded.items[1].error = None;
        reloaded.items[2].state = "pending".to_owned();
        reloaded.stopped_at = None;
        reloaded.finished = None;
        reloaded.save(&dir).unwrap();

        let mut resumed = BatchState::load(&dir, &validated.state.request_id).unwrap();
        let mut resumed_indices = Vec::new();
        run_batch(
            &mut resumed,
            &dir,
            None,
            |_| Ok(None),
            |item, _| {
                resumed_indices.push(item.index);
                Ok(SentItem { tx: format!("{:064x}", item.index + 10), fee: Value::Null, fee_paid: 500 })
            },
        )
        .unwrap();
        // Item 0 was already done, so only items 1 and 2 were sent after restart!
        assert_eq!(resumed_indices, vec![1, 2]);
        assert!(resumed.all_done());
        assert_eq!(resumed.items[0].tx.as_deref(), Some(&format!("{:064x}", 1)[..]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_call_cut_off_while_it_was_sent_is_looked_up_even_past_the_time_limit() {
        let p = prog(14);
        let calls = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01" },
            { "program_id": p, "accounts": [], "instruction_hex": "02" },
        ])
        .to_string();
        let mut state = batch_request("demo", &calls, "Two calls", None, None, None, None, 100, |_| None).unwrap().state;
        let dir = temp_dir("cut-off");
        state.items[0].state = "sending".to_owned();
        state.stop_at = Some(1);
        let mut seen = Vec::new();
        let err = run_batch(&mut state, &dir, None, |_| Ok(None), |item, _| {
            seen.push((item.index, item.state.clone()));
            Ok(SentItem { tx: format!("{:064x}", 7), fee: Value::Null, fee_paid: 0 })
        })
        .unwrap_err();
        assert_eq!((seen, err.as_str()), (vec![(0, "sending".to_owned())], TIME_STOP), "looked up, and nothing new sent");
        assert_eq!((state.items[0].state.as_str(), state.items[1].state.as_str()), ("done", "skipped"));
        let (file, hash) = (sent_file(&dir, "r1", Some(0)), "ab".repeat(32));
        for (text, note) in [
            (hash.clone(), None),
            (format!("{hash}\n"), Some(SentNote::Sent(hash.clone()))),
            (format!("trying {hash}\n"), Some(SentNote::Trying(hash.clone()))),
            ("none\n".to_owned(), Some(SentNote::NotSent)),
            ("trying \n".to_owned(), None),
        ] {
            fs::write(&file, &text).unwrap();
            assert_eq!(sent_note(&file), note, "{text:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_view_tracks_running_paused_failed_and_done() {
        let p = prog(12);
        let calls = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01", "label": "Piece 1" },
            { "program_id": p, "accounts": [], "instruction_hex": "02", "label": "Piece 2" },
            { "program_id": p, "accounts": [], "instruction_hex": "03", "label": "Manifest" },
        ])
        .to_string();
        let mut validated = batch_request("demo", &calls, "Upload", None, None, None, None, 100, |_| None).unwrap();

        let pv0 = validated.state.progress_view();
        assert_eq!(pv0["count"], 3);
        assert_eq!(pv0["completed"], 0);
        assert_eq!(pv0["current"], 0);
        assert_eq!(pv0["paused"], false);
        assert_eq!(pv0["progress"], "Sending 1 of 3 (0 done)…");

        validated.state.items[0].state = "done".to_owned();
        validated.state.items[0].tx = Some("aa".repeat(32));
        validated.state.items[1].state = "sending".to_owned();
        validated.state.paused = true;
        validated.state.fee_spent = 12_345;
        let pv1 = validated.state.progress_view();
        assert_eq!(pv1["completed"], 1);
        assert_eq!(pv1["current"], 1);
        assert_eq!(pv1["paused"], true);
        assert_eq!(pv1["fee_spent"], "12345");
        assert_eq!(pv1["progress"], format!("{PAUSED_FOR_SEND} (1 of 3 done)"));
        assert_eq!(pv1["items"][0]["label"], "Piece 1");
        assert_eq!(pv1["items"][0]["tx"], "aa".repeat(32));

        validated.state.paused = false;
        validated.state.items[1].state = "failed".to_owned();
        validated.state.items[1].error = Some("gas too low".to_owned());
        validated.state.items[2].state = "skipped".to_owned();
        validated.state.stopped_at = Some(1);
        let pv2 = validated.state.progress_view();
        assert_eq!(pv2["current"], Value::Null);
        assert_eq!(pv2["progress"], "Stopped at call 2 of 3 (1 done)");

        validated.state.stopped_at = None;
        validated.state.items[1].state = "done".to_owned();
        validated.state.items[1].error = None;
        validated.state.items[2].state = "done".to_owned();
        let pv3 = validated.state.progress_view();
        assert_eq!(pv3["completed"], 3);
        assert_eq!(pv3["current"], Value::Null);
        assert_eq!(pv3["progress"], "Done: 3 transactions confirmed");
    }

    #[test]
    fn tx_refs_refused_on_signer_lez_overlapping_or_out_of_bounds_and_scrub_keeps_progress() {
        let p = prog(13);
        // Overlapping tx_refs refused.
        let overlap = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01" },
            {
                "program_id": p,
                "accounts": [],
                "instruction_hex": "00".repeat(48),
                "tx_refs": [{"offset": 0, "from_item": 0}, {"offset": 16, "from_item": 0}]
            }
        ])
        .to_string();
        assert!(batch_request("demo", &overlap, "overlap", None, None, None, None, 100, |_| None).unwrap_err().contains("overlap"));

        // Out-of-bounds tx_ref refused.
        let oob = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01" },
            {
                "program_id": p,
                "accounts": [],
                "instruction_hex": "00".repeat(31),
                "tx_refs": [{"offset": 0, "from_item": 0}]
            }
        ])
        .to_string();
        assert!(batch_request("demo", &oob, "oob", None, None, None, None, 100, |_| None).unwrap_err().contains("exceeds instruction length"));

        // tx_refs on a call touching signer's native balance is refused.
        let touches_lez = json!([
            { "program_id": p, "accounts": [], "instruction_hex": "01" },
            {
                "program_id": p,
                "accounts": [{ "account": "signer", "balance": true }],
                "instruction_hex": "00".repeat(40),
                "tx_refs": [{"offset": 0, "from_item": 0}]
            }
        ])
        .to_string();
        assert!(batch_request("demo", &touches_lez, "lez", None, None, None, None, 100, |_| None).unwrap_err().contains("tx_refs is not allowed"));

        // Conflicting preferred signers across items are refused.
        let a1 = format!("Public/{}", prog(21));
        let a2 = format!("Public/{}", prog(22));
        let conflict = json!([
            { "program_id": p, "accounts": [{ "account": "signer", "balance": true, "prefer": a1 }], "instruction_hex": "01" },
            { "program_id": p, "accounts": [{ "account": "signer", "balance": true, "prefer": a2 }], "instruction_hex": "02" },
        ])
        .to_string();
        let e = batch_request("demo", &conflict, "conflict", None, None, None, None, 100, |_| None).unwrap_err();
        assert!(e.contains("at most one signer"), "{e}");

        // scrub_instructions clears raw instruction hex while keeping tx/state.
        let good = json!([{ "program_id": p, "accounts": [], "instruction_hex": "deadbeef" }]).to_string();
        let mut validated = batch_request("demo", &good, "scrub", None, None, None, None, 100, |_| None).unwrap();
        validated.state.items[0].state = "done".to_owned();
        validated.state.items[0].tx = Some("ff".repeat(32));
        let dir = temp_dir("scrub");
        validated.state.save(&dir).unwrap();
        BatchState::scrub_instructions(&dir, &validated.state.request_id);
        let reloaded = BatchState::load(&dir, &validated.state.request_id).unwrap();
        assert!(reloaded.items[0].instruction.is_empty());
        assert_eq!(reloaded.items[0].state, "done");
        assert_eq!(reloaded.items[0].tx.as_deref(), Some(&"ff".repeat(32)[..]));
        let _ = fs::remove_dir_all(&dir);
    }
}
