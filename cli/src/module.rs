//! What the Basecamp module asks of this wallet. The module builds a name's changes
//! itself but keeps no keys, and can't run the registry, so it sends what it built here:
//! this signs it, runs it first as every command does, and confirms it applied.
//!
//! The LEZ wallet module can't do this on 0.4: it takes only account IDs, so it can't
//! give the evidence a transaction that creates a registry account needs.

use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow, bail};
use clap::Subcommand;
use lee_core::{account::AccountId, program::PdaSeed};
use wallet::{
    AccountIdentity, AccountMention, WalletCore, WalletSequencerClient as _,
    config::WalletConfigOverrides,
    utils::{fetch_config_path, fetch_persistent_storage_path},
};

use crate::{
    Client, Defaults, NATIVE_TRANSFER_GAS_LIMIT, OLD_WALLET, fees, load_defaults, new_wallet_password, parse_account, parse_hex32,
    quietly, save_defaults, write_default_wallet_files,
};

/// The longest nickname an account takes.
const MAX_LABEL: usize = 40;

#[derive(Subcommand)]
pub enum Request {
    /// Print this wallet's accounts as JSON.
    Accounts,
    /// Print a private account's receiving keys as JSON; `auto` makes a new private
    /// account for them (saved, under the wallet's lock), so no two names share keys.
    Keys { account: String },
    /// Sign, try and send the change given as JSON on standard input.
    Send,
    /// Dry-run the public change given as JSON on standard input and print its fee estimate
    /// (`{about, at_most, cycles, limit, spent, simulated, payer?, balance?, covered?, revert?}`)
    /// without signing or sending anything.
    Estimate,
    /// Replace a wallet that no longer opens with one from the recovery phrase given on
    /// standard input. The old files stay beside it.
    Restore {
        /// How many public accounts to bring back. The recovery phrase only says how to
        /// derive them, and on a new chain nothing shows which were used.
        #[arg(long, default_value_t = 16)]
        accounts: u32,
    },
    /// Token requests (`holdings`, `pending`, `info`, `send`, `receive`); see `tokens.rs`.
    /// A token send can't go through `send`: that runs only the registry, and builds no
    /// pending credit for a private recipient.
    #[command(subcommand)]
    Token(crate::tokens::TokenRequest),
    /// NFT requests (`holdings`, `info`, `plan`); see `nft.rs`. Sends are `names nft …` jobs.
    #[command(subcommand)]
    Nft(crate::nft::NftRequest),
    /// Print every account of this wallet as JSON: `[{account, kind, label, balance,
    /// default, public_key}]`. `balance` is decimal text, read from the chain for a public
    /// account and as the wallet last synced it for a private one. `default` marks the
    /// account `names` pays and registers from when none is given. `public_key` (hex,
    /// public accounts only) is what a sender needs to pay an account the chain has not
    /// seen yet. `npk` (hex, private accounts only) is the nullifier public key a name's
    /// profile publishes to be paid there, so it tells which name an account receives for.
    /// `--no-public-balances` (0.21.18): no public balance is read (each is null), so the
    /// list sends no account id to the sequencer.
    AccountList {
        #[arg(long)]
        no_public_balances: bool,
    },
    /// Make a new `public` or `private` account, with an optional nickname; prints it as
    /// one `account-list` entry. Nothing is sent: a new account exists on the chain once
    /// it is paid (a private one) or first used (a public one).
    AccountNew {
        #[arg(value_parser = ["public", "private"])]
        kind: String,
        #[arg(long, default_value = "")]
        label: String,
    },
    /// Give one of this wallet's accounts (`Public/<id>` or `Private/<id>`) a nickname;
    /// an empty one clears it.
    AccountLabel {
        account: String,
        #[arg(default_value = "")]
        label: String,
    },
    /// Pay and register from `account` (`Public/<id>` or `Private/<id>`) from now on: it
    /// becomes the default of its kind. Names already held stay with the accounts that
    /// hold them, and payments to a name still go where the name points.
    AccountUse { account: String },
    /// The chain's fee market and what a native transfer costs at it, as JSON: `{height,
    /// base_fee_exec, base_fee_stor, public_transfer: {about, at_most}, private_transfer}`.
    Fee,
    /// The values an app asked for with `app_secret` (Wallet Provider SDK), from the JSON on
    /// standard input: `{app, account, scope, context, tag, first, count, scheme?}` (`scheme`: the
    /// one the module pinned for the account, which then always wins); prints `{account,
    /// values, scheme}` (`scheme`: `phrase` or `imported`). The Basecamp module checks the app and
    /// its grant first; see `app_secret.rs`.
    AppSecret,
    /// Import ONE public account by its signing key, from the JSON on standard input:
    /// `{private_key: <64 hex>, account?: "Public/<id>", label?}` (never on the command line, so
    /// never in `ps`). Refused when the key is for another account than `account`, or the wallet
    /// has it already. Prints the account as one `account-list` entry, with `imported: true`. The
    /// recovery phrase does NOT cover it. Errors never carry the key.
    AccountImport,
    /// Whether one of this wallet's accounts is imported, from `{account}` on standard input;
    /// prints `{account, scheme}`. Derives nothing: what a secret request says before approval.
    AccountScheme,
    /// A mini-app's privacy-preserving call (`propose_private_call`; `private_call.rs`).
    #[command(subcommand)]
    PrivateCall(CallRequest),
    /// A public call another account pays for: plan it, sign it as one of this wallet's
    /// accounts and give it back half signed (`public_call.rs`). `cosign` is the payer's side,
    /// for tests.
    #[command(subcommand)]
    PublicCall(PublicCallRequest),
    /// Where the name identifier ID (64 hex) sits relative to the locked-name list, as JSON
    /// (`length_proof_json`). Needs no wallet. The Basecamp module asks here instead of
    /// carrying the 61 MB list, and checks the proof against the root itself.
    LengthProof { id: String },
}

#[derive(Subcommand)]
pub enum PublicCallRequest {
    /// The call (JSON on standard input) built with the chain's nonces: its hash and what it holds.
    Plan,
    /// The call (JSON in `--input`, with `expect_hash`) signed as its account: the half-signed
    /// transaction, hex borsh, under `transaction`. Nothing is sent.
    Sign {
        #[arg(long)]
        input: PathBuf,
    },
    /// Adds this wallet's signature as the fee payer to a half-signed transaction (hex on
    /// standard input) and submits it.
    #[command(hide = true)]
    Cosign,
}

#[derive(Subcommand)]
pub enum CallRequest {
    /// Simulates the call given as JSON on standard input and prints `{"report": …}`: what it
    /// changes, worked out by the wallet (nothing is proven or sent).
    Plan,
    /// Plans the call in `--input` again, refuses unless its effects still have the digest
    /// the person approved (`expect_digest`), then proves and sends it.
    Send {
        #[arg(long)]
        input: PathBuf,
    },
}

/// A length proof as JSON: `{tier, kind: "member", index, path}` or `{tier, kind:
/// "non_member", left: {id, tier}, left_index, left_path, right: {id, tier}, right_path}`,
/// hashes in hex.
pub fn length_proof_json(proof: &names_core::LengthProof, tier: u8) -> serde_json::Value {
    let path = |p: &[[u8; 32]]| p.iter().map(hex::encode).collect::<Vec<_>>();
    match proof {
        names_core::LengthProof::Membership(m) => serde_json::json!({
            "tier": tier, "kind": "member", "index": m.index, "leaf_tier": m.tier, "path": path(&m.path),
        }),
        names_core::LengthProof::NonMembership(n) => serde_json::json!({
            "tier": tier, "kind": "non_member",
            "left": { "id": hex::encode(n.left.id), "tier": n.left.tier }, "left_index": n.left_index, "left_path": path(&n.left_path),
            "right": { "id": hex::encode(n.right.id), "tier": n.right.tier }, "right_path": path(&n.right_path),
        }),
    }
}

/// One actor a change reaches.
#[derive(serde::Deserialize)]
struct Mention {
    account: String,
    /// Whose state on `account` it is.
    program: String,
    /// A PDA's seed, the evidence that lets the transaction create it.
    seed: Option<String>,
    /// The program that owns the PDA when `seed` is set; defaults to the registry program.
    #[serde(default)]
    pda_program: Option<String>,
    signs: bool,
}

#[derive(serde::Deserialize)]
struct Change {
    /// `borsh(Message)`, in hex.
    message: String,
    /// What it moves out of the signer besides the fee.
    spent: String,
    /// The root actor, then every other actor it reaches.
    mentions: Vec<Mention>,
    /// Names 0.21: the network's token program the call reaches. `estimate` then reports every
    /// token holding the call changes (`tokens`, `public_effects.rs`).
    #[serde(default)]
    token_program: Option<String>,
    /// Names 0.21: the most each holding may lose (`[{account, most}]`, from the trial run the
    /// approval sheet showed); `send` runs the call again first and sends nothing past them.
    #[serde(default)]
    token_limits: Vec<TokenLimit>,
    /// Optional explicit public fee payer (e.g. `unwrap`, where the holding account signs for wLEZ
    /// and the main public account pays the transaction fee).
    #[serde(default)]
    fee_payer: Option<String>,
    /// Names 0.26.15: where `send` writes what became of its transaction ([`Note`]), for a module
    /// that was closed meanwhile.
    #[serde(default)]
    sent_file: Option<std::path::PathBuf>,
    /// Names 0.26.15: how long a registration's step is valid from the time it claims (the slower
    /// way has 10 minutes). Without it, the 1 minute of a public step.
    #[serde(default)]
    window_ms: Option<u64>,
}

/// The change's `sent_file`, and when its run began.
static SENT_FILE: std::sync::OnceLock<(std::path::PathBuf, std::time::SystemTime)> = std::sync::OnceLock::new();

/// How long a run whose Basecamp is gone may still send. The module says "may have gone through"
/// after 4 minutes without a note (`provider_batch::SENT_FILE_WAIT`): the person may then ask
/// again, so nothing may leave after that.
const SEND_WITHOUT_PARENT: std::time::Duration = std::time::Duration::from_secs(180);

/// What became of the change's transaction, as the module reads it after a restart.
pub(crate) enum Note<'a> {
    /// Signed, about to be handed to the sequencer.
    Trying(&'a str),
    /// The sequencer took it.
    Sent(&'a str),
    /// It was not sent, or the sequencer refused it.
    NotSent,
}

/// Writes `note` to the change's `sent_file`, if it named one, in one step.
pub(crate) fn note(note: &Note) -> std::io::Result<()> {
    let Some((file, _)) = SENT_FILE.get() else { return Ok(()) };
    let text = match note {
        Note::Trying(hash) => format!("trying {hash}\n"),
        Note::Sent(hash) => format!("{hash}\n"),
        Note::NotSent => "none\n".to_owned(),
    };
    let new = file.with_extension("sent-new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, file)
}

/// Whether this run's Basecamp is gone for so long that it must not send any more.
pub(crate) fn too_late_to_send() -> bool {
    SENT_FILE.get().is_some_and(|(_, began)| late(crate::parent::is_gone(), began.elapsed().ok()))
}

/// The same, by what it depends on. A clock set back counts as late.
fn late(gone: bool, age: Option<std::time::Duration>) -> bool {
    gone && age.is_none_or(|age| age > SEND_WITHOUT_PARENT)
}

/// One holding a call may take tokens from, and how many at most (base units, decimal text).
#[derive(serde::Deserialize)]
struct TokenLimit {
    account: String,
    most: String,
}

impl Change {
    /// The token program the change names, if any.
    fn token_program(&self) -> Result<Option<AccountId>> {
        self.token_program.as_deref().map(|text| parse_account(text.trim()).map_err(|error| anyhow!(error))).transpose()
    }

    /// Optional explicit public fee payer for this change.
    fn fee_payer(&self) -> Result<Option<AccountId>> {
        self.fee_payer
            .as_deref()
            .map(|text| text.trim().strip_prefix("Public/").unwrap_or(text.trim()))
            .filter(|text| !text.is_empty())
            .map(|text| parse_account(text).map_err(|error| anyhow!(error)))
            .transpose()
    }

    /// The token limits, read: `(account, most)`.
    fn token_limits(&self) -> Result<Vec<(String, u128)>> {
        self.token_limits
            .iter()
            .map(|limit| {
                let account = parse_account(limit.account.trim()).map_err(|error| anyhow!(error))?;
                let most = limit.most.trim().parse::<u128>().context("a token limit is a whole number")?;
                Ok((account.to_string(), most))
            })
            .collect()
    }
}

impl Client {
    pub async fn module(&mut self, request: Request) -> Result<()> {
        match request {
            Request::Accounts => self.module_accounts(),
            Request::Keys { account } => self.module_keys(&account),
            Request::Send => {
                let done = self.module_send().await;
                // Ended before anything was handed over: the module may say so for certain.
                if done.is_err() && SENT_FILE.get().is_some_and(|(file, _)| !file.exists()) {
                    let _ = note(&Note::NotSent);
                }
                done
            }
            Request::Estimate => self.module_estimate().await,
            Request::Restore { .. } | Request::LengthProof { .. } => unreachable!("handled before the wallet is opened"),
            Request::Token(_) => unreachable!("handled with the token program chosen, in main"),
            Request::Nft(_) => unreachable!("handled with the NFT program chosen, in main"),
            Request::AccountList { no_public_balances } => self.module_account_list(no_public_balances).await,
            Request::AccountNew { kind, label } => self.module_account_new(&kind, &label).await,
            Request::AccountLabel { account, label } => self.module_account_label(&account, &label),
            Request::AccountUse { account } => self.module_account_use(&account).await,
            Request::AppSecret => {
                let mut input = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).context("cannot read the request")?;
                let request: serde_json::Value = serde_json::from_slice(&input).context("not a request")?;
                self.app_secret(&request)
            }
            Request::AccountImport => {
                // Room up front, so growing the buffer never leaves an unzeroed copy of the key behind.
                let mut input = Vec::with_capacity(64 * 1024);
                let read = std::io::Read::read_to_end(&mut std::io::stdin(), &mut input);
                let done = match read {
                    Ok(_) => self.module_account_import(&input).await,
                    Err(_) => Err(anyhow!("cannot read the request")),
                };
                // The key's text goes as soon as it is read.
                input.iter_mut().for_each(|b| *b = 0);
                done
            }
            Request::AccountScheme => {
                let mut input = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).context("cannot read the request")?;
                let request: serde_json::Value = serde_json::from_slice(&input).context("not a request")?;
                self.account_scheme(&request)
            }
            Request::PrivateCall(CallRequest::Plan) => {
                let mut input = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).context("cannot read the call")?;
                let call: crate::private_call::CallInput = serde_json::from_slice(&input).context("not a call")?;
                self.private_call_plan(&call).await
            }
            Request::PrivateCall(CallRequest::Send { input }) => {
                let text = std::fs::read(&input).with_context(|| format!("cannot read {}", input.display()))?;
                let call: crate::private_call::CallInput = serde_json::from_slice(&text).context("not a call")?;
                self.private_call_send(&call).await
            }
            Request::PublicCall(PublicCallRequest::Plan) => {
                let mut input = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).context("cannot read the call")?;
                let call: crate::public_call::CallInput = serde_json::from_slice(&input).context("not a call")?;
                self.public_call_plan(&call).await
            }
            Request::PublicCall(PublicCallRequest::Sign { input }) => {
                let text = std::fs::read(&input).with_context(|| format!("cannot read {}", input.display()))?;
                let call: crate::public_call::CallInput = serde_json::from_slice(&text).context("not a call")?;
                self.public_call_sign(&call).await
            }
            Request::PublicCall(PublicCallRequest::Cosign) => {
                let mut input = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut input).context("cannot read the transaction")?;
                self.public_call_cosign(&input).await
            }
            Request::Fee => {
                let quote = self.wallet.client().get_fee_state().await?;
                let headroom = self.wallet.config().fee_headroom_blocks;
                println!("{}", fees::quote_json(&quote, headroom, NATIVE_TRANSFER_GAS_LIMIT));
                Ok(())
            }
        }
    }

    /// One of this wallet's accounts, written with its kind: `(private, id)`.
    fn owned(&self, text: &str) -> Result<(bool, AccountId)> {
        let private = if text.starts_with("Private/") {
            true
        } else if text.starts_with("Public/") {
            false
        } else {
            bail!("write the account as Public/<id> or Private/<id>");
        };
        let id = parse_account(text).map_err(|error| anyhow!(error))?;
        let key_chain = self.wallet.storage().key_chain();
        let held = if private {
            key_chain.private_account_ids().any(|(found, _)| found == id)
        } else {
            key_chain.public_account_ids().any(|(found, _)| found == id)
        };
        if !held {
            bail!("this wallet has no account {text}");
        }
        Ok((private, id))
    }

    /// `account` as an `account-list` entry.
    async fn account_entry(&self, private: bool, id: AccountId, defaults: &Defaults, read_public: bool) -> serde_json::Value {
        let account = format!("{}/{id}", if private { "Private" } else { "Public" });
        // A private account's nullifier public key is what a name's profile publishes to be
        // paid there, so the app can tell which name an account receives for. It is public.
        let npk = private
            .then(|| self.wallet.storage().key_chain().private_account(id).map(|found| hex::encode(found.key_chain.nullifier_public_key.0)))
            .flatten();
        let (balance, default, public_key) = if private {
            let balance = self.wallet.get_account_private(id).and_then(|found| found.data.native_balance().ok());
            (balance, defaults.private.as_deref() == Some(&id.to_string()), None)
        } else {
            let balance = if read_public { self.wallet.get_account_balance(id).await.ok() } else { None };
            let key = self
                .wallet
                .get_account_initial_key(id)
                .map(|key| key.to_string());
            (balance, defaults.public.as_deref() == Some(&id.to_string()), key)
        };
        let payment_address = public_key
            .as_deref()
            .and_then(|key| crate::pay_address::encode_from_key_hex(key, Some(id.value())).ok());
        serde_json::json!({
            "account": account,
            "kind": if private { "private" } else { "public" },
            "label": defaults.labels.get(&account),
            "balance": balance.map(|balance| balance.to_string()),
            "default": default,
            "public_key": public_key,
            "payment_address": payment_address,
            "npk": npk,
        })
    }

    async fn module_account_list(&self, no_public_balances: bool) -> Result<()> {
        let defaults = load_defaults();
        let key_chain = self.wallet.storage().key_chain();
        let accounts: Vec<(bool, AccountId)> = key_chain
            .public_account_ids()
            .map(|(id, _)| (false, id))
            .chain(key_chain.private_account_ids().map(|(id, _)| (true, id)))
            .collect();
        let mut list = Vec::new();
        for (private, id) in accounts {
            list.push(self.account_entry(private, id, &defaults, !no_public_balances).await);
        }
        println!("{}", serde_json::Value::Array(list));
        Ok(())
    }

    async fn module_account_new(&mut self, kind: &str, label: &str) -> Result<()> {
        let label = checked_label(label)?;
        let private = kind == "private";
        let id = crate::new_account_saved(&mut self.wallet, private)?;
        let mut defaults = load_defaults();
        let account = format!("{}/{id}", if private { "Private" } else { "Public" });
        if !label.is_empty() {
            defaults.labels.insert(account, label);
        }
        // A wallet with no default of this kind (one made outside `names setup`) takes it.
        let slot = if private { &mut defaults.private } else { &mut defaults.public };
        if slot.is_none() {
            *slot = Some(id.to_string());
        }
        save_defaults(&defaults)?;
        println!("{}", self.account_entry(private, id, &defaults, true).await);
        Ok(())
    }

    /// See [`Request::AccountImport`]. Every refusal is a fixed sentence: nothing of the input is
    /// ever printed.
    async fn module_account_import(&mut self, input: &[u8]) -> Result<()> {
        let mut request: serde_json::Value = serde_json::from_slice(input).map_err(|_| anyhow!("not an import request"))?;
        // The key's text is taken out of the parsed request and zeroed as soon as its 32 bytes are read.
        let mut key_text = match request.get_mut("private_key").map(serde_json::Value::take) {
            Some(serde_json::Value::String(text)) => text,
            _ => String::new(),
        };
        let mut key = [0u8; 32];
        let read = {
            let t = key_text.trim().trim_start_matches("0x");
            if t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
                key.iter_mut().enumerate().all(|(i, byte)| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).map(|v| *byte = v).is_ok())
            } else {
                false
            }
        };
        // SAFETY: zero bytes are valid UTF-8; the string is emptied right after.
        unsafe { key_text.as_bytes_mut() }.fill(0);
        key_text.clear();
        if !read {
            key.iter_mut().for_each(|b| *b = 0);
            bail!("that isn't a signing key: a public account's key is 64 hex digits");
        }
        // LEZ v0.4.1: a public account is named by its secret's initial key state.
        let private_key = lee::signature::PublicAccountSecret::new(key);
        key.iter_mut().for_each(|b| *b = 0);
        let id = lee::signature::public_account_id(&private_key);
        if let Some(asked) = request["account"].as_str().filter(|a| !a.trim().is_empty()) {
            let asked = parse_account(asked.trim()).map_err(|_| anyhow!("the account given isn't an account ID"))?;
            if asked != id {
                bail!("that key is for another account than the one given; nothing was imported");
            }
        }
        if self.wallet.get_account_initial_key(id).is_some() {
            bail!("this wallet has that account already; nothing was imported");
        }
        // A key this wallet's own recovery phrase makes (an account a smaller restore didn't make
        // yet): imported, its bridge values would follow the imported scheme until "New account"
        // reached it and turned them into the phrase scheme's. It is added the phrase's way instead.
        let key_chain = self.wallet.storage().key_chain();
        if crate::private_call::scheme_classify::phrase_gives(key_chain, false, id, None, crate::private_call::LOOK_AHEAD) {
            bail!("that key is an account of this wallet's own recovery phrase; add it with New account instead; nothing was imported");
        }
        let label = checked_label(request["label"].as_str().unwrap_or(""))?;
        self.wallet.storage_mut().key_chain_mut().add_imported_public_account(private_key);
        crate::save_wallet(&mut self.wallet)?;
        let mut defaults = load_defaults();
        if !label.is_empty() {
            defaults.labels.insert(format!("Public/{id}"), label);
            save_defaults(&defaults)?;
        }
        let mut entry = self.account_entry(false, id, &defaults, true).await;
        entry["imported"] = serde_json::Value::Bool(true);
        println!("{entry}");
        Ok(())
    }

    fn module_account_label(&self, account: &str, label: &str) -> Result<()> {
        let label = checked_label(label)?;
        let (private, id) = self.owned(account)?;
        let account = format!("{}/{id}", if private { "Private" } else { "Public" });
        let mut defaults = load_defaults();
        if label.is_empty() {
            defaults.labels.remove(&account);
        } else {
            defaults.labels.insert(account.clone(), label.clone());
        }
        save_defaults(&defaults)?;
        println!("{}", serde_json::json!({ "account": account, "label": (!label.is_empty()).then_some(label) }));
        Ok(())
    }

    async fn module_account_use(&self, account: &str) -> Result<()> {
        let (private, id) = self.owned(account)?;
        // One read-modify-write of names.json under the wallet's lock (0.21.16): a registration's
        // commit saves it too, now beside this.
        let lock = crate::defaults_lock()?;
        let mut defaults = load_defaults();
        if private {
            defaults.private = Some(id.to_string());
        } else {
            defaults.public = Some(id.to_string());
        }
        save_defaults(&defaults)?;
        drop(lock);
        println!("{}", self.account_entry(private, id, &defaults, true).await);
        Ok(())
    }

    fn module_accounts(&self) -> Result<()> {
        let key_chain = self.wallet.storage().key_chain();
        let public: Vec<String> = key_chain.public_account_ids().map(|(id, _)| id.to_string()).collect();
        // Each public account's public key, which LEZ 0.4 needs to credit a bridge to it.
        let keys: serde_json::Map<String, serde_json::Value> = key_chain
            .public_account_ids()
            .filter_map(|(id, _)| {
                let key = self.wallet.get_account_initial_key(id)?;
                Some((id.to_string(), serde_json::Value::from(key.to_string())))
            })
            .collect();
        let private: Vec<serde_json::Value> = key_chain
            .private_account_ids()
            .map(|(id, _)| {
                let balance = self.wallet.get_account_private(id).and_then(|found| found.data.native_balance().ok());
                serde_json::json!({ "account": id.to_string(), "balance": balance.unwrap_or(0).to_string() })
            })
            .collect();
        println!("{}", serde_json::json!({ "public": public, "private": private, "keys": keys }));
        Ok(())
    }

    fn module_keys(&mut self, account: &str) -> Result<()> {
        // `auto` is a new account each time, as `names register` and `receive-privately` make
        // theirs: names that share receiving keys are linked to each other, and the keys show
        // the wallet account they come from to anyone who resolves the names. The module
        // remembers the account it gets for a registration and passes its ID on a retry.
        let fresh = account == "auto";
        let account: AccountId = if fresh {
            self.new_receiving_keys()?.0
        } else {
            parse_account(account).map_err(|error| anyhow!(error))?
        };
        let keys = &self
            .wallet
            .storage()
            .key_chain()
            .private_account(account)
            .ok_or_else(|| anyhow!("this wallet has no private account {account}"))?
            .key_chain;
        println!(
            "{}",
            serde_json::json!({
                "account": account.to_string(),
                "npk": hex::encode(keys.nullifier_public_key.0),
                "vpk": hex::encode(keys.viewing_public_key.to_bytes()),
                // Marks an account made for this answer, so the module can tell this CLI from
                // an older one whose `auto` gave the wallet's first account to every name.
                "fresh": fresh,
            })
        );
        Ok(())
    }

    async fn module_send(&mut self) -> Result<()> {
        let mut input = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).context("cannot read the change")?;
        let change: Change = serde_json::from_slice(&input).context("not a change")?;
        if let Some(file) = change.sent_file.clone() {
            let _ = SENT_FILE.set((file, std::time::SystemTime::now()));
        }
        let mentions = change.mentions.iter().map(|mention| self.mention(mention)).collect::<Result<Vec<_>>>()?;
        // A send of this account that outlived its Basecamp is let finish first: both would
        // otherwise sign with the same number, and one would be refused.
        if let Some(signer) = mentions.first().filter(|mention| !mention.identity.is_private()) {
            self.sending = Some(crate::turn::submitting(&signer.identity.account_id().to_string())?);
        }
        let message = hex::decode(&change.message).context("the message is not hex")?;
        let spent = change.spent.parse().context("the amount spent is not a number")?;
        let programs = self.programs_for(&mentions).await?;
        let decoded = borsh::from_slice::<names_core::Message>(&message).ok();
        let is_public = !mentions.iter().any(|mention| mention.identity.is_private());
        if is_public {
            if let Some(names_core::Message::Instruction(
                names_core::Instruction::CommitPublic { now, .. }
                | names_core::Instruction::Register { now, .. },
            )) = &decoded
            {
                let chain_now = self.chain_now().await?;
                // Known limit (money-path review #5.2): on a 60 s chain one block landing between
                // the claim and here already makes this late; a sharper check needs the block
                // interval, which differs on local chains, so only a passed window is refused.
                let window = change.window_ms.unwrap_or(names_core::PUBLIC_TIME_WINDOW_MS);
                if chain_now >= now.saturating_add(window) {
                    bail!("the change's public validity window already passed before submission; nothing was sent");
                }
            }
        }
        // The module's change is any registry call (priced by its instruction), or another
        // program's call (fallback scales with message length when r0vm cannot simulate).
        let fallback_cycles = 65_590u64.max(10_000u64.saturating_add((message.len() as u64).saturating_mul(2)));
        let cycles = decoded
            .and_then(|message| match message {
                names_core::Message::Instruction(instruction) => Some(crate::call_cycles(&instruction)),
                _ => None,
            })
            .unwrap_or(fallback_cycles);
        // A v8 change to a name reaches its tied NFT (Register/Claim mint it, a transfer moves
        // it, a release burns it): `programs_for` adds the NFT program the mentions name, and an
        // unchecked send (no r0vm here) is priced for its run too.
        let nft = programs.len() > 1;
        let mut programs = programs;
        // A program call may read the network clock (Names 0.18, PROVIDER-SDK.md "Program
        // calls"): another program's account, never signed. The chain refuses any user
        // transaction that writes it, so the call only reads it. Trying the call first runs the
        // clock program too, so its bytecode is read from the chain like the call's own (a bare
        // build tries nothing, and sends the call with its measured cap as any other).
        if reads_clock(&change.mentions)? && crate::prover::can_run() {
            let clock = clock_core::clock_account_id();
            programs.push((clock, self.program_at(clock, "LOGOS_NAMES_CLOCK_ELF", "lez-clock", "the network clock").await?));
        }
        let cycles = cycles + if nft { crate::NFT_CYCLES } else { 0 };
        // Names 0.21: a call that reaches token accounts is run once more here, right before it is
        // signed, and sent only if no holding loses more than the approval sheet showed.
        let limits = change.token_limits()?;
        if !limits.is_empty() {
            let token = change.token_program()?.ok_or_else(|| anyhow!("token limits need the token program they are for; nothing was sent"))?;
            crate::prover::to_run()?;
            let found = self
                .public_token_changes(&mentions, &message, &programs, token)
                .await
                .map_err(|error| anyhow!("the wallet couldn't run this call again to check what it moves ({error:#}); nothing was sent"))?;
            crate::public_effects::check_token_limits(&found, &limits)?;
        }
        if let Some(payer) = change.fee_payer()? {
            self.submit_public_program_call_with_spent(mentions, message, programs, payer, spent, cycles)
                .await?;
            return Ok(());
        }
        self.transact(mentions, message, programs, spent, cycles).await
    }

    /// Dry-runs the public change given as JSON on standard input using the same `simulate` and
    /// `fees::public` calculation `module_send` + `check_payer` use, without signing or sending.
    async fn module_estimate(&mut self) -> Result<()> {
        let mut input = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut input).context("cannot read the change")?;
        let change: Change = serde_json::from_slice(&input).context("not a change")?;
        let mentions = change.mentions.iter().map(|mention| self.mention(mention)).collect::<Result<Vec<_>>>()?;
        let message = hex::decode(&change.message).context("the message is not hex")?;
        let spent = change.spent.parse().context("the amount spent is not a number")?;
        let mut programs = self.programs_for(&mentions).await?;
        let decoded = borsh::from_slice::<names_core::Message>(&message).ok();
        let fallback_cycles = 65_590u64.max(10_000u64.saturating_add((message.len() as u64).saturating_mul(2)));
        let cycles = decoded
            .and_then(|message| match message {
                names_core::Message::Instruction(instruction) => Some(crate::call_cycles(&instruction)),
                _ => None,
            })
            .unwrap_or(fallback_cycles);
        let nft = programs.len() > 1;
        if reads_clock(&change.mentions)? && crate::prover::can_run() {
            let clock = clock_core::clock_account_id();
            programs.push((clock, self.program_at(clock, "LOGOS_NAMES_CLOCK_ELF", "lez-clock", "the network clock").await?));
        }
        let cycles = cycles + if nft { crate::NFT_CYCLES } else { 0 };
        let token = change.token_program()?;
        let fee_payer = change.fee_payer()?;
        let mut estimate = self.estimate_public_with_payer(mentions.clone(), message.clone(), programs.clone(), spent, cycles, fee_payer).await?;
        // Names 0.21: what a call that reaches token accounts moves, for the approval sheet. Only
        // when the call was tried and didn't fail; without a trial the sheet can't be approved.
        if let Some(token) = token {
            if estimate["simulated"] == true && estimate.get("revert").is_none() {
                estimate["tokens"] = match self.public_token_changes(&mentions, &message, &programs, token).await {
                    Ok(found) => found,
                    Err(error) => serde_json::json!({ "token_program": token.to_string(), "error": format!("{error:#}") }),
                };
            }
        }
        println!("{estimate}");
        Ok(())
    }

    fn mention(&self, mention: &Mention) -> Result<AccountMention> {
        let account = parse_account(&mention.account).map_err(|error| anyhow!(error))?;
        let program = parse_account(&mention.program).map_err(|error| anyhow!(error))?;
        let identity = match &mention.seed {
            Some(seed) => {
                let seed = parse_hex32(seed).ok_or_else(|| anyhow!("a seed is 32 bytes of hex"))?;
                let pda_program = match &mention.pda_program {
                    Some(p) => parse_account(p).map_err(|error| anyhow!(error))?,
                    None => self.program,
                };
                AccountIdentity::PublicPda { program: pda_program, seed: PdaSeed::new(seed) }
            }
            None if mention.signs => self.signer(account),
            None => AccountIdentity::PublicNoSign(account),
        };
        Ok(identity.select_program_actor_state(program))
    }
}

/// Whether a change reads the network clock: the clock's own actor, `(CLOCK_PROGRAM_ACCOUNT_ID,
/// clock program)`. It must be just that: never signed, no seed. Any other mention of the clock
/// program or of its account is refused, so a call never signs for the clock or reaches it any
/// other way.
fn reads_clock(mentions: &[Mention]) -> Result<bool> {
    let (clock_account, clock_program) = (clock_core::CLOCK_PROGRAM_ACCOUNT_ID, clock_core::clock_account_id());
    let mut reads = false;
    for mention in mentions {
        let account = parse_account(&mention.account).map_err(|error| anyhow!(error))?;
        let program = parse_account(&mention.program).map_err(|error| anyhow!(error))?;
        if account != clock_account && program != clock_program {
            continue;
        }
        if account != clock_account || program != clock_program {
            bail!("a call reaches the network clock only as the clock's own account; nothing was sent");
        }
        if mention.signs || mention.seed.is_some() {
            bail!("a call only reads the network clock: it never signs for it; nothing was sent");
        }
        reads = true;
    }
    Ok(reads)
}

/// A nickname as given, trimmed: at most [`MAX_LABEL`] characters, none of them control
/// characters. Empty means none.
fn checked_label(label: &str) -> Result<String> {
    let label = label.trim();
    if label.chars().count() > MAX_LABEL {
        bail!("a nickname is at most {MAX_LABEL} characters");
    }
    if label.chars().any(char::is_control) {
        bail!("a nickname is one line of text");
    }
    Ok(label.to_owned())
}

/// `path` with `suffix` added, numbered if that is taken, so nothing is overwritten.
fn beside(path: &std::path::Path, suffix: &str) -> PathBuf {
    let named = |n: u32| {
        let number = if n == 0 { String::new() } else { format!(".{n}") };
        path.with_file_name(format!("{}{suffix}{number}", path.file_name().unwrap_or_default().to_string_lossy()))
    };
    (0..).map(named).find(|candidate| !candidate.exists()).expect("an unused name")
}

/// See [`Request::Restore`]. `names wallet restore-keys` doesn't do here: it keeps only
/// accounts it finds on the chain, and on a new chain that is none of them.
pub async fn restore(accounts: u32, overrides: Option<WalletConfigOverrides>) -> Result<()> {
    write_default_wallet_files()?;
    let config_path = fetch_config_path()?;
    let storage_path = fetch_persistent_storage_path()?;
    if storage_path.exists() {
        let password = crate::wallet_password(&storage_path)?;
        let rpc = crate::rpc::Rpc::for_wallet(&config_path, overrides.as_ref())?;
        match WalletCore::new_update_chain_with_client(config_path.clone(), storage_path.clone(), overrides.clone(), &password, rpc) {
            Ok(_) => bail!("this wallet opens, so there is nothing to restore"),
            Err(error) if error.chain().any(|cause| cause.is::<wallet::storage::WrongPassword>()) => {
                return Err(error);
            }
            Err(_) if wallet::storage::Storage::is_encrypted(&storage_path).unwrap_or(false) => {
                bail!("this wallet is encrypted and could not be unlocked; it was not moved aside");
            }
            Err(_) => {}
        }
    }
    let mnemonic = wallet::cli::read_mnemonic_from_stdin()?;
    let defaults_path = crate::defaults_path()?;
    let mut moved = Vec::new();
    for path in [&storage_path, &defaults_path] {
        if path.exists() {
            let kept = beside(path, ".lez-0.3");
            std::fs::rename(path, &kept).with_context(|| format!("cannot move {} aside", path.display()))?;
            moved.push(kept.display().to_string());
        }
    }
    let rpc = crate::rpc::Rpc::for_wallet(&config_path, overrides.as_ref())?;
    let (mut wallet, _) = WalletCore::new_init_storage_with_client(config_path, storage_path, overrides, &new_wallet_password(), rpc).context(OLD_WALLET)?;
    wallet.restore_storage(&mnemonic);
    let public: Vec<AccountId> = (0..accounts.max(1)).map(|_| wallet.create_new_account_public(None).0).collect();
    let private = wallet.create_new_account_private(None).0;
    wallet.start_at_chain_tip().await.ok();
    quietly(|| wallet.store_persistent_data())?;
    let first = public.first().expect("at least one");
    save_defaults(&Defaults { public: Some(first.to_string()), private: Some(private.to_string()), ..Defaults::default() })?;
    println!(
        "{}",
        serde_json::json!({
            "public": public.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "private": private.to_string(),
            "moved": moved,
        })
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names says "may have gone through" after 4 minutes, and the person may then ask again.
    #[test]
    fn nothing_is_sent_long_after_basecamp_is_gone() {
        let age = |seconds| Some(std::time::Duration::from_secs(seconds));
        assert!(!late(false, age(3600)), "Basecamp is there and keeps the time itself");
        assert!(!late(true, age(170)));
        assert!(late(true, age(181)) && late(true, None));
    }

    fn mention(account: AccountId, program: AccountId, seed: Option<&str>, signs: bool) -> Mention {
        Mention { account: account.to_string(), program: program.to_string(), seed: seed.map(str::to_owned), pda_program: None, signs }
    }

    /// Only the clock's own actor, unsigned and without a seed, is a read of the clock; anything
    /// else that names the clock's account or program is refused.
    #[test]
    fn a_call_reads_the_clock_only_as_its_own_unsigned_actor() {
        let (clock, program) = (clock_core::CLOCK_PROGRAM_ACCOUNT_ID, clock_core::clock_account_id());
        let other = AccountId::new([7; 32]);
        assert!(!reads_clock(&[mention(other, other, None, true)]).unwrap(), "no clock");
        assert!(reads_clock(&[mention(other, other, None, true), mention(clock, program, None, false)]).unwrap());
        assert!(reads_clock(&[mention(clock, program, None, true)]).unwrap_err().to_string().contains("never signs"));
        assert!(reads_clock(&[mention(clock, program, Some(&"11".repeat(32)), false)]).is_err());
        assert!(reads_clock(&[mention(other, program, None, false)]).unwrap_err().to_string().contains("clock's own account"));
        assert!(reads_clock(&[mention(clock, other, None, false)]).unwrap_err().to_string().contains("clock's own account"));
        let native = lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID;
        assert!(reads_clock(&[mention(clock, native, None, false)]).is_err(), "the clock account's LEZ balance");
    }
}
