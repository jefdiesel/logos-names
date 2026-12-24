//! Names Remote v1: the phones paired with this Basecamp, and what they may ask
//! (docs/remote/REMOTE-V1.md). No network here: frames come in as bytes and go out through
//! `take_out`, and everything of the wallet is reached through [`Desk`].
//!
//! A phone can do three things and nothing else: read the accounts it was given (`accounts`), ask
//! for a payment a person approves on this computer (`send`), and ask how its own request went
//! (`status`). A payment is saved here before it is queued, so the same request never queues twice.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::cli;
use crate::msg_crypto::{self, public_key_of};
use crate::registry;
use crate::remote_crypto as crypto;
use crate::text::clean_text;

type Key = [u8; 32];

/// The phones, their link keys and the requests' ledger: 0600, written whole, encrypted.
pub const STORE_FILE: &str = "wallet-remote.json";
/// `encrypt_blob`'s kind: a chat store can't be read as this one, nor this one as a chat store.
const STORE_KIND: &str = "remote";
/// What a phone's requests are filed under in the approval queue: a name no Basecamp app can have
/// (`provider::app_name` refuses the colon).
pub const APP_PREFIX: &str = "phone:";

pub const MAX_PHONES: usize = 5;
/// How long a QR code may be used, and a phone waits for the person's answer.
pub const OFFER_MS: u64 = 10 * 60 * 1000;
/// How long after the code left the screen a phone that scanned it in time may still arrive.
const OFFER_LATE_MS: u64 = 2 * 60 * 1000;
/// A request's `exp - iat` at most, and how far ahead of this computer's clock `iat` may be.
const WINDOW_MS: u64 = 15 * 60 * 1000;
const SKEW_MS: u64 = 2 * 60 * 1000;
/// How long a request's id is kept after its `exp`.
const KEEP_MS: u64 = 24 * 60 * 60 * 1000;
const HOUR_MS: u64 = 60 * 60 * 1000;
/// `send` and `accounts` together, and `status`, in an hour for each phone.
pub const MAX_ASKS_PER_HOUR: usize = 30;
pub const MAX_STATUS_PER_HOUR: usize = 60;
/// Answers to one phone in an hour, whatever it sends; beyond that, silence (and nothing is written).
pub const MAX_ANSWERS_PER_HOUR: usize = 120;
/// Refused `send`s kept for one phone: as many as it can be answered in an hour. With no room for
/// another the phone gets no answer, so it is never told of a refusal that isn't kept.
const MAX_REFUSALS: usize = MAX_ANSWERS_PER_HOUR;
/// How long after a refused `send`'s `exp` its id is kept.
const REFUSED_LATE_MS: u64 = 2 * 60 * 1000;
const MAX_ACCOUNTS: usize = 8;
const MAX_NAME: usize = 40;
/// Frames already read, so the network handing one over twice does nothing.
const MAX_SEEN: usize = 1000;

/// Whether `app` is a phone's identity: `phone:` and 16 lowercase hex.
pub fn is_phone(app: &str) -> bool {
    app.strip_prefix(APP_PREFIX).is_some_and(|id| id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// How a queued payment stands (`Desk::state`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stand {
    /// pending, running, done, rejected, failed, expired or unknown.
    pub state: &'static str,
    pub tx: Option<String>,
    pub error: Option<String>,
}

/// A payment a phone asks for, for the approval queue.
pub struct Payment<'a> {
    pub app: &'a str,
    pub phone_name: &'a str,
    /// The phone's request id: how the queued request is found again (`Desk::state`).
    pub id: &'a str,
    pub to: &'a str,
    pub amount: &'a str,
    /// Epoch ms after which nobody may approve it (the queue's own limit may be earlier).
    pub exp: u64,
}

/// The wallet, as far as a phone reaches it.
pub trait Desk {
    /// Whether the approval queue has room for another request of `app`.
    fn room(&mut self, app: &str) -> bool;
    /// `{network, accounts: [{account, label, balance}]}` for these accounts.
    fn accounts(&mut self, accounts: &[String]) -> Value;
    /// Files the payment for a person to approve; Err (one plain sentence) queued nothing.
    fn send(&mut self, payment: &Payment) -> Result<(), String>;
    /// The queued payment `id` of `app`, or None when the queue doesn't have it.
    fn state(&mut self, app: &str, id: &str) -> Option<Stand>;
    /// Rejects what `app` still waits on.
    fn reject_waiting(&mut self, app: &str);
}

struct Offer {
    secret: Key,
    /// When the QR leaves the screen; the secret is kept `OFFER_LATE_MS` longer.
    expires: u64,
}

struct Waiting {
    id: String,
    name: String,
    key: Key,
    /// The QR's secret: the same request may arrive again, sealed with it.
    secret: Key,
    link: Key,
    /// The computer's part of the code (`pair.check`).
    nonce: Key,
    code: String,
    expires: u64,
}

#[derive(Clone)]
struct Phone {
    key: Key,
    link: Key,
    name: String,
    paired: u64,
    last_seen: u64,
    read: bool,
    ask: bool,
    paused: bool,
    accounts: Vec<String>,
    /// The `at` of the last `perms` frame.
    perms_at: u64,
}

impl Phone {
    fn id(&self) -> String {
        registry::hex(&self.key[..8])
    }

    fn app(&self) -> String {
        format!("{APP_PREFIX}{}", self.id())
    }

    fn perms(&self) -> Value {
        json!({ "read": self.read, "ask": self.ask })
    }
}

/// One `send` a phone made.
#[derive(Clone)]
struct Entry {
    app: String,
    id: String,
    digest: String,
    exp: u64,
    made: u64,
    /// The state last answered; empty from when the id is saved until the payment is queued.
    state: String,
    tx: Option<String>,
    error: Option<String>,
    /// The `at` of the last answer: the next is always later.
    at: u64,
}

impl Entry {
    /// Whether it may still change: a payment sent and not seen may land for a while.
    fn open(&self, now: u64) -> bool {
        matches!(self.state.as_str(), "" | "pending" | "running") || self.state == "unknown" && self.tx.is_some() && self.made + KEEP_MS > now
    }
}

/// A `send` that was refused. Its frame can come again while its time lasts, when what refused it
/// (a pause, a limit) may be over: by then the phone has said that nothing was sent, so the id gets
/// the same refusal until `until`, across restarts. Kept apart from the payments' ledger, so neither
/// takes the other's room.
#[derive(Clone)]
struct Refusal {
    app: String,
    id: String,
    code: String,
    until: u64,
    /// The `at` of its last answer.
    at: u64,
}

/// An `accounts` or `status` request: nothing of it needs to outlive a restart.
struct Look {
    app: String,
    id: String,
    digest: String,
    status: bool,
    made: u64,
    at: u64,
}

#[derive(Default)]
pub struct Remote {
    dir: Option<PathBuf>,
    /// This device's messaging secret (kept by `msg::Messenger` too).
    me: Key,
    offer: Option<Offer>,
    waiting: Option<Waiting>,
    phones: Vec<Phone>,
    ledger: Vec<Entry>,
    refusals: Vec<Refusal>,
    looks: Vec<Look>,
    seen: VecDeque<Key>,
    /// Whom a frame was answered in the last hour, and when.
    answered: Vec<(Key, u64)>,
    out: Vec<(Key, Vec<u8>)>,
    /// The last save failed: what is on disk is older than this (`save_again`).
    unsaved: bool,
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `body` has exactly these fields.
fn only(body: &Value, fields: &[&str]) -> bool {
    body.as_object().is_some_and(|map| map.len() == fields.len() && fields.iter().all(|field| map.contains_key(*field)))
}

/// Whether `body` is a whole `pair.request`.
fn pair_request_ok(body: &Value) -> bool {
    only(body, &["v", "t", "id", "iat", "exp", "name"])
        && body["v"] == 1
        && body["t"] == "pair.request"
        && is_id(text_of(&body["id"]))
        && body["name"].is_string()
        // Its time is judged by this computer's own offer and clock (`lapse`), not by these.
        && body["iat"].is_u64()
        && body["exp"].is_u64()
}

/// Whether a request made at `iat` and good until `exp` may be taken now.
fn timely(iat: u64, exp: u64, now: u64) -> Result<(), &'static str> {
    if exp <= now {
        return Err("expired");
    }
    if iat > now.saturating_add(SKEW_MS) || exp < iat || exp - iat > WINDOW_MS {
        return Err("clock");
    }
    Ok(())
}

/// A body's digest: the same request sealed again has the same one, whatever its keys' order.
fn digest_of(body: &Value) -> String {
    registry::hex(&Sha256::digest(body.to_string().as_bytes()))
}

fn answer_ok(state: &str) -> bool {
    matches!(state, "pending" | "running" | "done")
}

/// What `options_json` of `remote_pair_answer` and `remote_set` may hold.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub read: Option<bool>,
    pub ask: Option<bool>,
    pub paused: Option<bool>,
    pub accounts: Option<Vec<String>>,
}

pub fn options(options_json: &str) -> Result<Options, String> {
    let text = if options_json.trim().is_empty() { "{}" } else { options_json.trim() };
    let value: Value = serde_json::from_str(text).map_err(|_| "the options must be a JSON object".to_owned())?;
    let fields: &Map<String, Value> = value.as_object().ok_or("the options must be a JSON object")?;
    let mut out = Options::default();
    for (key, value) in fields {
        let flag = || value.as_bool().map(Some).ok_or_else(|| format!("{key} is true or false"));
        match key.as_str() {
            "read" => out.read = flag()?,
            "ask" => out.ask = flag()?,
            "paused" => out.paused = flag()?,
            "accounts" => {
                let mut accounts = Vec::new();
                for account in value.as_array().ok_or("accounts is a list of public accounts")? {
                    let (private, id) = crate::provider::account_ref(text_of(account))?;
                    if private {
                        return Err("a phone sees public accounts only".to_owned());
                    }
                    let account = crate::provider::account_written(false, &id);
                    if !accounts.contains(&account) {
                        accounts.push(account);
                    }
                }
                if accounts.len() > MAX_ACCOUNTS {
                    return Err(format!("a phone can see at most {MAX_ACCOUNTS} accounts"));
                }
                out.accounts = Some(accounts);
            }
            _ => return Err(format!("unknown option {}", clean_text(key, 40))),
        }
    }
    Ok(out)
}

impl Remote {
    /// Whether phones were ever paired in `dir`: without the file (and with no QR shown) nothing
    /// here has anything to do.
    pub fn kept(dir: &Path) -> bool {
        dir.join(STORE_FILE).exists()
    }

    /// Reads the store in `dir` (once), for the messaging identity `me`. A file made for another
    /// identity is of no use to anyone (every link is with this key) and counts as none.
    pub fn load(&mut self, dir: &Path, me: &Key) -> Result<(), String> {
        if self.dir.as_deref() == Some(dir) && self.me == *me {
            return Ok(());
        }
        let raw = match std::fs::read_to_string(dir.join(STORE_FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            // Not read, so not known: working on as if empty could queue a payment twice.
            Err(_) => return Err("the list of paired phones can't be read".to_owned()),
        };
        let saved = serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|doc| msg_crypto::decrypt_blob(&msg_crypto::store_key(me), STORE_KIND, doc["blob"].as_str()?))
            .unwrap_or(Value::Null);
        *self = Self { dir: Some(dir.to_path_buf()), me: *me, ..Self::default() };
        let flag = |value: &Value| value.as_bool().unwrap_or(false);
        let number = |value: &Value| value.as_u64().unwrap_or(0);
        let kept = |value: &Value| value.as_str().map(str::to_owned);
        for phone in saved["phones"].as_array().into_iter().flatten() {
            let (Some(key), Some(link)) = (msg_crypto::parse_hex32(text_of(&phone["key"])), msg_crypto::parse_hex32(text_of(&phone["link"]))) else { continue };
            self.phones.push(Phone {
                key,
                link,
                name: clean_text(text_of(&phone["name"]), MAX_NAME),
                paired: number(&phone["paired"]),
                last_seen: number(&phone["last_seen"]),
                read: flag(&phone["read"]),
                ask: flag(&phone["ask"]),
                paused: flag(&phone["paused"]),
                accounts: phone["accounts"].as_array().into_iter().flatten().filter_map(kept).collect(),
                perms_at: number(&phone["perms_at"]),
            });
        }
        for entry in saved["ledger"].as_array().into_iter().flatten() {
            if !is_phone(text_of(&entry["app"])) || !is_id(text_of(&entry["id"])) {
                continue;
            }
            self.ledger.push(Entry {
                app: text_of(&entry["app"]).to_owned(),
                id: text_of(&entry["id"]).to_owned(),
                digest: text_of(&entry["digest"]).to_owned(),
                exp: number(&entry["exp"]),
                made: number(&entry["made"]),
                state: text_of(&entry["state"]).to_owned(),
                tx: kept(&entry["tx"]),
                error: kept(&entry["error"]),
                at: number(&entry["at"]),
            });
        }
        for refusal in saved["refusals"].as_array().into_iter().flatten() {
            if !is_phone(text_of(&refusal["app"])) || !is_id(text_of(&refusal["id"])) {
                continue;
            }
            self.refusals.push(Refusal {
                app: text_of(&refusal["app"]).to_owned(),
                id: text_of(&refusal["id"]).to_owned(),
                code: text_of(&refusal["code"]).to_owned(),
                until: number(&refusal["until"]),
                at: number(&refusal["at"]),
            });
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), String> {
        let saved = self.write();
        self.unsaved = saved.is_err();
        saved
    }

    /// Saves what the last save couldn't. Until it does, a restart would bring back what was on disk
    /// before: a phone disconnected since, for one.
    pub fn save_again(&mut self) {
        if self.unsaved {
            let _ = self.save();
        }
    }

    fn write(&self) -> Result<(), String> {
        let dir = self.dir.as_ref().ok_or("no folder to keep phones in")?;
        let phones: Vec<Value> = self
            .phones
            .iter()
            .map(|p| {
                json!({
                    "key": registry::hex(&p.key), "link": registry::hex(&p.link), "name": p.name, "paired": p.paired, "last_seen": p.last_seen,
                    "read": p.read, "ask": p.ask, "paused": p.paused, "accounts": p.accounts, "perms_at": p.perms_at,
                })
            })
            .collect();
        let ledger: Vec<Value> = self
            .ledger
            .iter()
            .map(|e| json!({ "app": e.app, "id": e.id, "digest": e.digest, "exp": e.exp, "made": e.made, "state": e.state, "tx": e.tx, "error": e.error, "at": e.at }))
            .collect();
        let refusals: Vec<Value> = self.refusals.iter().map(|r| json!({ "app": r.app, "id": r.id, "code": r.code, "until": r.until, "at": r.at })).collect();
        let blob = msg_crypto::encrypt_blob(&msg_crypto::store_key(&self.me), STORE_KIND, &json!({ "phones": phones, "ledger": ledger, "refusals": refusals }))?;
        cli::write_private(&dir.join(STORE_FILE), json!({ "version": 1, "blob": blob }).to_string().as_bytes()).map_err(|_| "couldn't save the list of paired phones".to_owned())
    }

    /// Whether anything may come from a phone, or is still owed to one.
    pub fn active(&self) -> bool {
        self.offer.is_some() || self.waiting.is_some() || !self.phones.is_empty() || !self.out.is_empty() || self.unsaved
    }

    /// Every key a frame for this computer can be sealed with now, or None before `load`. Only what
    /// opens with one of them is worth keeping (`Messenger::set_remote_keys`).
    pub fn keys(&self) -> Option<Vec<Key>> {
        self.dir.as_ref()?;
        let offer = self.offer.iter().map(|offer| offer.secret);
        let waiting = self.waiting.iter().flat_map(|waiting| [waiting.secret, waiting.link]);
        Some(offer.chain(waiting).chain(self.phones.iter().map(|phone| phone.link)).collect())
    }

    /// Whether a phone's payment may still change (the queue is then read again).
    pub fn has_open(&self, now: u64) -> bool {
        self.ledger.iter().any(|entry| entry.open(now))
    }

    pub fn paired(&self, app: &str) -> bool {
        self.phones.iter().any(|phone| phone.app() == app)
    }

    /// The sealed frames to send, with whom each is for.
    pub fn take_out(&mut self) -> Vec<(Key, Vec<u8>)> {
        std::mem::take(&mut self.out)
    }

    fn push(&mut self, to: Key, psk: &Key, body: &Value) {
        // Too long can't happen with what is sent here (at most 8 accounts, texts cut short).
        if let Ok(frame) = crypto::seal(&to, &self.me, psk, &body.to_string()) {
            self.out.push((to, frame));
        }
    }

    /// What the Names app shows (`remote_status`). Never a link key or the QR's secret.
    pub fn status(&mut self, messages_on: bool, now: u64) -> Value {
        self.lapse(now);
        let phones: Vec<Value> = self
            .phones
            .iter()
            .map(|p| {
                json!({
                    "id": p.id(), "name": p.name, "paired": p.paired, "last_seen": p.last_seen,
                    "read": p.read, "ask": p.ask, "paused": p.paused, "accounts": p.accounts,
                })
            })
            .collect();
        json!({
            "messages_on": messages_on,
            "offer": self.offer.as_ref().filter(|offer| offer.expires > now).map(|offer| json!({ "expires": offer.expires })),
            "waiting": self.waiting.as_ref().map(|w| json!({ "id": w.id, "name": w.name, "code": w.code })),
            "phones": phones,
        })
    }

    /// Drops an offer or a waiting phone whose time is over, and ids kept long enough.
    fn lapse(&mut self, now: u64) {
        if self.offer.as_ref().is_some_and(|offer| offer.expires + OFFER_LATE_MS <= now) {
            self.offer = None;
        }
        if self.waiting.as_ref().is_some_and(|waiting| waiting.expires <= now) {
            self.refuse_waiting();
        }
        self.ledger.retain(|entry| entry.exp.max(entry.made).saturating_add(KEEP_MS) > now);
        self.looks.retain(|look| look.made.saturating_add(HOUR_MS) > now);
        self.refusals.retain(|refusal| refusal.until > now);
    }

    fn refuse_waiting(&mut self) {
        if let Some(waiting) = self.waiting.take() {
            self.push(waiting.key, &waiting.link, &json!({ "v": 1, "t": "pair.refuse", "re": waiting.id }));
        }
    }

    /// A new one-time secret and its QR text; the one before stops working.
    pub fn pair_start(&mut self, now: u64) -> Result<Value, String> {
        self.refuse_waiting();
        let secret = registry::fresh_bytes::<32>()?;
        // The QR says whole seconds; both sides end at the same one.
        let seconds = (now + OFFER_MS) / 1000;
        self.offer = Some(Offer { secret, expires: seconds * 1000 });
        Ok(json!({ "qr": crypto::encode_offer(&public_key_of(&self.me), &secret, seconds), "expires": seconds * 1000 }))
    }

    /// The screen was closed: the QR stops working and a phone still waiting is refused.
    pub fn pair_cancel(&mut self) {
        self.offer = None;
        self.refuse_waiting();
    }

    /// The person's answer to the phone that scanned the QR.
    pub fn pair_answer(&mut self, id: &str, allow: bool, options: &Options, my_name: &str, now: u64, desk: &mut dyn Desk) -> Result<(), String> {
        self.lapse(now);
        let Some(waiting) = self.waiting.take_if(|waiting| waiting.id == id) else {
            return Err("that phone isn't waiting any more; show a new code and scan it again".to_owned());
        };
        if !allow {
            self.waiting = Some(waiting);
            self.refuse_waiting();
            return Ok(());
        }
        let (read, ask) = (options.read.unwrap_or(false), options.ask.unwrap_or(false));
        let accounts = if read { options.accounts.clone().unwrap_or_default() } else { Vec::new() };
        let others = self.phones.iter().filter(|phone| phone.key != waiting.key).count();
        let refused = if options.paused.is_some() {
            Some("a new phone can't be paused".to_owned())
        } else if read && accounts.is_empty() {
            Some("choose at least one account it may see".to_owned())
        } else if others >= MAX_PHONES {
            Some(format!("{MAX_PHONES} phones are connected already; disconnect one first"))
        } else if self.phones.iter().any(|phone| phone.key != waiting.key && phone.key[..8] == waiting.key[..8]) {
            Some("this phone can't be told apart from one already connected".to_owned())
        } else {
            None
        };
        if let Some(why) = refused {
            self.waiting = Some(waiting);
            return Err(why);
        }
        let phone = Phone {
            key: waiting.key,
            link: waiting.link,
            name: waiting.name.clone(),
            paired: now,
            last_seen: now,
            read,
            ask,
            paused: false,
            accounts,
            perms_at: now,
        };
        let before = self.phones.clone();
        self.phones.retain(|other| other.key != phone.key);
        self.phones.push(phone.clone());
        if let Err(why) = self.save() {
            self.phones = before;
            self.waiting = Some(waiting);
            return Err(why);
        }
        // Paired again: what it asked for under its old link waits on nobody.
        desk.reject_waiting(&phone.app());
        self.push(phone.key, &phone.link, &json!({ "v": 1, "t": "pair.accept", "re": waiting.id, "name": clean_text(my_name, MAX_NAME), "perms": phone.perms() }));
        self.refresh(now, desk);
        Ok(())
    }

    /// Changes what the phone `id` may do, or pauses it.
    pub fn set(&mut self, id: &str, options: &Options, now: u64, desk: &mut dyn Desk) -> Result<(), String> {
        let at = self.phones.iter().position(|phone| phone.id() == id).ok_or("that phone isn't connected")?;
        let before = self.phones[at].clone();
        let mut phone = before.clone();
        phone.read = options.read.unwrap_or(phone.read);
        phone.ask = options.ask.unwrap_or(phone.ask);
        phone.paused = options.paused.unwrap_or(phone.paused);
        if let Some(accounts) = &options.accounts {
            phone.accounts = accounts.clone();
        }
        if phone.read && phone.accounts.is_empty() {
            return Err("choose at least one account it may see".to_owned());
        }
        phone.perms_at = now.max(phone.perms_at + 1);
        self.phones[at] = phone.clone();
        if let Err(why) = self.save() {
            self.phones[at] = before;
            return Err(why);
        }
        if phone.paused && !before.paused || !phone.ask && before.ask {
            desk.reject_waiting(&phone.app());
        }
        self.push(phone.key, &phone.link, &json!({ "v": 1, "t": "perms", "at": phone.perms_at, "perms": phone.perms(), "paused": phone.paused }));
        self.refresh(now, desk);
        Ok(())
    }

    /// Disconnects the phone `id`, whether or not it ever hears of it.
    pub fn unpair(&mut self, id: &str, desk: &mut dyn Desk) -> Result<(), String> {
        let at = self.phones.iter().position(|phone| phone.id() == id).ok_or("that phone isn't connected")?;
        let phone = self.phones[at].clone();
        self.push(phone.key, &phone.link, &json!({ "v": 1, "t": "unpair" }));
        self.forget(at, desk)
    }

    fn forget(&mut self, at: usize, desk: &mut dyn Desk) -> Result<(), String> {
        let phone = self.phones.remove(at);
        // Its frames open with a link that is gone.
        self.refusals.retain(|refusal| refusal.app != phone.app());
        desk.reject_waiting(&phone.app());
        self.save().map_err(|_| "The phone is disconnected, but that couldn't be saved yet. Names keeps trying: leave it open.".to_owned())
    }

    /// One frame off the network. Anything not from a pinned phone, or for the QR shown now, does
    /// nothing and is answered by nothing.
    pub fn frame(&mut self, frame: &[u8], now: u64, desk: &mut dyn Desk) {
        self.lapse(now);
        if !crypto::looks_whole(frame) {
            return;
        }
        if let Some(offer) = &self.offer {
            if let Some(opened) = crypto::open(&self.me, &offer.secret, frame) {
                self.pair_request(&opened, now);
                return;
            }
        }
        // The same request again (its answer may have been lost): the same `pair.check` again. The
        // offer is used up, so a request from any other phone, or another request, does nothing.
        if let Some(waiting) = &self.waiting {
            if let Some(opened) = crypto::open(&self.me, &waiting.secret, frame) {
                if opened.from == waiting.key && pair_request_ok(&opened.body) && opened.body["id"] == waiting.id.as_str() {
                    self.pair_check(now);
                }
                return;
            }
        }
        // The phone gave up before it was answered here.
        if let Some(waiting) = &self.waiting {
            if let Some(opened) = crypto::open(&self.me, &waiting.link, frame).filter(|opened| opened.from == waiting.key) {
                if opened.body["v"] == 1 && opened.body["t"] == "unpair" && only(&opened.body, &["v", "t"]) {
                    self.waiting = None;
                }
                return;
            }
        }
        let found = self
            .phones
            .iter()
            .enumerate()
            .find_map(|(at, phone)| crypto::open(&self.me, &phone.link, frame).filter(|opened| opened.from == phone.key).map(|opened| (at, opened)));
        let Some((at, opened)) = found else { return };
        if self.seen.contains(&opened.id) {
            return;
        }
        // Over the hour's answers: nothing is read, saved or said. The frame isn't remembered either,
        // so the same one is good again once there is room.
        let answers = opened.body["v"] == 1 && opened.body["t"] == "req" && is_id(text_of(&opened.body["id"]));
        if answers && !self.may_answer(&opened.from, now) {
            return;
        }
        self.seen.push_back(opened.id);
        if self.seen.len() > MAX_SEEN {
            self.seen.pop_front();
        }
        let body = opened.body;
        if body["v"] != 1 {
            return;
        }
        // Shown as "last seen": written now and then, not for every frame.
        let stale = self.phones[at].last_seen + HOUR_MS < now;
        self.phones[at].last_seen = now;
        if stale {
            let _ = self.save();
        }
        match body["t"].as_str() {
            Some("unpair") if only(&body, &["v", "t"]) => {
                let _ = self.forget(at, desk);
            }
            Some("req") => self.request(at, &body, now, desk),
            _ => {}
        }
    }

    fn pair_request(&mut self, opened: &crypto::Opened, now: u64) {
        let body = &opened.body;
        if !pair_request_ok(body) {
            return;
        }
        // Made now, with the phone's key already fixed by this frame.
        let Ok(nonce) = registry::fresh_bytes::<32>() else { return };
        // The first good one uses the code up.
        let Some(offer) = self.offer.take() else { return };
        let computer = public_key_of(&self.me);
        let name = clean_text(text_of(&body["name"]), MAX_NAME);
        self.waiting = Some(Waiting {
            id: text_of(&body["id"]).to_owned(),
            name: if name.trim().is_empty() { "Phone".to_owned() } else { name },
            key: opened.from,
            secret: offer.secret,
            link: crypto::link_key(&offer.secret, &computer, &opened.from),
            nonce,
            code: crypto::pair_code(&offer.secret, &nonce, &computer, &opened.from),
            expires: now + OFFER_MS,
        });
        self.pair_check(now);
    }

    /// Sends the waiting phone what it needs to show the code.
    fn pair_check(&mut self, now: u64) {
        let Some((key, link, id, nonce)) = self.waiting.as_ref().map(|w| (w.key, w.link, w.id.clone(), w.nonce)) else { return };
        if self.may_answer(&key, now) {
            self.push(key, &link, &json!({ "v": 1, "t": "pair.check", "re": id, "nonce": registry::hex(&nonce) }));
        }
    }

    /// Counts an answer to `phone`, if this hour has room for one more.
    fn may_answer(&mut self, phone: &Key, now: u64) -> bool {
        self.answered.retain(|(_, at)| at.saturating_add(HOUR_MS) > now);
        if self.answered.iter().filter(|(key, _)| key == phone).count() >= MAX_ANSWERS_PER_HOUR {
            return false;
        }
        self.answered.push((*phone, now));
        true
    }

    /// `at` for an answer about `id`: now, and always after the last one.
    fn respond(&mut self, phone: &Phone, id: &str, at: u64, state: &str, value: Value, error: Option<&str>) {
        let mut body = json!({ "v": 1, "t": "res", "re": id, "at": at, "ok": answer_ok(state), "state": state });
        if !value.is_null() {
            body["value"] = value;
        }
        if let Some(error) = error {
            body["error"] = json!(error);
        }
        self.push(phone.key, &phone.link, &body);
    }

    /// Answers with the saved state of ledger entry `n`.
    fn respond_entry(&mut self, phone: &Phone, n: usize, now: u64) {
        let entry = &mut self.ledger[n];
        entry.at = now.max(entry.at + 1);
        let entry = entry.clone();
        // Saved first, so an answer after a restart is never earlier than this one.
        let _ = self.save();
        self.respond(phone, &entry.id, entry.at, state_said(&entry), tx_value(&entry), entry.error.as_deref());
    }

    /// Refuses request `body`. A `send`'s refusal is kept first ([`Refusal`]), and told only if it is
    /// on disk: a phone told nothing keeps the payment as unanswered.
    fn refuse(&mut self, phone: &Phone, body: &Value, at: u64, now: u64, code: &str) {
        let id = text_of(&body["id"]);
        // Without a time it is never a request that could be taken later.
        let until = body["exp"].as_u64().map_or(0, |exp| exp.saturating_add(REFUSED_LATE_MS));
        if body["op"] == "send" && until > now {
            let app = phone.app();
            if self.refusals.iter().filter(|refusal| refusal.app == app).count() >= MAX_REFUSALS {
                return;
            }
            self.refusals.push(Refusal { app, id: id.to_owned(), code: code.to_owned(), until, at });
            if self.save().is_err() {
                return;
            }
        }
        self.respond(phone, id, at, "refused", Value::Null, Some(code));
    }

    fn request(&mut self, at: usize, body: &Value, now: u64, desk: &mut dyn Desk) {
        let phone = self.phones[at].clone();
        let app = phone.app();
        // Without an id there is nothing to answer.
        let id = text_of(&body["id"]).to_owned();
        if !is_id(&id) {
            return;
        }
        let digest = digest_of(body);
        // Known already: the same body is answered with its state now, before anything that may have
        // changed since (time, pause, permission); another body under the same id is refused.
        let saved = self.ledger.iter().position(|entry| entry.app == app && entry.id == id);
        if let Some(n) = saved {
            if self.ledger[n].digest == digest {
                self.refresh(now, desk);
                self.respond_entry(&phone, n, now);
            } else {
                self.ledger[n].at = now.max(self.ledger[n].at + 1);
                let said = self.ledger[n].at;
                let _ = self.save();
                self.respond(&phone, &id, said, "refused", Value::Null, Some("bad_request"));
            }
            return;
        }
        self.refusals.retain(|refusal| refusal.until > now);
        if let Some(refusal) = self.refusals.iter_mut().find(|refusal| refusal.app == app && refusal.id == id) {
            refusal.at = now.max(refusal.at + 1);
            let refusal = refusal.clone();
            if self.save().is_ok() {
                self.respond(&phone, &id, refusal.at, "refused", Value::Null, Some(&refusal.code));
            }
            return;
        }
        let looked = self.looks.iter().position(|look| look.app == app && look.id == id);
        let when = looked.map_or(now, |n| now.max(self.looks[n].at + 1));
        if let Some(n) = looked {
            self.looks[n].at = when;
        }
        let checked = self.check(&phone, body, now).and_then(|ask| {
            if looked.is_some_and(|n| self.looks[n].digest != digest) {
                Err("bad_request")
            } else {
                Ok(ask)
            }
        });
        let ask = match checked {
            Ok(ask) => ask,
            Err(code) => return self.refuse(&phone, body, when, now, code),
        };
        if looked.is_none() && !self.room(&app, matches!(ask, Ask::Status(_)), now) {
            return self.refuse(&phone, body, when, now, "too_many");
        }
        let is_status = matches!(ask, Ask::Status(_));
        if looked.is_none() && !matches!(ask, Ask::Send { .. }) {
            self.looks.push(Look { app: app.clone(), id: id.clone(), digest: digest.clone(), status: is_status, made: now, at: when });
        }
        match ask {
            Ask::Accounts => {
                let value = desk.accounts(&phone.accounts);
                self.respond(&phone, &id, when, "done", value, None);
            }
            Ask::Status(of) => {
                self.refresh(now, desk);
                match self.ledger.iter().position(|entry| entry.app == app && entry.id == of) {
                    // Counts as an answer about the payment too: later than its last one.
                    Some(n) => {
                        self.ledger[n].at = when.max(self.ledger[n].at + 1);
                        let entry = self.ledger[n].clone();
                        let _ = self.save();
                        self.respond(&phone, &id, entry.at, state_said(&entry), tx_value(&entry), entry.error.as_deref());
                    }
                    None => self.respond(&phone, &id, when, "unknown", Value::Null, None),
                }
            }
            Ask::Send { to, amount, exp } => {
                if !desk.room(&app) {
                    return self.refuse(&phone, body, when, now, "too_many");
                }
                // The id is on disk before anything is queued: whatever happens next, this request
                // is never queued a second time.
                self.ledger.push(Entry { app: app.clone(), id: id.clone(), digest, exp, made: now, state: String::new(), tx: None, error: None, at: 0 });
                let n = self.ledger.len() - 1;
                if self.save().is_err() {
                    // Said, so it stays so: the same request again isn't queued either (`save_again`
                    // puts it on disk once that works).
                    let entry = &mut self.ledger[n];
                    entry.state = "failed".to_owned();
                    entry.error = Some("The computer couldn't save the request, so nothing was asked.".to_owned());
                    return self.respond_entry(&phone, n, now);
                }
                let queued = desk.send(&Payment { app: &app, phone_name: &phone.name, id: &id, to: &to, amount: &amount, exp });
                let entry = &mut self.ledger[n];
                match queued {
                    Ok(()) => entry.state = "pending".to_owned(),
                    Err(why) => {
                        entry.state = "failed".to_owned();
                        entry.error = Some(sentence(&why));
                    }
                }
                self.respond_entry(&phone, n, now);
            }
        }
    }

    /// The request's shape, time and permission, in that order.
    fn check(&self, phone: &Phone, body: &Value, now: u64) -> Result<Ask, &'static str> {
        let args = &body["args"];
        let (Some(iat), Some(exp), Some(op)) = (body["iat"].as_u64(), body["exp"].as_u64(), body["op"].as_str()) else { return Err("bad_request") };
        if !only(body, &["v", "t", "id", "iat", "exp", "op", "args"]) || !args.is_object() {
            return Err("bad_request");
        }
        // The whole list of what a phone can ask.
        let (ask, allowed) = match op {
            "accounts" if only(args, &[]) => (Ask::Accounts, phone.read),
            "status" if only(args, &["id"]) && is_id(text_of(&args["id"])) => (Ask::Status(text_of(&args["id"]).to_owned()), true),
            "send" if only(args, &["to", "amount", "asset"]) && args["asset"] == "LEZ" => {
                let (to, amount) = (text_of(&args["to"]), text_of(&args["amount"]));
                if to.is_empty() || to.len() > 256 || amount.is_empty() || amount.len() > 60 {
                    return Err("bad_request");
                }
                (Ask::Send { to: to.to_owned(), amount: amount.to_owned(), exp }, phone.ask)
            }
            _ => return Err("bad_request"),
        };
        timely(iat, exp, now)?;
        if phone.paused || !allowed {
            return Err("not_allowed");
        }
        Ok(ask)
    }

    /// Whether `app` may make another request this hour.
    fn room(&self, app: &str, status: bool, now: u64) -> bool {
        let looks = self.looks.iter().filter(|look| look.app == app && look.status == status).count();
        if status {
            return looks < MAX_STATUS_PER_HOUR;
        }
        looks + self.ledger.iter().filter(|entry| entry.app == app && entry.made.saturating_add(HOUR_MS) > now).count() < MAX_ASKS_PER_HOUR
    }

    /// Reads how the payments still open stand, and tells each phone what changed.
    pub fn refresh(&mut self, now: u64, desk: &mut dyn Desk) {
        for n in 0..self.ledger.len() {
            if !self.ledger[n].open(now) {
                continue;
            }
            let (app, id) = (self.ledger[n].app.clone(), self.ledger[n].id.clone());
            let entry = &mut self.ledger[n];
            match desk.state(&app, &id) {
                Some(stand) if stand.state == entry.state => continue,
                Some(stand) => {
                    entry.state = stand.state.to_owned();
                    entry.tx = stand.tx.or(entry.tx.take());
                    entry.error = stand.error.map(|why| sentence(&why));
                }
                // Saved and never queued (Names stopped in between), or gone from the queue.
                None if entry.state == "unknown" => continue,
                None => entry.state = "unknown".to_owned(),
            }
            match self.phones.iter().find(|phone| phone.app() == app).cloned() {
                Some(phone) => self.respond_entry(&phone, n, now),
                None => {
                    let _ = self.save();
                }
            }
        }
    }
}

enum Ask {
    Accounts,
    Status(String),
    Send { to: String, amount: String, exp: u64 },
}

/// An entry's state as a phone reads it. Saved but not known to be queued is never "failed".
fn state_said(entry: &Entry) -> &str {
    if entry.state.is_empty() {
        "unknown"
    } else {
        &entry.state
    }
}

fn tx_value(entry: &Entry) -> Value {
    match &entry.tx {
        Some(tx) if matches!(entry.state.as_str(), "done" | "unknown") => json!({ "tx": tx }),
        _ => Value::Null,
    }
}

/// `why` as one short plain sentence.
fn sentence(why: &str) -> String {
    let text = clean_text(why, 200);
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => {
            let mut out: String = first.to_uppercase().chain(chars).collect();
            if !out.ends_with(['.', '!', '?', '…']) {
                out.push('.');
            }
            out
        }
        None => "It didn't go through.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const NOW: u64 = 1_798_069_000_000;
    const ME: Key = [1; 32];
    const PHONE: Key = [2; 32];
    const ACCOUNT: &str = "Public/11111111111111111111111111111112";

    #[derive(Default)]
    struct Fake {
        queue: BTreeMap<(String, String), Stand>,
        sends: Vec<(String, String, String, String, u64)>,
        refuse: Option<String>,
        full: bool,
        /// Set to a store's folder: what was saved when `send` was called.
        saved_at_send: Option<(PathBuf, String)>,
        reads: usize,
    }

    impl Desk for Fake {
        fn room(&mut self, _: &str) -> bool {
            !self.full
        }
        fn accounts(&mut self, accounts: &[String]) -> Value {
            self.reads += 1;
            json!({ "network": "lez-0.4", "accounts": accounts.iter().map(|a| json!({ "account": a, "label": "", "balance": "5" })).collect::<Vec<_>>() })
        }
        fn send(&mut self, p: &Payment) -> Result<(), String> {
            if let Some((dir, seen)) = &mut self.saved_at_send {
                let mut saved = Remote::default();
                saved.load(dir, &ME).unwrap();
                *seen = saved.ledger.iter().map(|e| format!("{}:{}", e.id, e.state)).collect();
            }
            if let Some(why) = &self.refuse {
                return Err(why.clone());
            }
            self.sends.push((p.app.into(), p.id.into(), p.to.into(), p.amount.into(), p.exp));
            self.queue.insert((p.app.into(), p.id.into()), Stand { state: "pending", tx: None, error: None });
            Ok(())
        }
        fn state(&mut self, app: &str, id: &str) -> Option<Stand> {
            self.queue.get(&(app.to_owned(), id.to_owned())).cloned()
        }
        fn reject_waiting(&mut self, app: &str) {
            for ((of, _), stand) in &mut self.queue {
                if of == app && stand.state == "pending" {
                    stand.state = "rejected";
                }
            }
        }
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("names-remote-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fresh(tag: &str) -> (Remote, Fake, PathBuf) {
        let dir = folder(tag);
        let mut remote = Remote::default();
        remote.load(&dir, &ME).unwrap();
        (remote, Fake::default(), dir)
    }

    fn hex_id(n: u64) -> String {
        format!("{n:032x}")
    }

    /// The QR's secret, as a phone reads it.
    fn scan(qr: &str) -> Key {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        let raw = URL_SAFE_NO_PAD.decode(qr.strip_prefix(crypto::QR_PREFIX).unwrap()).unwrap();
        assert_eq!((raw.len(), &raw[..32]), (72, &public_key_of(&ME)[..]));
        raw[32..64].try_into().unwrap()
    }

    fn sealed(phone: &Key, psk: &Key, body: &Value) -> Vec<u8> {
        crypto::seal(&public_key_of(&ME), phone, psk, &body.to_string()).unwrap()
    }

    fn pair_body(name: &str, now: u64) -> Value {
        json!({ "v": 1, "t": "pair.request", "id": hex_id(99), "iat": now, "exp": now + OFFER_MS, "name": name })
    }

    /// The code `phone` shows: from the `pair.check` it got, never from the computer's own screen.
    fn code_heard(remote: &mut Remote, phone: &Key, secret: &Key, re: &str) -> String {
        let link = crypto::link_key(secret, &public_key_of(&ME), &public_key_of(phone));
        let check = one(heard(remote, phone, &link));
        let nonce = check["nonce"].as_str().unwrap_or_else(|| panic!("{check}"));
        assert_eq!(check, json!({ "v": 1, "t": "pair.check", "re": re, "nonce": nonce }));
        crypto::pair_code(secret, &msg_crypto::parse_hex32(nonce).unwrap(), &public_key_of(&ME), &public_key_of(phone))
    }

    /// Pairs `phone` and answers with its link.
    fn pair(remote: &mut Remote, desk: &mut Fake, phone: &Key, options: Options, now: u64) -> Key {
        let started = remote.pair_start(now).unwrap();
        let secret = scan(started["qr"].as_str().unwrap());
        remote.frame(&sealed(phone, &secret, &pair_body("Pixel 8", now)), now, desk);
        let link = crypto::link_key(&secret, &public_key_of(&ME), &public_key_of(phone));
        code_heard(remote, phone, &secret, &hex_id(99));
        remote.pair_answer(&hex_id(99), true, &options, "alice", now, desk).unwrap();
        let got = heard(remote, phone, &link);
        // First of all; what a phone paired again asked before may follow, with how it ended.
        assert_eq!(got.first().unwrap()["t"], "pair.accept", "{got:?}");
        link
    }

    fn all() -> Options {
        Options { read: Some(true), ask: Some(true), paused: None, accounts: Some(vec![ACCOUNT.to_owned()]) }
    }

    /// What `phone` can read of what was sent.
    fn heard(remote: &mut Remote, phone: &Key, link: &Key) -> Vec<Value> {
        remote.take_out().iter().filter(|(to, _)| *to == public_key_of(phone)).filter_map(|(_, frame)| crypto::open(phone, link, frame)).map(|o| o.body).collect()
    }

    fn send_body(n: u64, now: u64) -> Value {
        json!({ "v": 1, "t": "req", "id": hex_id(n), "iat": now, "exp": now + 600_000, "op": "send", "args": { "to": "bob", "amount": "1000", "asset": "LEZ" } })
    }

    fn op_body(n: u64, now: u64, op: &str, args: Value) -> Value {
        json!({ "v": 1, "t": "req", "id": hex_id(n), "iat": now, "exp": now + 600_000, "op": op, "args": args })
    }

    /// Sends `body` and answers with what the phone hears.
    fn ask(remote: &mut Remote, desk: &mut Fake, link: &Key, body: &Value, now: u64) -> Vec<Value> {
        remote.frame(&sealed(&PHONE, link, body), now, desk);
        heard(remote, &PHONE, link)
    }

    fn one(got: Vec<Value>) -> Value {
        assert_eq!(got.len(), 1, "{got:?}");
        got.into_iter().next().unwrap()
    }

    #[test]
    fn remote_pairing_shows_the_phone_and_the_code_and_asks_with_both_choices_off() {
        let (mut remote, mut desk, dir) = fresh("pair");
        let started = remote.pair_start(NOW).unwrap();
        assert_eq!(started["expires"], NOW + OFFER_MS);
        let secret = scan(started["qr"].as_str().unwrap());
        assert_eq!(remote.status(true, NOW)["offer"]["expires"], NOW + OFFER_MS);
        remote.frame(&sealed(&PHONE, &secret, &pair_body("Pixel\u{202E} 8\n", NOW)), NOW, &mut desk);
        let shown = remote.status(true, NOW);
        let phone_pub = public_key_of(&PHONE);
        assert_eq!(shown["waiting"], json!({ "id": hex_id(99), "name": "Pixel 8", "code": code_heard(&mut remote, &PHONE, &secret, &hex_id(99)) }));
        assert!(shown["offer"].is_null() && shown["phones"].as_array().unwrap().is_empty(), "{shown}");
        assert!(!Remote::kept(&dir), "nothing is kept before the person allows it");
        remote.pair_answer(&hex_id(99), true, &options("{}").unwrap(), "alice", NOW, &mut desk).unwrap();
        let link = crypto::link_key(&secret, &public_key_of(&ME), &phone_pub);
        assert_eq!(heard(&mut remote, &PHONE, &link), [json!({ "v": 1, "t": "pair.accept", "re": hex_id(99), "name": "alice", "perms": { "read": false, "ask": false } })]);
        let shown = remote.status(true, NOW);
        assert_eq!(shown["phones"][0]["id"], registry::hex(&phone_pub[..8]));
        // Neither the secret nor the link is in the status or, readable, on disk.
        let on_disk = std::fs::read_to_string(dir.join(STORE_FILE)).unwrap();
        for hidden in [registry::hex(&link), registry::hex(&secret), "Pixel".to_owned()] {
            assert!(!on_disk.contains(&hidden) && !shown.to_string().replace("Pixel 8", "").contains(&hidden));
        }
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join(STORE_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        // Kept across a restart, for this identity only.
        let mut again = Remote::default();
        again.load(&dir, &ME).unwrap();
        assert_eq!(again.status(true, NOW)["phones"], shown["phones"]);
        let mut other = Remote::default();
        other.load(&dir, &[9; 32]).unwrap();
        assert!(other.phones.is_empty());
    }

    #[test]
    fn remote_offer_works_once_and_not_after_ten_minutes_a_new_one_or_cancel() {
        let (mut remote, mut desk, _) = fresh("offer");
        let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        remote.frame(&sealed(&PHONE, &secret, &pair_body("One", NOW)), NOW, &mut desk);
        remote.frame(&sealed(&[3; 32], &secret, &pair_body("Two", NOW)), NOW, &mut desk);
        assert_eq!(remote.status(true, NOW)["waiting"]["name"], "One", "the first scan uses the code up");
        // Closing the screen refuses it.
        remote.take_out();
        remote.pair_cancel();
        let link = crypto::link_key(&secret, &public_key_of(&ME), &public_key_of(&PHONE));
        assert_eq!(one(heard(&mut remote, &PHONE, &link)), json!({ "v": 1, "t": "pair.refuse", "re": hex_id(99) }));
        remote.frame(&sealed(&PHONE, &secret, &pair_body("One", NOW)), NOW, &mut desk);
        assert!(remote.status(true, NOW)["waiting"].is_null());
        // The code leaves the screen after ten minutes. A phone a minute late still counts, whatever
        // its own clock says; three minutes late, or late to a cancelled code, it doesn't.
        let minute = 60_000;
        for (after, cancelled, counts) in [(minute, false, true), (3 * minute, false, false), (minute, true, false)] {
            let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
            let late = NOW + OFFER_MS + after;
            assert!(remote.status(true, NOW + OFFER_MS)["offer"].is_null(), "hidden at its time");
            if cancelled {
                remote.pair_cancel();
            }
            remote.frame(&sealed(&PHONE, &secret, &pair_body("Late", NOW - HOUR_MS)), late, &mut desk);
            assert_eq!(remote.status(true, late)["waiting"]["name"] == "Late", counts, "{after} {cancelled}");
            remote.pair_cancel();
            remote.take_out();
        }
        // Replaced by a newer code, cancelled.
        let old = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        let _ = remote.pair_start(NOW).unwrap();
        remote.frame(&sealed(&PHONE, &old, &pair_body("Old", NOW)), NOW, &mut desk);
        assert!(remote.status(true, NOW)["waiting"].is_null());
        let gone = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        remote.pair_cancel();
        remote.frame(&sealed(&PHONE, &gone, &pair_body("Gone", NOW)), NOW, &mut desk);
        assert!(remote.status(true, NOW)["waiting"].is_null());
        // A bad request doesn't use the code up.
        let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        let mut extra = pair_body("Extra", NOW);
        extra["more"] = json!(1);
        let mut untimed = pair_body("Untimed", NOW);
        untimed["exp"] = json!("soon");
        for bad in [extra, untimed, json!({ "v": 1, "t": "unpair" })] {
            remote.frame(&sealed(&PHONE, &secret, &bad), NOW, &mut desk);
        }
        assert!(remote.status(true, NOW)["waiting"].is_null() && !remote.status(true, NOW)["offer"].is_null());
        // Refused, and a phone nobody answered in time.
        remote.frame(&sealed(&PHONE, &secret, &pair_body("Pixel 8", NOW)), NOW, &mut desk);
        remote.take_out();
        remote.pair_answer(&hex_id(99), false, &Options::default(), "", NOW, &mut desk).unwrap();
        let link = crypto::link_key(&secret, &public_key_of(&ME), &public_key_of(&PHONE));
        assert_eq!(one(heard(&mut remote, &PHONE, &link))["t"], "pair.refuse");
        assert!(remote.phones.is_empty());
        let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        remote.frame(&sealed(&PHONE, &secret, &pair_body("Pixel 8", NOW)), NOW, &mut desk);
        assert!(remote.status(true, NOW + OFFER_MS)["waiting"].is_null());
        assert!(remote.pair_answer(&hex_id(99), true, &all(), "", NOW + OFFER_MS, &mut desk).is_err());
    }

    /// Point 10: an unpair sealed with the link ends a phone still waiting, and one allowed.
    #[test]
    fn remote_unpair_from_the_phone_drops_it_waiting_or_paired() {
        let (mut remote, mut desk, dir) = fresh("unpair-phone");
        let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        remote.frame(&sealed(&PHONE, &secret, &pair_body("Pixel 8", NOW)), NOW, &mut desk);
        let link = crypto::link_key(&secret, &public_key_of(&ME), &public_key_of(&PHONE));
        let bye = json!({ "v": 1, "t": "unpair" });
        remote.frame(&sealed(&[3; 32], &link, &bye), NOW, &mut desk);
        assert!(!remote.status(true, NOW)["waiting"].is_null(), "another key can't, even with the link");
        remote.frame(&sealed(&PHONE, &link, &bye), NOW, &mut desk);
        assert!(remote.status(true, NOW)["waiting"].is_null());
        assert!(remote.pair_answer(&hex_id(99), true, &all(), "", NOW, &mut desk).is_err());

        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW))["state"], "pending");
        remote.frame(&sealed(&PHONE, &link, &bye), NOW, &mut desk);
        assert!(remote.phones.is_empty());
        assert_eq!(desk.queue.values().next().unwrap().state, "rejected");
        let mut again = Remote::default();
        again.load(&dir, &ME).unwrap();
        assert!(again.phones.is_empty());
        // Its link opens nothing any more.
        assert!(ask(&mut remote, &mut desk, &link, &send_body(2, NOW), NOW).is_empty());
        assert_eq!(desk.sends.len(), 1);
    }

    #[test]
    fn remote_a_sixth_phone_is_refused_and_the_same_phone_replaces_itself() {
        let (mut remote, mut desk, _) = fresh("six");
        for n in 0..MAX_PHONES {
            pair(&mut remote, &mut desk, &[10 + u8::try_from(n).unwrap(); 32], all(), NOW);
        }
        let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        remote.frame(&sealed(&PHONE, &secret, &pair_body("Six", NOW)), NOW, &mut desk);
        let why = remote.pair_answer(&hex_id(99), true, &all(), "", NOW, &mut desk).unwrap_err();
        assert!(why.contains("5 phones"), "{why}");
        remote.take_out();
        assert_eq!(remote.phones.len(), MAX_PHONES);
        assert!(!remote.status(true, NOW)["waiting"].is_null(), "still there to refuse, or to allow after disconnecting one");
        // One of the five again: replaced, with only what is chosen now; its old link is dead.
        let old = remote.phones[0].link;
        let new = pair(&mut remote, &mut desk, &[10; 32], Options::default(), NOW);
        assert_eq!(remote.phones.len(), MAX_PHONES);
        assert_ne!(old, new);
        let phone = remote.phones.iter().find(|p| p.link == new).unwrap();
        assert!(!phone.read && !phone.ask);
        remote.frame(&sealed(&[10; 32], &old, &send_body(1, NOW)), NOW, &mut desk);
        assert!(remote.take_out().is_empty() && desk.sends.is_empty());
    }

    #[test]
    fn remote_only_the_pinned_key_with_its_own_link_counts() {
        let (mut remote, mut desk, _) = fresh("pin");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let other = pair(&mut remote, &mut desk, &[4; 32], all(), NOW);
        for (who, psk) in [([3; 32], link), (PHONE, other), ([4; 32], link), (PHONE, [0; 32])] {
            remote.frame(&sealed(&who, &psk, &send_body(1, NOW)), NOW, &mut desk);
        }
        remote.frame(&[0x10; 600], NOW, &mut desk);
        remote.frame(&[], NOW, &mut desk);
        assert!(remote.take_out().is_empty(), "nothing is answered");
        assert!(desk.sends.is_empty() && remote.ledger.is_empty());
    }

    #[test]
    fn remote_send_is_saved_before_it_is_queued_and_never_queued_twice() {
        let (mut remote, mut desk, dir) = fresh("replay");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        desk.saved_at_send = Some((dir.clone(), String::new()));
        let body = send_body(1, NOW);
        let first = sealed(&PHONE, &link, &body);
        remote.frame(&first, NOW, &mut desk);
        assert_eq!(desk.saved_at_send.take().unwrap().1, format!("{}:", hex_id(1)), "on disk, not yet queued");
        let got = one(heard(&mut remote, &PHONE, &link));
        assert_eq!(got, json!({ "v": 1, "t": "res", "re": hex_id(1), "at": NOW, "ok": true, "state": "pending" }));
        assert_eq!(desk.sends, [(remote.phones[0].app(), hex_id(1), "bob".into(), "1000".into(), NOW + 600_000)]);
        // The very same frame again (the network repeats itself): nothing at all.
        remote.frame(&first, NOW, &mut desk);
        assert!(remote.take_out().is_empty());
        // The same request sealed again: its state now, and nothing new queued. `at` always grows.
        let again = one(ask(&mut remote, &mut desk, &link, &body, NOW));
        assert_eq!((again["state"].as_str(), again["at"].as_u64()), (Some("pending"), Some(NOW + 1)));
        // The same id with another body: refused.
        let mut other = body.clone();
        other["args"]["amount"] = json!("9999");
        let refused = one(ask(&mut remote, &mut desk, &link, &other, NOW));
        assert_eq!((refused["ok"].as_bool(), refused["state"].as_str(), refused["error"].as_str()), (Some(false), Some("refused"), Some("bad_request")));
        // After a restart too, with an answer later than any before it, even with the clock behind.
        let mut restarted = Remote::default();
        restarted.load(&dir, &ME).unwrap();
        let after = one(ask(&mut restarted, &mut desk, &link, &body, NOW - 60_000));
        assert_eq!((after["state"].as_str(), after["at"].as_u64()), (Some("pending"), Some(NOW + 3)));
        assert_eq!(desk.sends.len(), 1);
        // Paused, out of time, permission off: a saved id is still answered with how it stands.
        desk.queue.values_mut().next().unwrap().state = "done";
        restarted.set(&registry::hex(&public_key_of(&PHONE)[..8]), &options(r#"{"ask":false,"paused":true}"#).unwrap(), NOW, &mut desk).unwrap();
        restarted.take_out();
        let late = one(ask(&mut restarted, &mut desk, &link, &body, NOW + 3 * HOUR_MS));
        assert_eq!((late["ok"].as_bool(), late["state"].as_str()), (Some(true), Some("done")));
        assert_eq!(desk.sends.len(), 1);
        // The id is let go a day after its `exp`, when the body is long out of time.
        let gone = NOW + 600_000 + KEEP_MS;
        restarted.set(&registry::hex(&public_key_of(&PHONE)[..8]), &options(r#"{"ask":true,"paused":false}"#).unwrap(), gone, &mut desk).unwrap();
        restarted.take_out();
        assert_eq!(one(ask(&mut restarted, &mut desk, &link, &body, gone))["error"], "expired");
        assert_eq!(desk.sends.len(), 1);
    }

    /// Names stopped after the id was saved and before the payment was queued.
    #[test]
    fn remote_a_restart_between_saving_and_queueing_says_unknown_and_queues_nothing() {
        let (mut remote, mut desk, dir) = fresh("crash");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let body = send_body(1, NOW);
        let app = remote.phones[0].app();
        remote.ledger.push(Entry { app, id: hex_id(1), digest: digest_of(&body), exp: NOW + 600_000, made: NOW, state: String::new(), tx: None, error: None, at: 0 });
        remote.save().unwrap();
        let mut restarted = Remote::default();
        restarted.load(&dir, &ME).unwrap();
        let got = ask(&mut restarted, &mut desk, &link, &body, NOW + 1000);
        assert!(!got.is_empty() && got.iter().all(|r| r["state"] == "unknown" && r["ok"] == false && r["re"] == hex_id(1)), "{got:?}");
        let status = one(ask(&mut restarted, &mut desk, &link, &op_body(2, NOW, "status", json!({ "id": hex_id(1) })), NOW + 2000));
        assert_eq!((status["re"].as_str(), status["state"].as_str()), (Some(hex_id(2).as_str()), Some("unknown")));
        assert!(desk.sends.is_empty());
    }

    #[test]
    fn remote_refuses_out_of_time_paused_not_allowed_and_malformed() {
        let (mut remote, mut desk, _) = fresh("refuse");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let id = remote.phones[0].id();
        let mut n = 100;
        let mut try_one = |remote: &mut Remote, desk: &mut Fake, change: &dyn Fn(&mut Value), code: &str| {
            n += 1;
            let mut body = send_body(n, NOW);
            change(&mut body);
            let got = one(ask(remote, desk, &link, &body, NOW));
            assert_eq!((got["ok"].as_bool(), got["state"].as_str(), got["error"].as_str()), (Some(false), Some("refused"), Some(code)), "{body}");
            assert!(got.get("value").is_none());
        };
        let mut times = |iat: u64, exp: u64, code| {
            try_one(&mut remote, &mut desk, &|b| { b["iat"] = json!(iat); b["exp"] = json!(exp) }, code);
        };
        times(NOW - 600_000, NOW, "expired");
        times(NOW + SKEW_MS + 1, NOW + SKEW_MS + 2, "clock");
        times(NOW, NOW + WINDOW_MS + 1, "clock");
        times(NOW + 1000, NOW + 500, "clock");
        let changes: [&dyn Fn(&mut Value); 14] = [
            &|b| b["op"] = json!("approve_request"),
            &|b| b["op"] = json!("reject_request"),
            &|b| b["op"] = json!("msg_conversations"),
            &|b| b["op"] = json!("set_sequencer"),
            &|b| b["op"] = json!(7),
            &|b| b["more"] = json!(1),
            &|b| b["args"]["memo"] = json!("x"),
            &|b| b["args"]["asset"] = json!("USDC"),
            &|b| b["args"]["amount"] = json!(1000),
            &|b| b["args"]["to"] = json!(""),
            &|b| b["args"]["to"] = json!("x".repeat(257)),
            &|b| b["args"] = json!([]),
            &|b| b["iat"] = json!("now"),
            &|b| { b.as_object_mut().unwrap().remove("args"); },
        ];
        for change in changes {
            try_one(&mut remote, &mut desk, change, "bad_request");
        }
        // Permission off, one by one, then paused (which stops `status` too).
        remote.set(&id, &options(r#"{"ask":false}"#).unwrap(), NOW, &mut desk).unwrap();
        let told = one(heard(&mut remote, &PHONE, &link));
        assert_eq!((told["t"].as_str(), &told["perms"], told["paused"].as_bool()), (Some("perms"), &json!({ "read": true, "ask": false }), Some(false)));
        try_one(&mut remote, &mut desk, &|_| (), "not_allowed");
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &op_body(1, NOW, "accounts", json!({})), NOW))["state"], "done");
        remote.set(&id, &options(r#"{"ask":true,"read":false}"#).unwrap(), NOW, &mut desk).unwrap();
        assert!(one(heard(&mut remote, &PHONE, &link))["at"].as_u64() > told["at"].as_u64());
        try_one(&mut remote, &mut desk, &|b| { b["op"] = json!("accounts"); b["args"] = json!({}) }, "not_allowed");
        remote.set(&id, &options(r#"{"paused":true}"#).unwrap(), NOW, &mut desk).unwrap();
        assert_eq!(one(heard(&mut remote, &PHONE, &link))["paused"], true);
        try_one(&mut remote, &mut desk, &|_| (), "not_allowed");
        try_one(&mut remote, &mut desk, &|b| { b["op"] = json!("status"); b["args"] = json!({ "id": hex_id(1) }) }, "not_allowed");
        assert!(desk.sends.is_empty() && remote.ledger.is_empty(), "nothing refused is kept or queued");
        assert_eq!(desk.reads, 1);
        // Another version, no id, another kind of frame: not even answered.
        remote.set(&id, &options(r#"{"paused":false}"#).unwrap(), NOW, &mut desk).unwrap();
        remote.take_out();
        for body in [json!({ "v": 2, "t": "req", "id": hex_id(1) }), json!({ "v": 1, "t": "req" }), json!({ "v": 1, "t": "pair.accept" }), json!({})] {
            assert!(ask(&mut remote, &mut desk, &link, &body, NOW).is_empty(), "{body}");
        }
    }

    #[test]
    fn remote_accounts_answers_only_the_accounts_allowed() {
        let (mut remote, mut desk, _) = fresh("accounts");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let body = op_body(1, NOW, "accounts", json!({}));
        let got = one(ask(&mut remote, &mut desk, &link, &body, NOW));
        assert_eq!(got["value"], json!({ "network": "lez-0.4", "accounts": [{ "account": ACCOUNT, "label": "", "balance": "5" }] }));
        // The same id once more after the permission went: not from memory.
        let id = remote.phones[0].id();
        remote.set(&id, &options(r#"{"read":false}"#).unwrap(), NOW, &mut desk).unwrap();
        remote.take_out();
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &body, NOW))["error"], "not_allowed");
        assert!(ask(&mut remote, &mut desk, &link, &op_body(2, NOW, "accounts", json!({ "all": true })), NOW)[0]["error"] == "bad_request");
    }

    #[test]
    fn remote_limits_thirty_asks_and_sixty_status_an_hour_and_the_queues_own() {
        let (mut remote, mut desk, _) = fresh("limits");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        desk.full = true;
        // An id of its own: a refused one stays refused.
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(900, NOW), NOW))["error"], "too_many");
        assert!(remote.ledger.is_empty());
        desk.full = false;
        for n in 0..MAX_ASKS_PER_HOUR as u64 {
            let body = if n % 2 == 0 { send_body(n, NOW) } else { op_body(n, NOW, "accounts", json!({})) };
            assert_eq!(one(ask(&mut remote, &mut desk, &link, &body, NOW))["ok"], true, "{n}");
        }
        for body in [send_body(500, NOW), op_body(501, NOW, "accounts", json!({}))] {
            assert_eq!(one(ask(&mut remote, &mut desk, &link, &body, NOW))["error"], "too_many");
        }
        // A request already taken is still answered, and so is `status`, up to its own limit.
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(0, NOW), NOW))["state"], "pending");
        for n in 0..MAX_STATUS_PER_HOUR as u64 {
            assert_eq!(one(ask(&mut remote, &mut desk, &link, &op_body(1000 + n, NOW, "status", json!({ "id": hex_id(0) })), NOW))["state"], "pending");
        }
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &op_body(2000, NOW, "status", json!({ "id": hex_id(0) })), NOW))["error"], "too_many");
        let later = NOW + HOUR_MS + 1;
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(500, later), later))["state"], "pending");
    }

    #[test]
    fn remote_a_change_is_told_once_and_status_answers_only_that_phones_requests() {
        let (mut remote, mut desk, _) = fresh("results");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW))["state"], "pending");
        remote.refresh(NOW + 1, &mut desk);
        assert!(remote.take_out().is_empty(), "nothing changed");
        let key = desk.queue.keys().next().unwrap().clone();
        let mut becomes = |desk: &mut Fake, state, tx: Option<&str>| desk.queue.insert(key.clone(), Stand { state, tx: tx.map(str::to_owned), error: None });
        becomes(&mut desk, "running", None);
        remote.refresh(NOW + 2, &mut desk);
        assert_eq!(one(heard(&mut remote, &PHONE, &link)), json!({ "v": 1, "t": "res", "re": hex_id(1), "at": NOW + 2, "ok": true, "state": "running" }));
        // Sent and not seen: unknown, with its hash; it may still become done.
        becomes(&mut desk, "unknown", Some("ab"));
        remote.refresh(NOW + 3, &mut desk);
        let got = one(heard(&mut remote, &PHONE, &link));
        assert_eq!((got["ok"].as_bool(), got["state"].as_str(), &got["value"]), (Some(false), Some("unknown"), &json!({ "tx": "ab" })));
        let status = one(ask(&mut remote, &mut desk, &link, &op_body(2, NOW, "status", json!({ "id": hex_id(1) })), NOW));
        assert_eq!((status["re"].as_str(), status["state"].as_str(), status["at"].as_u64()), (Some(hex_id(2).as_str()), Some("unknown"), Some(NOW + 4)), "at: after the payment's last");
        becomes(&mut desk, "done", Some("ab"));
        remote.refresh(NOW + 5, &mut desk);
        let got = one(heard(&mut remote, &PHONE, &link));
        assert_eq!((got["ok"].as_bool(), got["state"].as_str(), &got["value"]), (Some(true), Some("done"), &json!({ "tx": "ab" })));
        remote.refresh(NOW + 6, &mut desk);
        assert!(remote.take_out().is_empty() && !remote.has_open(NOW + 6));
        // Another phone asking after it, and an id nobody asked: unknown.
        let other = pair(&mut remote, &mut desk, &[4; 32], all(), NOW);
        remote.frame(&sealed(&[4; 32], &other, &op_body(3, NOW, "status", json!({ "id": hex_id(1) }))), NOW, &mut desk);
        assert_eq!(one(heard(&mut remote, &[4; 32], &other))["state"], "unknown");
    }

    #[test]
    fn remote_the_wallets_own_refusal_is_failed_with_a_sentence_and_status_of_a_refusal_unknown() {
        let (mut remote, mut desk, _) = fresh("failed");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        desk.refuse = Some("the amount must be more than 0".to_owned());
        let body = send_body(1, NOW);
        for _ in 0..2 {
            let got = one(ask(&mut remote, &mut desk, &link, &body, NOW));
            assert_eq!((got["ok"].as_bool(), got["state"].as_str(), got["error"].as_str()), (Some(false), Some("failed"), Some("The amount must be more than 0.")));
        }
        let mut expired = send_body(2, NOW);
        expired["iat"] = json!(NOW - 600_000);
        expired["exp"] = json!(NOW);
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &expired, NOW))["state"], "refused");
        let status = one(ask(&mut remote, &mut desk, &link, &op_body(3, NOW, "status", json!({ "id": hex_id(2) })), NOW));
        assert_eq!((status["state"].as_str(), status.get("error")), (Some("unknown"), None));
    }

    #[test]
    fn remote_pausing_and_disconnecting_reject_what_waits() {
        let (mut remote, mut desk, _) = fresh("pause");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let id = remote.phones[0].id();
        ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW);
        remote.set(&id, &options(r#"{"paused":true}"#).unwrap(), NOW + 1, &mut desk).unwrap();
        let told = heard(&mut remote, &PHONE, &link);
        assert_eq!(told.iter().map(|b| b["t"].as_str().unwrap()).collect::<Vec<_>>(), ["perms", "res"]);
        assert_eq!((told[1]["re"].as_str(), told[1]["state"].as_str()), (Some(hex_id(1).as_str()), Some("rejected")));
        remote.set(&id, &options(r#"{"paused":false}"#).unwrap(), NOW + 2, &mut desk).unwrap();
        remote.take_out();
        ask(&mut remote, &mut desk, &link, &send_body(2, NOW), NOW + 3);
        remote.unpair(&id, &mut desk).unwrap();
        assert_eq!(one(heard(&mut remote, &PHONE, &link)), json!({ "v": 1, "t": "unpair" }));
        assert!(desk.queue.values().all(|stand| stand.state == "rejected") && remote.phones.is_empty());
        assert!(remote.unpair(&id, &mut desk).is_err() && remote.set(&id, &Options::default(), NOW, &mut desk).is_err());
        // What it asked stays known: paired again, the same request isn't queued a second time.
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW + 4);
        assert_eq!(ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW + 5)[0]["state"], "rejected");
        assert_eq!(desk.sends.len(), 2);
    }

    /// The code needs a nonce this computer makes only once the phone's key is fixed, new for each
    /// pairing, and the same request arriving again gets the same one again.
    #[test]
    fn remote_the_code_needs_a_nonce_sent_once_the_phones_key_is_fixed() {
        let (mut remote, mut desk, _) = fresh("check");
        let mut codes = Vec::new();
        for _ in 0..2 {
            let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
            assert!(remote.take_out().iter().all(|(_, frame)| crypto::open(&PHONE, &secret, frame).is_none()), "nothing of it before a phone asks");
            let link = crypto::link_key(&secret, &public_key_of(&ME), &public_key_of(&PHONE));
            let body = pair_body("Pixel 8", NOW);
            remote.frame(&sealed(&PHONE, &secret, &body), NOW, &mut desk);
            let first = remote.take_out();
            let read = |out: &[(Key, Vec<u8>)]| one(out.iter().filter_map(|(_, frame)| crypto::open(&PHONE, &link, frame)).map(|o| o.body).collect());
            let check = read(&first);
            assert_eq!((check["t"].as_str(), check["re"].as_str()), (Some("pair.check"), Some(hex_id(99).as_str())));
            let nonce = msg_crypto::parse_hex32(check["nonce"].as_str().unwrap()).unwrap();
            let code = crypto::pair_code(&secret, &nonce, &public_key_of(&ME), &public_key_of(&PHONE));
            assert_eq!(remote.status(true, NOW)["waiting"]["code"], code.as_str());
            // The same request again, a minute later: the same nonce.
            remote.frame(&sealed(&PHONE, &secret, &body), NOW + 60_000, &mut desk);
            assert_eq!(read(&remote.take_out()), check);
            // Another phone, another request of this one, or a changed one: nothing, and nothing changes.
            let mut other_id = body.clone();
            other_id["id"] = json!(hex_id(98));
            let mut more = body.clone();
            more["more"] = json!(1);
            for (who, body) in [([3; 32], &body), (PHONE, &other_id), (PHONE, &more)] {
                remote.frame(&sealed(&who, &secret, body), NOW, &mut desk);
                assert!(remote.take_out().is_empty(), "{body}");
            }
            assert_eq!(remote.status(true, NOW)["waiting"]["code"], code.as_str());
            codes.push(nonce);
            // Answered: the request again does nothing.
            remote.pair_answer(&hex_id(99), false, &Options::default(), "", NOW, &mut desk).unwrap();
            remote.take_out();
            remote.frame(&sealed(&PHONE, &secret, &body), NOW, &mut desk);
            assert!(remote.take_out().is_empty());
        }
        assert_ne!(codes[0], codes[1]);
    }

    #[test]
    fn remote_a_phone_gets_120_answers_an_hour_then_silence() {
        let (mut remote, mut desk, dir) = fresh("silence");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let other = pair(&mut remote, &mut desk, &[4; 32], all(), NOW);
        // The pairing's own check was the first. Bad requests, refusals and repeats all count.
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW))["state"], "pending");
        for n in 0..MAX_ANSWERS_PER_HOUR as u64 - 2 {
            let body = if n % 2 == 0 { send_body(1, NOW) } else { op_body(1000 + n, NOW, "nothing", json!({})) };
            assert_eq!(ask(&mut remote, &mut desk, &link, &body, NOW).len(), 1, "{n}");
        }
        let saved = std::fs::read(dir.join(STORE_FILE)).unwrap();
        let extra = sealed(&PHONE, &link, &send_body(2, NOW));
        for frame in [&extra, &sealed(&PHONE, &link, &send_body(1, NOW)), &sealed(&PHONE, &link, &op_body(3, NOW, "status", json!({ "id": hex_id(1) })))] {
            remote.frame(frame, NOW, &mut desk);
        }
        assert!(remote.take_out().is_empty());
        assert_eq!(desk.sends.len(), 1, "nor is anything queued");
        assert_eq!(std::fs::read(dir.join(STORE_FILE)).unwrap(), saved, "nor written");
        // Another phone isn't held up, how a payment ends is still told, and unpair still works.
        remote.frame(&sealed(&[4; 32], &other, &op_body(1, NOW, "accounts", json!({}))), NOW, &mut desk);
        assert_eq!(one(heard(&mut remote, &[4; 32], &other))["state"], "done");
        desk.queue.values_mut().next().unwrap().state = "done";
        remote.refresh(NOW, &mut desk);
        assert_eq!(one(heard(&mut remote, &PHONE, &link))["state"], "done");
        // The very frame that got no answer is good once the hour has room.
        remote.answered.iter_mut().for_each(|(_, at)| *at -= HOUR_MS);
        remote.frame(&extra, NOW + 1, &mut desk);
        assert_eq!(one(heard(&mut remote, &PHONE, &link))["state"], "pending");
        remote.frame(&sealed(&PHONE, &link, &json!({ "v": 1, "t": "unpair" })), NOW, &mut desk);
        assert_eq!(remote.phones.len(), 1);
    }

    /// A disk that fails for a moment can't bring a disconnected phone back.
    /// The phone said "Nothing was sent": the same request again, after a restart and with what
    /// refused it over, never reaches the sheet.
    #[test]
    fn remote_a_refused_send_stays_refused_after_a_restart() {
        for why in ["paused", "ask", "full", "hour", "clock"] {
            let (mut remote, mut desk, dir) = fresh(&format!("refused-{why}"));
            let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
            let id = remote.phones[0].id();
            let mut body = send_body(500, NOW);
            let code = match why {
                "paused" | "ask" => {
                    let off = if why == "paused" { r#"{"paused":true}"# } else { r#"{"ask":false}"# };
                    remote.set(&id, &options(off).unwrap(), NOW, &mut desk).unwrap();
                    "not_allowed"
                }
                "full" => {
                    desk.full = true;
                    "too_many"
                }
                "hour" => {
                    for n in 0..MAX_ASKS_PER_HOUR as u64 {
                        ask(&mut remote, &mut desk, &link, &op_body(n, NOW, "accounts", json!({})), NOW);
                    }
                    "too_many"
                }
                _ => {
                    body["iat"] = json!(NOW + SKEW_MS + 1);
                    "clock"
                }
            };
            remote.take_out();
            let first = one(ask(&mut remote, &mut desk, &link, &body, NOW));
            assert_eq!((first["state"].as_str(), first["error"].as_str()), (Some("refused"), Some(code)), "{why}");
            // Names restarts, and nothing stands in the way any more.
            let mut remote = Remote::default();
            remote.load(&dir, &ME).unwrap();
            desk.full = false;
            remote.set(&id, &options(r#"{"paused":false,"ask":true}"#).unwrap(), NOW, &mut desk).unwrap();
            remote.take_out();
            let exp = body["exp"].as_u64().unwrap();
            for at in [NOW, NOW + SKEW_MS + 2, exp - 1, exp + REFUSED_LATE_MS - 1] {
                let again = one(ask(&mut remote, &mut desk, &link, &body, at));
                assert_eq!((again["state"].as_str(), again["error"].as_str()), (Some("refused"), Some(code)), "{why} {at}");
                assert!(again["at"].as_u64() > first["at"].as_u64(), "{why}");
            }
            assert!(desk.sends.is_empty(), "{why}: it reached the sheet");
            // Kept no longer than that; a new request is taken as ever.
            assert_eq!(one(ask(&mut remote, &mut desk, &link, &body, exp + REFUSED_LATE_MS))["error"], "expired");
            assert!(remote.refusals.is_empty());
            assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(501, exp), exp))["state"], "pending", "{why}");
        }
    }

    /// A phone can't grow the list without limit, nor push out a refusal or a payment with it.
    #[test]
    fn remote_refusals_are_bounded_and_told_only_when_kept() {
        let (mut remote, mut desk, dir) = fresh("refusals");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let app = remote.phones[0].app();
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW))["state"], "pending");
        desk.full = true;
        let far = |n: u64| {
            let mut body = send_body(n, NOW);
            body["exp"] = json!(u64::MAX);
            body
        };
        for n in 0..MAX_REFUSALS as u64 {
            remote.answered.clear();
            assert_eq!(one(ask(&mut remote, &mut desk, &link, &far(1000 + n), NOW))["state"], "refused");
        }
        remote.answered.clear();
        assert!(ask(&mut remote, &mut desk, &link, &send_body(2, NOW), NOW).is_empty(), "told of a refusal that isn't kept");
        assert_eq!(remote.refusals.len(), MAX_REFUSALS);
        assert_eq!(remote.refusals[0].id, hex_id(1000), "the first one is still there");
        assert_eq!(remote.ledger.len(), 1);
        // Payments go on with the list full, and it goes with the phone.
        desk.full = false;
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(3, NOW), NOW))["state"], "pending");
        remote.unpair(&app[APP_PREFIX.len()..], &mut desk).unwrap();
        assert!(remote.refusals.is_empty());
        // Not saved, not told; told once it is. A payment that couldn't be saved failed for good.
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        remote.answered.clear();
        desk.full = true;
        remote.dir = Some(dir.join("gone").join("deeper"));
        std::fs::write(dir.join("gone"), "a file, so nothing can be saved under it").unwrap();
        assert!(ask(&mut remote, &mut desk, &link, &send_body(9, NOW), NOW).is_empty());
        desk.full = false;
        let sent = desk.sends.len();
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(10, NOW), NOW))["state"], "failed");
        remote.dir = Some(dir.clone());
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(10, NOW), NOW))["state"], "failed");
        assert_eq!(desk.sends.len(), sent);
        assert_eq!(one(ask(&mut remote, &mut desk, &link, &send_body(9, NOW), NOW))["error"], "too_many");
    }

    #[test]
    fn remote_a_disconnect_that_couldnt_be_saved_is_saved_later() {
        let (mut remote, mut desk, dir) = fresh("unsaved");
        pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let id = remote.phones[0].id();
        let kept = std::fs::read(dir.join(STORE_FILE)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, b"in the way").unwrap();
        assert!(remote.unpair(&id, &mut desk).unwrap_err().contains("couldn't be saved yet"));
        assert!(remote.phones.is_empty() && remote.active(), "gone here, and still to be written");
        remote.take_out();
        remote.save_again();
        assert!(remote.active(), "it still can't");
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(STORE_FILE), kept).unwrap();
        let after_a_restart = || {
            let mut again = Remote::default();
            again.load(&dir, &ME).unwrap();
            again.phones.len()
        };
        assert_eq!(after_a_restart(), 1);
        remote.save_again();
        assert_eq!(after_a_restart(), 0);
        assert!(!remote.active());
    }

    #[test]
    fn remote_turning_asking_off_rejects_what_waits() {
        let (mut remote, mut desk, _) = fresh("ask-off");
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let id = remote.phones[0].id();
        ask(&mut remote, &mut desk, &link, &send_body(1, NOW), NOW);
        remote.set(&id, &options(r#"{"read":false}"#).unwrap(), NOW + 1, &mut desk).unwrap();
        assert_eq!(desk.queue.values().next().unwrap().state, "pending", "balances have nothing to do with it");
        remote.set(&id, &options(r#"{"ask":false}"#).unwrap(), NOW + 2, &mut desk).unwrap();
        assert_eq!(heard(&mut remote, &PHONE, &link).last().unwrap()["state"], "rejected");
    }

    /// What `Messenger` filters arriving frames with: nothing usable is ever missing from it.
    #[test]
    fn remote_keys_are_those_of_the_offer_the_waiting_phone_and_the_phones() {
        assert_eq!(Remote::default().keys(), None, "not known before the store is read");
        let (mut remote, mut desk, _) = fresh("keys");
        assert_eq!(remote.keys(), Some(vec![]));
        let link = pair(&mut remote, &mut desk, &PHONE, all(), NOW);
        let secret = scan(remote.pair_start(NOW).unwrap()["qr"].as_str().unwrap());
        // Hidden, and still good for a phone up to two minutes late.
        remote.status(true, NOW + OFFER_MS + 60_000);
        assert_eq!(remote.keys(), Some(vec![secret, link]));
        remote.frame(&sealed(&[4; 32], &secret, &pair_body("Two", NOW)), NOW, &mut desk);
        let waiting = crypto::link_key(&secret, &public_key_of(&ME), &public_key_of(&[4; 32]));
        assert_eq!(remote.keys(), Some(vec![secret, waiting, link]));
        remote.pair_cancel();
        assert_eq!(remote.keys(), Some(vec![link]), "a cancelled pairing's are gone at once");
    }

    #[test]
    fn remote_options_take_only_what_they_know() {
        assert_eq!(options("").unwrap(), Options::default());
        let private = ACCOUNT.replace("Public", "Private");
        for bad in ["[]", "{", r#"{"read":"yes"}"#, r#"{"approve":true}"#, r#"{"accounts":"x"}"#, r#"{"accounts":["x"]}"#, &format!(r#"{{"accounts":["{private}"]}}"#)] {
            assert!(options(bad).is_err(), "{bad}");
        }
        let (mut remote, mut desk, _) = fresh("options");
        pair(&mut remote, &mut desk, &PHONE, Options::default(), NOW);
        let id = remote.phones[0].id();
        assert!(remote.set(&id, &options(r#"{"read":true}"#).unwrap(), NOW, &mut desk).unwrap_err().contains("at least one account"));
        assert!(!remote.phones[0].read);
        assert!(is_phone(&remote.phones[0].app()));
        for not in ["phone:", "phone:0123", "names_ui", "phone:0123456789ABCDEF", "phone:0123456789abcdefg"] {
            assert!(!is_phone(not), "{not}");
        }
        assert!(crate::provider::app_name(&remote.phones[0].app()).is_err(), "no Basecamp app can be called this");
    }
}
