//! The wallet that signs a name's public changes: the one the `names` CLI keeps.
//! The module holds no keys and can't run the registry, so it hands the CLI what
//! it built, and the CLI tries it, sizes its gas, signs it and confirms it applied.
//!
//! This used to be the LEZ wallet module (`lez_core`). That one takes only account
//! IDs, so on LEZ 0.4 it can't give the seed that lets a transaction create a
//! registry account: a commitment or a registration sent through it would be
//! refused and still charged. See `docs/lez-0.4-port.md`.

use crate::changes::{Change, Mention};
use crate::cli::{self, Setup};
use crate::registry::{self, AccountId};
use serde_json::{json, Value};
use std::time::Duration;

/// Asking for the accounts or keys reads the wallet's file and nothing else.
const LOOK: Duration = Duration::from_secs(20);
/// One block, and the run that tries the change first. On LEZ v0.4.1 sequencers take turns
/// and a slow block can take 3-4 minutes, so give `names module send` 300 s; if it still
/// times out after printing `submitted <hash>`, the caller keeps the hash and polls the chain.
const SEND: Duration = Duration::from_secs(300);

/// What `names module send` produced once a transaction was submitted to the sequencer.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub tx: String,
    /// True when the CLI confirmed the transaction applied in a block; false when the CLI
    /// stopped waiting (or timed out) after printing `submitted <hash>` and the caller must
    /// read the chain back until it lands.
    pub confirmed: bool,
    pub fee: Value,
    /// The block in which the transaction applied, when the CLI reported it.
    pub block: Option<u64>,
}

/// The accounts in the wallet, each kind in the wallet's own order. A private
/// account's balance is known only to the wallet.
#[derive(Debug, Default)]
pub struct Held {
    pub public: Vec<AccountId>,
    pub private: Vec<(AccountId, u128)>,
    /// Each public account's initial signing key (`SigningKeyState`, 33 bytes), when the
    /// CLI tells them (none from an older one): what LEZ 0.4 needs to credit a bridge to it.
    /// Only a key that is the account's.
    pub keys: Vec<(AccountId, [u8; 33])>,
}

fn request(words: &[&str]) -> Vec<String> {
    std::iter::once("module").chain(words.iter().copied()).map(str::to_owned).collect()
}

/// The last line of what the CLI printed, which is its answer: the wallet prints
/// its own lines before it.
fn answer(output: &str) -> Result<Value, String> {
    serde_json::from_str(cli::last_line(output)).map_err(|_| "the names CLI gave no answer it could be read by".to_owned())
}

fn parse_held(answer: &Value) -> Held {
    let id = |value: &Value| value.as_str().and_then(|text| registry::parse_account(text).ok());
    let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default().to_vec();
    Held {
        public: list("public").iter().filter_map(id).collect(),
        private: list("private")
            .iter()
            .filter_map(|entry| {
                let balance = entry["balance"].as_str().and_then(|text| text.parse().ok()).unwrap_or(0);
                Some((id(&entry["account"])?, balance))
            })
            .collect(),
        keys: answer["keys"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(account, key)| Some((registry::parse_account(account).ok()?, crate::deposit::public_key_text(key.as_str()?)?)))
            .filter(|(account, key)| crate::deposit::key_account(key) == *account)
            .collect(),
    }
}

/// The public key of `account` when this wallet holds it (`Held::keys`): what LEZ 0.4
/// needs to credit a bridge to it. `None` for an account it doesn't hold, or when the CLI
/// is too old to tell keys.
pub fn public_key(setup: &Setup, account: &AccountId) -> Result<Option<[u8; 33]>, String> {
    held_key(&accounts(setup)?, account)
}

/// `public_key` from what the wallet holds: an account it holds without a key (an older
/// CLI) is said so, not taken for another's.
fn held_key(held: &Held, account: &AccountId) -> Result<Option<[u8; 33]>, String> {
    if let Some((_, key)) = held.keys.iter().find(|(held, _)| held == account) {
        return Ok(Some(*key));
    }
    if held.public.contains(account) {
        return Err(
            "Your names CLI is too old to give this account's public key, which LEZ needs to credit a bridge. Update the Names app, then try again. Nothing was sent."
                .to_owned(),
        );
    }
    Ok(None)
}

pub fn accounts(setup: &Setup) -> Result<Held, String> {
    setup.wallet_ready()?;
    match cli::run_text(setup, request(&["accounts"]), LOOK) {
        // A CLI too old for `module accounts` (the October testnet build) still lists
        // every account and its balance in `names balance`.
        Err(problem) if problem == cli::OLDER_CLI => {
            let mut held = Held::default();
            for row in &cli::run_accounts_any(setup)?.rows {
                let Some((private, id)) = row["account"].as_str().and_then(|text| crate::provider::account_ref(text).ok()) else { continue };
                if private {
                    held.private.push((id, row["balance"].as_str().and_then(|b| b.parse().ok()).unwrap_or(0)));
                } else {
                    held.public.push(id);
                }
            }
            Ok(held)
        }
        other => Ok(parse_held(&answer(&other?)?)),
    }
}

/// The keys others use to pay the private account `choice`: an account ID, or
/// `auto` for a new private account the CLI makes (and saves) for this call.
pub fn private_keys(setup: &Setup, choice: &str) -> Result<([u8; 32], Vec<u8>), String> {
    receiving_keys(setup, choice).map(|(_, npk, vpk)| (npk, vpk))
}

/// As [`private_keys`], with the account the keys belong to: for `auto`, the one
/// the CLI just made, which a registration remembers so a retry reuses it.
pub fn receiving_keys(setup: &Setup, choice: &str) -> Result<(AccountId, [u8; 32], Vec<u8>), String> {
    let keys = answer(&cli::run_text(setup, request(&["keys", "--", choice.trim()]), LOOK)?)?;
    fresh_for_auto(choice, &keys)?;
    let read = |field: &str| keys[field].as_str().and_then(|text| registry::unhex(text).ok());
    let npk = read("npk").and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
    let account = keys["account"].as_str().and_then(|text| registry::parse_account(text).ok());
    match (account, npk, read("vpk")) {
        (Some(account), Some(npk), Some(vpk)) => Ok((account, npk, vpk)),
        _ => Err("the names CLI did not give that account's receiving keys".to_owned()),
    }
}

/// Refuses an `auto` answer that doesn't say it made a new account: an older names CLI
/// gives the wallet's first private account to every name, which would link them.
fn fresh_for_auto(choice: &str, keys: &Value) -> Result<(), String> {
    if choice.trim() == "auto" && keys["fresh"].as_bool() != Some(true) {
        return Err("Your names CLI is too old to give each name its own receiving account. Update the Names app, then try again. Nothing was sent.".to_owned());
    }
    Ok(())
}

fn mention_json(mention: &Mention) -> Value {
    let mut obj = json!({
        "account": registry::account_text(&mention.account),
        "program": registry::account_text(&mention.program),
        "seed": mention.seed.as_ref().map(|seed| registry::hex(seed)),
        "signs": mention.signs,
    });
    if let Some(pda_program) = mention.pda_program.as_ref() {
        obj["pda_program"] = Value::from(registry::account_text(pda_program));
    }
    obj
}

fn change_json(change: &Change) -> Value {
    let mut out = json!({
        "message": registry::hex(&change.message),
        "spent": change.needs.to_string(),
        "mentions": change.mentions.iter().map(mention_json).collect::<Vec<_>>(),
    });
    if let Some(payer) = change.extra["fee_payer"].as_str().filter(|p| !p.trim().is_empty()) {
        out["fee_payer"] = json!(payer);
    }
    for key in ["sent_file", "window_ms"] {
        if !change.extra[key].is_null() {
            out[key] = change.extra[key].clone();
        }
    }
    out
}

/// The transaction's hash, from the line the CLI prints when it submits one.
fn submitted(output: &str) -> Option<&str> {
    output.lines().find_map(|line| line.trim().strip_prefix("submitted ")).map(str::trim).filter(|tx| !tx.is_empty())
}

/// Whether the CLI reported that the submitted transaction was included and reverted on chain.
fn reverted_in(err: &str, out: &str) -> bool {
    err.contains("reverted") || out.contains("reverted")
}

/// Whether the CLI gave up waiting for inclusion after submitting (not a revert or refusal).
fn inclusion_timed_out(err: &str, out: &str) -> bool {
    let combined_has = |needle: &str| err.contains(needle) || out.contains(needle);
    // 0.21.20 tools say "not seen yet, still checking" (and "still checking" when its block's
    // outcome couldn't be read); older ones "was not applied" for the same give-up.
    combined_has("not seen yet") || combined_has("still checking") || combined_has("was not applied") || combined_has("was not included") || combined_has("has not reached a block")
}

/// Turns a `names module send` [`cli::RunOutcome`] into [`Sent`] or a plain failure.
/// If the CLI printed `submitted <hash>` and then timed out (either via our own wait or its
/// own inclusion wait, without reporting a revert), return `Sent { confirmed: false }` so
/// callers keep the hash and read the chain back instead of reporting a landed send as failed.
fn interpret_send_outcome(outcome: cli::RunOutcome) -> Result<Sent, String> {
    let tx = submitted(&outcome.out).map(str::to_owned);
    let fee = cli::parse_fee(&outcome.out);
    let block = cli::landed_block(&outcome.out);
    // A reverted transaction is never confirmed or followed as pending, regardless of exit code.
    if reverted_in(&outcome.err, &outcome.out) {
        return Err(cli::failure(&outcome.err, &outcome.out));
    }
    if outcome.timed_out {
        if let Some(tx) = tx {
            return Ok(Sent { tx, confirmed: false, fee, block: None });
        }
        return Err(outcome
            .timeout_message
            .unwrap_or_else(|| format!("the names CLI took more than {} s and was stopped", SEND.as_secs())));
    }
    if outcome.code != Some(0) {
        if let Some(tx) = tx {
            if inclusion_timed_out(&outcome.err, &outcome.out) {
                return Ok(Sent { tx, confirmed: false, fee, block: None });
            }
        }
        let why = cli::failure(&outcome.err, &outcome.out);
        // "no answer": a registration then keeps its commitment and looks for it on the chain.
        return Err(if cli::reply_lost(&outcome.err) { format!("the sequencer gave no answer while this was sent, so it may have gone through ({why})") } else { why });
    }
    let tx = tx.ok_or_else(|| "the names CLI sent nothing".to_owned())?;
    Ok(Sent { tx, confirmed: true, fee, block })
}

/// Signs `change` with its signer, tries it, sends it and waits for its block.
/// Returns [`Sent`] (the transaction hash, whether confirmation finished, and any fee lines
/// the CLI printed, never guessed). A change that was refused or reverted is an error: on
/// LEZ 0.4 a failed transaction is charged, so it isn't one to repeat blindly.
pub fn send_with_fee(setup: &Setup, change: &Change) -> Result<Sent, String> {
    send_with_fee_within(setup, change, SEND, None)
}

/// How long an app's approved program call waits for its block once it is submitted, before the
/// approval answers (Names 0.21.2, round 8 C6). The module answers one call at a time, so the app
/// that asked couldn't hear "sending" until the block came (one to three minutes). After this the
/// call is `sent`, with its hash, and followed on the chain. Before it is submitted nothing is cut
/// short (the usual `SEND` limit holds).
pub const APP_CALL_WAIT: Duration = Duration::from_secs(5);

/// [`send_with_fee`] for an app's approved call: it answers [`APP_CALL_WAIT`] after the CLI has
/// submitted it (a call not yet in a block comes back `confirmed: false`). With `tokens` (a call
/// that reaches accounts of the network's token program, Names 0.21: the token program and
/// `[{account, most}]` from the trial run the sheet showed), the CLI runs the call again right
/// before it signs and sends nothing if a holding would lose more than `most`.
pub fn send_app_call(setup: &Setup, change: &Change, tokens: Option<(&AccountId, &Value)>) -> Result<Sent, String> {
    let outcome = cli::run_send_outcome(setup, request(&["send"]), &send_input(change, tokens).to_string(), SEND, APP_CALL_WAIT)?;
    interpret_send_outcome(outcome)
}

/// [`send_with_fee`] for one item of an approved `calls` batch: waits up to `SEND` for the
/// item to confirm in a block (each subsequent item needs the prior nonce and, if referenced
/// via `tx_refs`, the confirmed transaction hash), enforcing `tokens` limits when present.
pub fn send_batch_call(setup: &Setup, change: &Change, tokens: Option<(&AccountId, &Value)>) -> Result<Sent, String> {
    send_with_fee_within(setup, change, SEND, tokens)
}

/// What `names module send` reads: the change, and a token call's limits.
fn send_input(change: &Change, tokens: Option<(&AccountId, &Value)>) -> Value {
    let mut input = change_json(change);
    if let Some((program, limits)) = tokens {
        input["token_program"] = Value::from(registry::account_text(program));
        input["token_limits"] = limits.clone();
    }
    input
}

fn send_with_fee_within(setup: &Setup, change: &Change, patience: Duration, tokens: Option<(&AccountId, &Value)>) -> Result<Sent, String> {
    let outcome = cli::run_with_input_outcome(setup, request(&["send"]), &send_input(change, tokens).to_string(), patience)?;
    interpret_send_outcome(outcome)
}

/// Signs `change` with its signer, tries it, sends it and waits for its block.
/// Returns the transaction's hash.
#[allow(dead_code)]
pub fn send(setup: &Setup, change: &Change) -> Result<String, String> {
    send_with_fee(setup, change).map(|sent| sent.tx)
}

/// Dry-runs `change` via `names module estimate` without signing or sending anything.
/// Returns the CLI's JSON estimate (`{about, at_most, cycles, limit, spent, simulated, payer?, balance?, covered?, revert?}`).
///
/// With `token_program` (Names 0.21: the call reaches that program's accounts), the answer also
/// has `tokens`: every token holding the trial run changes, before and after (`provider::token_trial`
/// reads it). A CLI before 0.21 leaves it out, and the sheet then can't be approved.
pub fn estimate_public_call(setup: &Setup, change: &Change, token_program: Option<&AccountId>) -> Result<Value, String> {
    let mut input = change_json(change);
    if let Some(program) = token_program {
        input["token_program"] = Value::from(registry::account_text(program));
    }
    // A token call's trial also replays it and may read the token program's bytecode first.
    let patience = if token_program.is_some() { TOKEN_TRIAL } else { LOOK };
    let out = cli::run_with_input(setup, request(&["estimate"]), &input.to_string(), patience)?;
    answer(&out)
}

/// How long a token call's trial (`estimate` with its token changes) may take.
const TOKEN_TRIAL: Duration = Duration::from_secs(90);

#[cfg(test)]
mod tests {
    use super::*;

    /// The names tool's own words (1 January, a line cut during the send; nothing listening).
    #[test]
    fn a_send_whose_answer_was_lost_says_it_may_have_gone_through() {
        let end = |err: &str| -> String {
            interpret_send_outcome(cli::RunOutcome { code: Some(1), out: String::new(), err: err.to_owned(), timed_out: false, timeout_message: None }).err().expect("an error")
        };
        let lost = end("Error: Failed to get data from sequencer\n\nCaused by:\n    0: client error (SendRequest)\n    1: connection closed before message completed\n");
        assert!(lost.contains("gave no answer") && crate::commit_may_have_landed(&lost), "{lost}");
        for cause in ["Request timeout", "Request rejected `502`", "Request rejected `504`", "Operation timed out (os error 60)"] {
            let why = end(&format!("Error: the sequencer did not accept the transaction\n\nCaused by:\n    0: {cause}\n"));
            assert!(crate::commit_may_have_landed(&why), "{why}");
            let job = format!("Error: the sequencer did not accept the transfer\n\nCaused by:\n    0: {cause}\n");
            assert_eq!(cli::job_problem("pay_account", &job), cli::REPLY_LOST_LINE);
        }
        assert!(cli::job_problem("pay", "Error: the sequencer did not accept the transfer\n\nCaused by:\n    0: nonce 5 is already pending\n").starts_with("The payment didn't go through"));
        for unsent in [
            "Error: Failed to get data from sequencer\n\nCaused by:\n    0: client error (Connect)\n    1: tcp connect error\n    2: Connection refused (os error 61)\n",
            "Error: Public/A holds 5, less than 7. Nothing was sent.\n",
        ] {
            let why = end(unsent);
            assert!(!why.contains("no answer") && !crate::commit_may_have_landed(&why), "{why}");
        }
    }

    #[test]
    fn auto_needs_a_cli_that_says_it_made_a_new_account() {
        let fresh = json!({ "account": "x", "npk": "00", "vpk": "00", "fresh": true });
        let old = json!({ "account": "x", "npk": "00", "vpk": "00" });
        assert_eq!(fresh_for_auto("auto", &fresh), Ok(()));
        assert!(fresh_for_auto(" auto ", &old).expect_err("an old CLI").contains("too old"));
        assert!(fresh_for_auto("auto", &json!({ "fresh": false })).is_err());
        // A named account is the wallet's own choice: no flag needed.
        assert_eq!(fresh_for_auto("9xyz", &old), Ok(()));
    }

    #[test]
    fn the_cli_answer_is_read_from_its_last_line() {
        let held = parse_held(
            &answer(&format!(
                "reading the wallet\n{}\n",
                json!({ "public": [registry::account_text(&[1; 32])], "private": [{ "account": registry::account_text(&[2; 32]), "balance": "7" }] })
            ))
            .expect("an answer"),
        );
        assert_eq!(held.public, vec![[1; 32]]);
        assert_eq!(held.private, vec![([2; 32], 7)]);
        assert!(held.keys.is_empty(), "an older CLI tells no keys");
        assert!(answer("no json here").is_err());
    }

    /// A public account's key, as `module accounts` gives it, is kept only when it is that
    /// account's (what a bridge to it on LEZ 0.4 carries).
    #[test]
    fn a_public_accounts_key_is_kept_only_when_it_is_the_accounts() {
        let key = "00f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
        let mine = crate::deposit::key_account(&crate::deposit::public_key_text(key).unwrap());
        let held = parse_held(&json!({ "public": [registry::account_text(&mine), registry::account_text(&[3; 32])], "private": [],
            "keys": { registry::account_text(&mine): key, registry::account_text(&[3; 32]): key } }));
        assert_eq!(held.keys, vec![(mine, crate::deposit::public_key_text(key).unwrap())]);
        assert_eq!(held_key(&held, &mine).unwrap(), crate::deposit::public_key_text(key));
        // Held, but no key told (the key given was another account's): said, not guessed.
        assert!(held_key(&held, &[3; 32]).unwrap_err().contains("too old"));
        // Not held: no key, for the caller to refuse (`deposit::Refusal::NeedsKey`).
        assert_eq!(held_key(&held, &[4; 32]).unwrap(), None);
    }

    #[test]
    fn a_change_is_given_to_the_cli_with_its_evidence() {
        let change = Change {
            message: vec![0, 8],
            mentions: vec![
                Mention { account: [1; 32], program: [7; 32], seed: None, pda_program: None, signs: true },
                Mention { account: [2; 32], program: [7; 32], seed: Some([3; 32]), pda_program: None, signs: false },
                Mention { account: [4; 32], program: [9; 32], seed: Some([5; 32]), pda_program: Some([9; 32]), signs: false },
            ],
            signer: [1; 32],
            needs: 5,
            extra: Value::Null,
        };
        let sent = change_json(&change);
        assert_eq!(sent["message"], "0008");
        assert_eq!(sent["spent"], "5");
        assert_eq!(sent["mentions"][0]["seed"], Value::Null);
        assert_eq!(sent["mentions"][0]["signs"], true);
        assert!(sent["mentions"][0].get("pda_program").is_none());
        assert_eq!(sent["mentions"][1]["seed"], "03".repeat(32));
        assert_eq!(sent["mentions"][1]["program"], registry::account_text(&[7; 32]));
        assert_eq!(sent["mentions"][2]["pda_program"], registry::account_text(&[9; 32]));
    }

    #[test]
    fn the_hash_comes_from_the_submitted_line() {
        assert_eq!(submitted("reading\nsubmitted abc\napplied in block 4\n"), Some("abc"));
        assert_eq!(submitted("nothing"), None);
    }

    #[test]
    fn send_timeout_after_submitted_returns_unconfirmed_tx_instead_of_error() {
        let timed_out_with_tx = cli::RunOutcome {
            code: None,
            out: "fee: about 1000, at most 2000 (gas: 100 cycles, limit 150)\nsubmitted deadbeef\n".to_owned(),
            err: String::new(),
            timed_out: true,
            timeout_message: Some("the names CLI took more than 300 s and was stopped".to_owned()),
        };
        let sent = interpret_send_outcome(timed_out_with_tx).expect("keeps hash on timeout");
        assert_eq!(sent.tx, "deadbeef");
        assert!(!sent.confirmed);
        assert_eq!(sent.fee["about"], "1000");

        let timed_out_before_tx = cli::RunOutcome {
            code: None,
            out: "simulating\n".to_owned(),
            err: String::new(),
            timed_out: true,
            timeout_message: Some("the names CLI took more than 300 s and was stopped".to_owned()),
        };
        assert!(interpret_send_outcome(timed_out_before_tx).unwrap_err().contains("took more than 300 s"));

        let reverted = cli::RunOutcome {
            code: Some(1),
            out: "submitted deadbeef\n".to_owned(),
            err: "Error: deadbeef was included in block 9 but reverted: failed on chain\n".to_owned(),
            timed_out: false,
            timeout_message: None,
        };
        assert!(interpret_send_outcome(reverted).unwrap_err().contains("reverted"));

        let inclusion_timeout = cli::RunOutcome {
            code: Some(1),
            out: "submitted deadbeef\n".to_owned(),
            err: "Error: the transaction was not applied\nCaused by:\n    deadbeef was not included in a block\n".to_owned(),
            timed_out: false,
            timeout_message: None,
        };
        let sent = interpret_send_outcome(inclusion_timeout).expect("keeps hash on inclusion timeout");
        assert_eq!(sent.tx, "deadbeef");
        assert!(!sent.confirmed);

        // 0.21.20's words for the same give-up: kept and followed, never a failure.
        let not_seen = cli::RunOutcome {
            code: Some(1),
            out: "submitted deadbeef\n".to_owned(),
            err: "Error: not seen yet, still checking: deadbeef was sent and is in no block yet after 130 s. It may still land, so don't send it again; check it with `names receipt deadbeef`.\n".to_owned(),
            timed_out: false,
            timeout_message: None,
        };
        let sent = interpret_send_outcome(not_seen).expect("keeps hash when not seen yet");
        assert_eq!((sent.tx.as_str(), sent.confirmed), ("deadbeef", false));

        let confirmed = cli::RunOutcome {
            code: Some(0),
            out: "submitted cafebabe\napplied in block 12\nfee paid: 1234\n".to_owned(),
            err: String::new(),
            timed_out: false,
            timeout_message: None,
        };
        let sent = interpret_send_outcome(confirmed).expect("confirmed send");
        assert_eq!(sent.tx, "cafebabe");
        assert!(sent.confirmed);
        assert_eq!(sent.block, Some(12));
        assert_eq!(sent.fee["paid"], "1234");
        // Even if the CLI exited 0 or timed out, a reverted line is always an error.
        let reverted_exit0 = cli::RunOutcome {
            code: Some(0),
            out: "submitted deadbeef\ndeadbeef was included in block 16113 but reverted: its fee of 562032 was charged\n".to_owned(),
            err: String::new(),
            timed_out: false,
            timeout_message: None,
        };
        assert!(interpret_send_outcome(reverted_exit0).unwrap_err().contains("reverted"));
    }
}
