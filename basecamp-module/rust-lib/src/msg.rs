//! Names Messages v1: persistent identity, encrypted local store, TOFU address pinning,
//! and `delivery_module` transport via `peer.rs` (call-thread only, never blocking Qt).

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cli;
use crate::mesh_share::{self, Mode};
use crate::msg_crypto::{self, Identity};
use crate::peer::{self, Failure, Presence};
use crate::registry;
use crate::remote_crypto;
use crate::rln;
use crate::text;

/// Basecamp module name for Logos Delivery (Waku).
pub const DELIVERY_MODULE: &str = "delivery_module";

/// File holding this device's messaging identity (mode 0600, atomic writes, never logged).
const KEY_FILE: &str = "wallet-msgkey.json";
/// File holding the encrypted conversations, pins, and messages store (mode 0600, atomic writes).
const STORE_FILE: &str = "wallet-messages.json";

/// Maximum messages kept in the encrypted store (oldest dropped first).
pub const MAX_MESSAGES: usize = 2000;
/// Maximum `messageHash` / `ephPub` entries retained for deduplication.
const MAX_SEEN: usize = 4000;

/// Node configuration passed to `delivery_module.createNode` when no node is already running.
/// Matches Android (`Messaging.kt`: preset `logos.test`, mode `Core`, shard 7, filter/lightpush false).
/// 0.21.19: RLN on. The preset `logos.test` turns on relay RLN (rate-limit proofs on every message), so
/// this keeps working when relays start checking them; `rln.rs` follows the node's membership (its
/// messaging pass) and asks our allocator when Logos's free one doesn't come. Mix stays off
/// (`"mix":false`): Mix would need a second membership on the Mix registry. The cluster and shard
/// count come from the preset; the explicit entry nodes stay (the preset's list went stale once,
/// Android 0.5.46). Random ports, so a second node on the machine doesn't fail with "Address already in use".
pub const DELIVERY_NODE_CFG: &str = r#"{"mode":"Core","preset":"logos.test","maxMessageSize":"150KiB","discv5Discovery":true,"enableKadDiscovery":true,"reliabilityEnabled":true,"mix":false,"tcpPort":0,"discv5UdpPort":0,"nat":"none","shard":[7],"filter":false,"lightpush":false,"entryNodes":["/dns4/node-01.do-ams3.logos.test.status.im/tcp/30303/p2p/16Uiu2HAmN2cCRGr3UWnuvrguHWGPbey2KjCwiCRHE1ELYiPob9uH","/dns4/node-02.do-ams3.logos.test.status.im/tcp/30303/p2p/16Uiu2HAmPafWwkUdmfNmm9agyNaKhHPkwLKRJx2WzP4YxCtZpsGT","/dns4/node-01.gc-us-central1-a.logos.test.status.im/tcp/30303/p2p/16Uiu2HAmF2zynDrd5N4C3feScpojZy7B7guRcqtVhvynTrmUWqcG","/dns4/node-02.gc-us-central1-a.logos.test.status.im/tcp/30303/p2p/16Uiu2HAmNaXL7SXLyAyqAPxpBDayVnD9R9S5AyMZUhoK6C2L5uEc","/dns4/node-01.ac-cn-hongkong-c.logos.test.status.im/tcp/30303/p2p/16Uiu2HAmLMrXFsmuf8vB9hffn9DuKmjeY1uTsCjZwDrVyBtcBB45","/dns4/node-02.ac-cn-hongkong-c.logos.test.status.im/tcp/30303/p2p/16Uiu2HAmUZVardTBhqmmTK6wHUAm3SB66mEv5SdfoKwf2X77wTk9"]}"#;

/// The cluster `logos.test` (`DELIVERY_NODE_CFG`) is on. Every Basecamp app shares one delivery node, and
/// the first to make it picks its network: on another cluster nothing Names sends reaches anyone.
const OUR_CLUSTER: u16 = 2;

/// One RLP item at the start of `data`: (is it a list, its content, the rest). None if malformed.
fn rlp_item(data: &[u8]) -> Option<(bool, &[u8], &[u8])> {
    let first = *data.first()?;
    let (list, head, len) = match first {
        0..=0x7f => (false, 0, 1),
        0x80..=0xb7 => (false, 1, usize::from(first - 0x80)),
        0xc0..=0xf7 => (true, 1, usize::from(first - 0xc0)),
        _ => {
            let (list, n) = if first < 0xc0 { (false, usize::from(first - 0xb7)) } else { (true, usize::from(first - 0xf7)) };
            // A node's record is 300 bytes at most: two length bytes are plenty.
            if n > 2 {
                return None;
            }
            (list, 1 + n, data.get(1..1 + n)?.iter().fold(0, |sum, b| sum * 256 + usize::from(*b)))
        }
    };
    let end = head + len;
    Some((list, data.get(head..end)?, data.get(end..)?))
}

/// The cluster a node's record (`enr:…`) says it is on: the first two bytes of its `rs` or `rsv`
/// entry. None when it says none (a node not subscribed to a shard yet) or can't be read.
fn enr_cluster(enr: &str) -> Option<u16> {
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(enr.trim().strip_prefix("enr:")?.trim_end_matches('=')).ok()?;
    let (true, body, _) = rlp_item(&raw)? else { return None };
    // The signature and the sequence number, then key and value in turn.
    let (_, _, rest) = rlp_item(body)?;
    let (_, _, mut rest) = rlp_item(rest)?;
    while !rest.is_empty() {
        let (_, key, after) = rlp_item(rest)?;
        let (_, value, after) = rlp_item(after)?;
        if key == b"rs" || key == b"rsv" {
            return Some(u16::from_be_bytes([*value.first()?, *value.get(1)?]));
        }
        rest = after;
    }
    None
}

const DELIVERY_EVENTS: [&str; 6] = [
    "messageReceived",
    "messageSent",
    "messagePropagated",
    "messageError",
    "connectionStateChanged",
    "nodeStarted",
];

const DELIVERY_QUICK: Duration = Duration::from_secs(10);
const DELIVERY_SEND_TIMEOUT: Duration = Duration::from_secs(30);
const STATUS_REFRESH_EVERY: Duration = Duration::from_secs(10);
/// `start` answers before the node is up, and a second `start` meanwhile is refused AND makes
/// `delivery_module` stop the node. So after asking, "not started" means "still starting" this long,
const START_GRACE: Duration = Duration::from_secs(60);
/// and this long when a start was refused as busy, or when the node is one Names didn't start.
const START_BUSY_GRACE: Duration = Duration::from_secs(12);
/// Between two tries of `subscribe` while the node starts.
#[cfg(not(test))]
const START_POLL: Duration = Duration::from_secs(2);
#[cfg(test)]
const START_POLL: Duration = Duration::ZERO;
const SEND_WAIT_MS: u64 = 150_000;

/// Names Remote frames (first byte 0x10, remote.rs) waiting to be read, and to be sent: in memory
/// only. One not sent within `CONTROL_KEEP_MS` is of no use any more (a request lives 15 minutes),
/// and one the network refuses is tried `CONTROL_TRIES` times.
const MAX_CONTROL: usize = 64;
const CONTROL_KEEP_MS: u64 = 15 * 60 * 1000;
const CONTROL_TRIES: u8 = 3;

#[cfg(not(test))]
const SEND_GAP: Duration = Duration::from_secs(1);
#[cfg(test)]
const SEND_GAP: Duration = Duration::ZERO;

/// Result of resolving an LNS name's `msg` (and optional `msg.pq.1..4`) text records on chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameLookup {
    NotRegistered,
    NoMsgEntry,
    /// Valid canonical 64-lowercase-hex on-curve X25519 public key, plus an optional
    /// validated 1,184-byte ML-KEM-768 encapsulation key when `msg.pq.1..4` are valid.
    Address {
        address: String,
        pq_ek: Option<[u8; msg_crypto::MLKEM_EK_LEN]>,
    },
}

#[cfg(test)]
impl NameLookup {
    pub fn v1(address: String) -> Self {
        Self::Address { address, pq_ek: None }
    }

    pub fn v2(address: String, pq_ek: [u8; msg_crypto::MLKEM_EK_LEN]) -> Self {
        Self::Address {
            address,
            pq_ek: Some(pq_ek),
        }
    }
}

/// Parsed recipient target from user input (`alice`, `d:alice`, `msg:<64 hex>`, `k:<64 hex>`, or 64-hex).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Name(String),
    Address(String),
}

pub fn parse_target(input: &str) -> Result<Target, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter an LNS name or a messaging address.".to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("d:") {
        let name = registry::parse_name(rest)?;
        return Ok(Target::Name(name));
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = compact.to_ascii_lowercase();
    let prefixed = lower.starts_with("msg:") || lower.starts_with("logos-msg:") || lower.starts_with("k:");
    let bare = lower
        .strip_prefix("msg:")
        .or_else(|| lower.strip_prefix("logos-msg:"))
        .or_else(|| lower.strip_prefix("k:"))
        .unwrap_or(&lower);
    if prefixed || (bare.len() == 64 && bare.bytes().all(|b| b.is_ascii_hexdigit())) {
        let bytes = msg_crypto::parse_msg_address(&lower)
            .ok_or_else(|| "That isn't a valid messaging address.".to_owned())?;
        return Ok(Target::Address(registry::hex(&bytes)));
    }
    let name = registry::parse_name(trimmed)?;
    Ok(Target::Name(name))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn now_secs() -> u64 {
    now_ms() / 1000
}

// ── Persistent store types ──────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
struct PinRecord {
    address: String,
    pq_hash: Option<String>,
    pinned_at: u64,
    changed_to: Option<String>,
    changed_to_pq_hash: Option<String>,
    changed: bool,
}

impl PinRecord {
    fn matches(&self, address: &str, pq_hash: Option<&str>) -> bool {
        self.address == address && self.pq_hash.as_deref() == pq_hash
    }

    fn mark_changed(&mut self, next_addr: String, next_pq_hash: Option<String>) {
        self.changed = true;
        self.changed_to = Some(next_addr);
        self.changed_to_pq_hash = next_pq_hash;
    }

    fn clear_changed(&mut self) {
        self.changed = false;
        self.changed_to = None;
        self.changed_to_pq_hash = None;
    }
}

#[derive(Debug, Clone)]
struct Conversation {
    id: String,
    peer_name: Option<String>,
    peer_address: Option<String>,
    created_at: u64,
    last_activity_ms: u64,
    unread: usize,
    last_in_version: Option<u8>,
    last_out_version: Option<u8>,
}

impl Conversation {
    fn is_pq(&self) -> bool {
        self.last_in_version == Some(msg_crypto::MSG_VERSION_V2)
            && self.last_out_version == Some(msg_crypto::MSG_VERSION_V2)
    }
}

#[derive(Debug, Clone)]
struct StoredMessage {
    id: String,
    conversation_id: String,
    direction: String, // "in" | "out"
    from: String,
    from_key: String,
    text: String,
    ts: u64,
    received_at: u64,
    version: u8,
    authentic: bool,
    verified: bool,
    source: Option<String>,
    state: String, // "received" | "waiting" | "sent" | "failed"
    error: Option<String>,
    request_id: Option<String>,
    message_hash: Option<String>,
    to_topic: Option<String>,
    payload_b64: Option<String>,
    sent_dispatched_at: Option<u64>,
}

#[derive(Debug, Default)]
struct MsgStore {
    next_seq: u64,
    pins: BTreeMap<String, PinRecord>,
    conversations: BTreeMap<String, Conversation>,
    messages: Vec<StoredMessage>,
    seen_hashes: VecDeque<String>,
    seen_eph_ids: VecDeque<String>,
    /// Messages were last seen on for this device (the main name's `msg` entry matched it), so the
    /// delivery node is joined at launch without waiting for that name to be read again (0.21.18).
    messages_on: bool,
}

impl MsgStore {
    fn to_json(&self) -> Value {
        let mut pins = Map::new();
        for (name, pin) in &self.pins {
            pins.insert(
                name.clone(),
                json!({
                    "address": pin.address,
                    "pq_hash": pin.pq_hash,
                    "pinned_at": pin.pinned_at,
                    "changed_to": pin.changed_to,
                    "changed_to_pq_hash": pin.changed_to_pq_hash,
                    "changed": pin.changed,
                }),
            );
        }
        let mut convos = Map::new();
        for (id, c) in &self.conversations {
            convos.insert(
                id.clone(),
                json!({
                    "id": c.id,
                    "peer_name": c.peer_name,
                    "peer_address": c.peer_address,
                    "created_at": c.created_at,
                    "last_activity_ms": c.last_activity_ms,
                    "unread": c.unread,
                    "last_in_version": c.last_in_version,
                    "last_out_version": c.last_out_version,
                }),
            );
        }
        let msgs: Vec<Value> = self
            .messages
            .iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "conversation_id": m.conversation_id,
                    "direction": m.direction,
                    "from": m.from,
                    "from_key": m.from_key,
                    "text": m.text,
                    "ts": m.ts,
                    "received_at": m.received_at,
                    "version": m.version,
                    "authentic": m.authentic,
                    "verified": m.verified,
                    "source": m.source,
                    "state": m.state,
                    "error": m.error,
                    "request_id": m.request_id,
                    "message_hash": m.message_hash,
                    "to_topic": m.to_topic,
                    "payload_b64": m.payload_b64,
                    "sent_dispatched_at": m.sent_dispatched_at,
                })
            })
            .collect();
        let seen_hashes: Vec<&str> = self.seen_hashes.iter().map(String::as_str).collect();
        let seen_eph_ids: Vec<&str> = self.seen_eph_ids.iter().map(String::as_str).collect();
        json!({
            "version": 1,
            "next_seq": self.next_seq,
            "pins": pins,
            "conversations": convos,
            "messages": msgs,
            "seen_hashes": seen_hashes,
            "seen_eph_ids": seen_eph_ids,
            "messages_on": self.messages_on,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        if obj.get("version").and_then(Value::as_u64) != Some(1) {
            return None;
        }
        let mut store = MsgStore {
            next_seq: obj.get("next_seq").and_then(Value::as_u64).unwrap_or(0),
            messages_on: obj.get("messages_on").and_then(Value::as_bool).unwrap_or(false),
            ..MsgStore::default()
        };
        if let Some(pins) = obj.get("pins").and_then(Value::as_object) {
            for (name, v) in pins {
                if let Some(addr) = v.get("address").and_then(Value::as_str) {
                    let changed_to = v.get("changed_to").and_then(Value::as_str).map(str::to_owned);
                    let changed = v
                        .get("changed")
                        .and_then(Value::as_bool)
                        .unwrap_or_else(|| changed_to.is_some());
                    store.pins.insert(
                        name.clone(),
                        PinRecord {
                            address: addr.to_owned(),
                            pq_hash: v.get("pq_hash").and_then(Value::as_str).map(str::to_owned),
                            pinned_at: v.get("pinned_at").and_then(Value::as_u64).unwrap_or(0),
                            changed_to,
                            changed_to_pq_hash: v
                                .get("changed_to_pq_hash")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            changed,
                        },
                    );
                }
            }
        }
        if let Some(convos) = obj.get("conversations").and_then(Value::as_object) {
            for (id, v) in convos {
                store.conversations.insert(
                    id.clone(),
                    Conversation {
                        id: v.get("id").and_then(Value::as_str).unwrap_or(id).to_owned(),
                        peer_name: v.get("peer_name").and_then(Value::as_str).map(str::to_owned),
                        peer_address: v.get("peer_address").and_then(Value::as_str).map(str::to_owned),
                        created_at: v.get("created_at").and_then(Value::as_u64).unwrap_or(0),
                        last_activity_ms: v.get("last_activity_ms").and_then(Value::as_u64).unwrap_or(0),
                        unread: usize::try_from(v.get("unread").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0),
                        last_in_version: v
                            .get("last_in_version")
                            .and_then(Value::as_u64)
                            .and_then(|n| u8::try_from(n).ok()),
                        last_out_version: v
                            .get("last_out_version")
                            .and_then(Value::as_u64)
                            .and_then(|n| u8::try_from(n).ok()),
                    },
                );
            }
        }
        if let Some(msgs) = obj.get("messages").and_then(Value::as_array) {
            for v in msgs {
                let (Some(id), Some(conversation_id), Some(direction), Some(text)) = (
                    v.get("id").and_then(Value::as_str),
                    v.get("conversation_id").and_then(Value::as_str),
                    v.get("direction").and_then(Value::as_str),
                    v.get("text").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let verified = v.get("verified").and_then(Value::as_bool).unwrap_or(false);
                let authentic = v.get("authentic").and_then(Value::as_bool).unwrap_or(verified);
                let version = v
                    .get("version")
                    .and_then(Value::as_u64)
                    .and_then(|n| u8::try_from(n).ok())
                    .unwrap_or(msg_crypto::MSG_VERSION);
                store.messages.push(StoredMessage {
                    id: id.to_owned(),
                    conversation_id: conversation_id.to_owned(),
                    direction: direction.to_owned(),
                    from: v.get("from").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    from_key: v.get("from_key").and_then(Value::as_str).unwrap_or_default().to_owned(),
                    text: text.to_owned(),
                    ts: v.get("ts").and_then(Value::as_u64).unwrap_or(0),
                    received_at: v.get("received_at").and_then(Value::as_u64).unwrap_or(0),
                    version,
                    authentic,
                    verified,
                    source: v.get("source").and_then(Value::as_str).map(str::to_owned),
                    state: v.get("state").and_then(Value::as_str).unwrap_or("received").to_owned(),
                    error: v.get("error").and_then(Value::as_str).map(str::to_owned),
                    request_id: v.get("request_id").and_then(Value::as_str).map(str::to_owned),
                    message_hash: v.get("message_hash").and_then(Value::as_str).map(str::to_owned),
                    to_topic: v.get("to_topic").and_then(Value::as_str).map(str::to_owned),
                    payload_b64: v.get("payload_b64").and_then(Value::as_str).map(str::to_owned),
                    sent_dispatched_at: v.get("sent_dispatched_at").and_then(Value::as_u64),
                });
            }
        }
        // Backfill per-conversation last-direction versions when loading an older v1 store.
        for m in store.messages.iter().rev() {
            if let Some(convo) = store.conversations.get_mut(&m.conversation_id) {
                if m.direction == "in" && m.verified && convo.last_in_version.is_none() {
                    convo.last_in_version = Some(m.version);
                } else if m.direction == "out" && convo.last_out_version.is_none() {
                    convo.last_out_version = Some(m.version);
                }
            }
        }
        if let Some(hashes) = obj.get("seen_hashes").and_then(Value::as_array) {
            for h in hashes.iter().filter_map(Value::as_str) {
                store.seen_hashes.push_back(h.to_owned());
            }
        }
        if let Some(ephs) = obj.get("seen_eph_ids").and_then(Value::as_array) {
            for e in ephs.iter().filter_map(Value::as_str) {
                store.seen_eph_ids.push_back(e.to_owned());
            }
        }
        store.enforce_cap();
        Some(store)
    }

    fn enforce_cap(&mut self) {
        if self.messages.len() > MAX_MESSAGES {
            let excess = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(0..excess);
        }
        while self.seen_hashes.len() > MAX_SEEN {
            self.seen_hashes.pop_front();
        }
        while self.seen_eph_ids.len() > MAX_SEEN {
            self.seen_eph_ids.pop_front();
        }
    }

    fn remember_hash(&mut self, hash: &str) {
        if hash.is_empty() || self.seen_hashes.iter().any(|h| h == hash) {
            return;
        }
        self.seen_hashes.push_back(hash.to_owned());
        while self.seen_hashes.len() > MAX_SEEN {
            self.seen_hashes.pop_front();
        }
    }

    fn remember_eph(&mut self, eph: &str) {
        if eph.is_empty() || self.seen_eph_ids.iter().any(|e| e == eph) {
            return;
        }
        self.seen_eph_ids.push_back(eph.to_owned());
        while self.seen_eph_ids.len() > MAX_SEEN {
            self.seen_eph_ids.pop_front();
        }
    }

    fn next_id(&mut self) -> String {
        self.next_seq += 1;
        let rand = registry::fresh_bytes::<4>().map(|b| registry::hex(&b)).unwrap_or_else(|_| "00000000".to_owned());
        format!("m-{}-{rand}", self.next_seq)
    }

    fn ensure_conversation(
        &mut self,
        id: &str,
        peer_name: Option<&str>,
        peer_address: Option<&str>,
        ts: u64,
    ) -> &mut Conversation {
        let entry = self.conversations.entry(id.to_owned()).or_insert_with(|| Conversation {
            id: id.to_owned(),
            peer_name: peer_name.map(str::to_owned),
            peer_address: peer_address.map(str::to_owned),
            created_at: ts,
            last_activity_ms: ts,
            unread: 0,
            last_in_version: None,
            last_out_version: None,
        });
        if entry.peer_name.is_none() {
            entry.peer_name = peer_name.map(str::to_owned);
        }
        if let Some(addr) = peer_address {
            entry.peer_address = Some(addr.to_owned());
        }
        if ts > entry.last_activity_ms {
            entry.last_activity_ms = ts;
        }
        entry
    }
}

// ── Transport state machine ─────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransportPhase {
    Idle,
    Probing,
    NeedCreate,
    Creating,
    NeedStart,
    Starting,
    NeedSubscribe,
    Subscribing,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnState {
    Connecting,
    Connected,
    PartiallyConnected,
    Disconnected,
}

impl ConnState {
    fn from_delivery_str(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase();
        if norm.contains("partially") {
            Some(ConnState::PartiallyConnected)
        } else if norm.contains("disconnected") || norm == "offline" {
            Some(ConnState::Disconnected)
        } else if norm.contains("connected") || norm == "online" {
            Some(ConnState::Connected)
        } else {
            None
        }
    }

    fn can_send(self) -> bool {
        matches!(self, ConnState::Connected | ConnState::PartiallyConnected)
    }

    fn raw_label(self) -> &'static str {
        match self {
            ConnState::Connecting => "Connecting",
            ConnState::Connected => "Connected",
            ConnState::PartiallyConnected => "PartiallyConnected",
            ConnState::Disconnected => "Disconnected",
        }
    }
}

/// A Names Remote frame on its way out. It goes through the same send pump as the messages.
struct Control {
    id: String,
    topic: String,
    payload: Vec<u8>,
    made: u64,
    tries: u8,
    /// Set while the delivery node has it, until it says sent or failed.
    request_id: Option<String>,
    dispatched_at: u64,
}

struct SharedState {
    dir: Option<PathBuf>,
    identity: Option<Identity>,
    store: MsgStore,
    store_loaded: bool,
    phase: TransportPhase,
    conn: ConnState,
    subscribed_topic: Option<String>,
    last_error: Option<String>,
    last_status_poll: Option<Instant>,
    /// Until then a node that says "not started" is still starting: it isn't asked to start again.
    starting_until: Option<Instant>,
    /// The next `subscribe` try while the node starts.
    next_subscribe: Option<Instant>,
    last_send_at: Option<Instant>,
    in_flight_msg_id: Option<String>,
    /// Names Remote frames read off the inbox, for the call thread (`take_remote_frames`).
    control_in: VecDeque<Vec<u8>>,
    /// What an arriving Names Remote frame can be sealed with (`set_remote_keys`); None until told.
    remote_keys: Option<Vec<[u8; 32]>>,
    control_out: VecDeque<Control>,
    next_control: u64,
    /// The last send was a control frame: a message waiting goes next.
    control_last: bool,
    /// True once event subscriptions to `delivery_module` have been installed on the call thread.
    events_wired: bool,
    /// Whether this session may join the delivery network (0.21.18). Joining sends this computer's
    /// IP to the network's nodes and subscribes this device's inbox topic, so it happens only once
    /// messages are on for the main name (now, or when last seen: `MsgStore::messages_on`), or the
    /// person opened Messages. Never turned off again in a session.
    transport_wanted: bool,
    /// Nearby phones (mesh_share.rs): while on, the node is made for the phones too, messages on or not.
    mesh: Mode,
    /// The mode Names made the node in, until `delivery_module` goes; None: not made by Names.
    made: Option<Mode>,
    /// The node was there when Names first looked.
    found: bool,
    /// The cluster a node Names didn't make is on, once its record says.
    cluster: Option<u16>,
    /// Whether the node answered about its record at all.
    cluster_asked: bool,
    network_asked_at: Option<Instant>,
    /// The main name, when messages are on for it: what a free messaging pass is asked with.
    main_name: Option<String>,
    #[cfg(not(test))]
    drain_thread_started: bool,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            dir: None,
            identity: None,
            store: MsgStore::default(),
            store_loaded: false,
            phase: TransportPhase::Idle,
            conn: ConnState::Connecting,
            subscribed_topic: None,
            cluster: None,
            cluster_asked: false,
            network_asked_at: None,
            last_error: None,
            last_status_poll: None,
            starting_until: None,
            next_subscribe: None,
            last_send_at: None,
            in_flight_msg_id: None,
            control_in: VecDeque::new(),
            remote_keys: None,
            control_out: VecDeque::new(),
            next_control: 0,
            control_last: false,
            events_wired: false,
            transport_wanted: false,
            mesh: Mode::Off,
            made: None,
            found: false,
            main_name: None,
            #[cfg(not(test))]
            drain_thread_started: false,
        }
    }
}

impl SharedState {
    fn save_store(&self) {
        let (Some(dir), Some(identity)) = (&self.dir, &self.identity) else {
            return;
        };
        let key = msg_crypto::store_key(identity.secret());
        let Ok(blob) = msg_crypto::encrypt_blob(&key, "store", &self.store.to_json()) else {
            return;
        };
        let doc = json!({ "version": 1, "blob": blob });
        let _ = cli::write_private(&dir.join(STORE_FILE), doc.to_string().as_bytes());
    }

    /// Clean network state for the UI: `"online"`, `"connecting"`, or `"offline"` (never `"unknown"`).
    /// Whether another app made the shared node on another network.
    fn other_network(&self) -> bool {
        self.found && self.cluster.is_some_and(|cluster| cluster != OUR_CLUSTER)
    }

    fn ui_network_state(&self, presence: Presence) -> &'static str {
        if presence == Presence::Down {
            return "offline";
        }
        if self.other_network() {
            return "other_network";
        }
        match self.conn {
            ConnState::Connected | ConnState::PartiallyConnected if self.subscribed_topic.is_some() => "online",
            ConnState::Connected | ConnState::PartiallyConnected => "connecting",
            ConnState::Connecting => "connecting",
            ConnState::Disconnected => {
                if matches!(
                    self.phase,
                    TransportPhase::Probing
                        | TransportPhase::NeedCreate
                        | TransportPhase::Creating
                        | TransportPhase::NeedStart
                        | TransportPhase::Starting
                        | TransportPhase::NeedSubscribe
                        | TransportPhase::Subscribing
                ) {
                    "connecting"
                } else {
                    "offline"
                }
            }
        }
    }

    fn handle_event(&mut self, ev: &peer::Event) {
        let mut dirty = false;
        match ev.name.as_str() {
            "nodeStarted" => {
                let ok = ev_bool(&ev.data, 0, "success").unwrap_or(true);
                let msg = ev_str(&ev.data, 1, "message").unwrap_or_default();
                if !ok && start_busy_msg(&msg) {
                    // Not a failed node: `start`'s own answer says to wait.
                } else if ok {
                    self.last_error = None;
                    self.next_subscribe = None;
                    if matches!(self.phase, TransportPhase::Starting | TransportPhase::NeedStart) {
                        self.phase = TransportPhase::NeedSubscribe;
                    }
                } else {
                    self.last_error = Some(text::clean_remote(&msg, 240));
                    self.conn = ConnState::Disconnected;
                    self.starting_until = None;
                    self.phase = TransportPhase::Idle;
                }
            }
            "connectionStateChanged" => {
                if let Some(raw) = ev_str(&ev.data, 0, "connectionStatus")
                    .or_else(|| ev_str(&ev.data, 0, "status"))
                {
                    if let Some(conn) = ConnState::from_delivery_str(&raw) {
                        self.conn = conn;
                        if conn.can_send() {
                            self.last_error = None;
                        }
                    }
                }
            }
            "messageSent" | "messagePropagated" => {
                let req_id = ev_str(&ev.data, 0, "requestId").unwrap_or_default();
                let hash = ev_str(&ev.data, 1, "messageHash").unwrap_or_default();
                self.control_ended(&req_id, true);
                for msg in &mut self.store.messages {
                    let matches_req = !req_id.is_empty() && msg.request_id.as_deref() == Some(req_id.as_str());
                    let matches_hash = !hash.is_empty() && msg.message_hash.as_deref() == Some(hash.as_str());
                    if matches_req || matches_hash {
                        if !hash.is_empty() {
                            msg.message_hash = Some(hash.clone());
                        }
                        msg.state = "sent".to_owned();
                        msg.error = None;
                        msg.payload_b64 = None;
                        msg.to_topic = None;
                        msg.sent_dispatched_at = None;
                        dirty = true;
                        break;
                    }
                }
            }
            "messageError" => {
                let req_id = ev_str(&ev.data, 0, "requestId").unwrap_or_default();
                let hash = ev_str(&ev.data, 1, "messageHash").unwrap_or_default();
                let err_raw = ev_str(&ev.data, 2, "error").unwrap_or_else(|| "delivery failed".to_owned());
                let err = text::clean_remote(&err_raw, 240);
                self.control_ended(&req_id, false);
                for msg in &mut self.store.messages {
                    let matches_req = !req_id.is_empty() && msg.request_id.as_deref() == Some(req_id.as_str());
                    let matches_hash = !hash.is_empty() && msg.message_hash.as_deref() == Some(hash.as_str());
                    if matches_req || matches_hash {
                        msg.state = "failed".to_owned();
                        msg.error = Some(if err.is_empty() {
                            "Could not send message.".to_owned()
                        } else {
                            rln::plain_send_error(&err).unwrap_or_else(|| err.clone())
                        });
                        msg.request_id = None;
                        msg.sent_dispatched_at = None;
                        dirty = true;
                        break;
                    }
                }
            }
            "messageReceived" => {
                dirty |= self.ingest_received(&ev.data);
            }
            _ => {}
        }
        if dirty {
            self.store.enforce_cap();
            self.save_store();
        }
    }

    /// The delivery node said how a control frame it had went: gone when sent, tried again (a few
    /// times) when not.
    fn control_ended(&mut self, req_id: &str, sent: bool) {
        if req_id.is_empty() {
            return;
        }
        for control in self.control_out.iter_mut().filter(|c| c.request_id.as_deref() == Some(req_id)) {
            control.request_id = None;
            control.tries = if sent { CONTROL_TRIES } else { control.tries + 1 };
        }
        self.control_out.retain(|c| c.tries < CONTROL_TRIES);
    }

    /// Whether a Names Remote frame opens with a key in use. Before the keys are known, whether it
    /// is whole: `remote::Remote::frame` decides in any case.
    fn remote_opens(&self, frame: &[u8]) -> bool {
        let (Some(keys), Some(identity)) = (&self.remote_keys, &self.identity) else { return remote_crypto::looks_whole(frame) };
        remote_crypto::looks_whole(frame) && keys.iter().any(|key| remote_crypto::open(identity.secret(), key, frame).is_some())
    }

    /// Makes room for one more frame to `topic`: the oldest one for whoever has the most waiting,
    /// the new one counted, so one phone's answers never push out another's.
    fn room_for_control(&mut self, topic: &str) {
        while self.control_out.len() >= MAX_CONTROL {
            let count = |of: &str| self.control_out.iter().filter(|c| c.topic == of).count() + usize::from(of == topic);
            let Some(most) = self.control_out.iter().map(|c| c.topic.as_str()).max_by_key(|of| count(of)).map(str::to_owned) else { return };
            // One the network has already is on its way: a waiting one first.
            let at = self.control_out.iter().position(|c| c.topic == most && c.request_id.is_none()).or_else(|| self.control_out.iter().position(|c| c.topic == most));
            let Some(at) = at else { return };
            self.control_out.remove(at);
        }
    }

    fn ingest_received(&mut self, data: &Value) -> bool {
        let Some(identity) = self.identity.clone() else {
            return false;
        };
        let hash = ev_str(data, 0, "messageHash").unwrap_or_default();
        if !hash.is_empty() && self.store.seen_hashes.iter().any(|h| h == &hash) {
            return false;
        }
        let Some(payload_val) = ev_val(data, 2, "payload") else {
            return false;
        };
        let Some(payload_bytes) = decode_delivery_payload(payload_val) else {
            return false;
        };
        // A Names Remote frame is never a message: kept (in memory) for the call thread to read, and
        // nothing of it reaches the chat store, its counts or its lists. This may be the events thread.
        if payload_bytes.first() == Some(&remote_crypto::FRAME) {
            // Anyone can post to the inbox: only what opens for a phone (or the QR shown now) takes a
            // place, so noise can't fill it before a real request comes.
            if self.control_in.len() < MAX_CONTROL && !self.control_in.contains(&payload_bytes) && self.remote_opens(&payload_bytes) {
                self.control_in.push_back(payload_bytes);
            }
            return false;
        }
        let source = ev_str(data, 3, "source").unwrap_or_else(|| "live".to_owned());
        let Some(opened) = msg_crypto::open(&identity, &payload_bytes) else {
            return false;
        };
        if self.store.seen_eph_ids.iter().any(|e| e == &opened.id) {
            if !hash.is_empty() {
                self.store.remember_hash(&hash);
                return true;
            }
            return false;
        }
        self.store.remember_hash(&hash);
        self.store.remember_eph(&opened.id);

        let now = now_ms();
        let (convo_id, peer_name, peer_address, verified) = if opened.is_address {
            (
                format!("k:{}", opened.from_key),
                None,
                Some(opened.from_key.clone()),
                opened.authentic,
            )
        } else {
            let pinned_matches = self
                .store
                .pins
                .get(&opened.from)
                .is_some_and(|pin| pin.address == opened.from_key);
            let verified = opened.authentic && pinned_matches;
            let addr = self
                .store
                .pins
                .get(&opened.from)
                .map(|pin| pin.address.clone());
            (
                format!("d:{}", opened.from),
                Some(opened.from.clone()),
                addr,
                verified,
            )
        };

        let convo = self.store.ensure_conversation(
            &convo_id,
            peer_name.as_deref(),
            peer_address.as_deref(),
            opened.ts.max(now),
        );
        convo.unread = convo.unread.saturating_add(1);
        if verified {
            convo.last_in_version = Some(opened.version);
        }

        let msg_id = if !hash.is_empty() {
            format!("in-{hash}")
        } else {
            format!("in-{}", opened.id)
        };
        self.store.messages.push(StoredMessage {
            id: msg_id,
            conversation_id: convo_id,
            direction: "in".to_owned(),
            from: if opened.is_address {
                format!("k:{}", opened.from_key)
            } else {
                opened.from
            },
            from_key: opened.from_key,
            text: opened.text,
            ts: opened.ts,
            received_at: now,
            version: opened.version,
            authentic: opened.authentic,
            verified,
            source: Some(source),
            state: "received".to_owned(),
            error: None,
            request_id: None,
            message_hash: (!hash.is_empty()).then_some(hash),
            to_topic: None,
            payload_b64: None,
            sent_dispatched_at: None,
        });
        true
    }
}

/// What the send pump sends next: `(id, topic, payload)`.
enum Outgoing {
    Control((String, String, Vec<u8>)),
    Message((String, String, String)),
}

/// Top-level Names Messages manager held on `Names`.
pub struct Messenger {
    state: Arc<Mutex<SharedState>>,
    subs: Arc<Mutex<Vec<peer::Subscription>>>,
    /// This node's messaging pass (RLN membership), 0.21.19.
    rln: Arc<Mutex<rln::Rln>>,
}

impl Default for Messenger {
    fn default() -> Self {
        Self::new()
    }
}

impl Messenger {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(SharedState::default())),
            subs: Arc::new(Mutex::new(Vec::new())),
            rln: Arc::new(Mutex::new(rln::Rln::default())),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, SharedState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Loads or creates the device's messaging identity (`wallet-msgkey.json`) and decrypts
    /// the local message store (`wallet-messages.json`) inside `dir`.
    pub fn ensure_identity(&self, dir: &Path) -> Result<Identity, String> {
        let mut st = self.lock_state();
        if st.dir.as_deref() == Some(dir) {
            if let Some(id) = &st.identity {
                return Ok(id.clone());
            }
        }
        let identity = load_or_create_identity(dir)?;
        let store = load_store(dir, &identity);
        st.mesh = mesh_share::Settings::load(dir).mode;
        st.dir = Some(dir.to_path_buf());
        st.identity = Some(identity.clone());
        if store.messages_on {
            st.transport_wanted = true;
        }
        st.store = store;
        st.store_loaded = true;
        Ok(identity)
    }

    /// What `status` learnt of the main name's `msg` entry: on for this device (the delivery
    /// network is joined now, and at the next launch at once), or pointing at another device's
    /// address (off: the next launch waits until messages are on again or Messages is opened).
    /// An entry not read (`main_msg` None) changes nothing.
    fn note_messages_on(&self, turned_on: bool, main_msg: Option<&str>) {
        let mut st = self.lock_state();
        let was = st.store.messages_on;
        if turned_on {
            st.transport_wanted = true;
            st.store.messages_on = true;
        } else if main_msg.is_some() {
            st.store.messages_on = false;
        }
        if st.store.messages_on != was {
            st.save_store();
        }
    }

    /// The person opened Messages (or used it): this session may join the delivery network.
    pub fn want_transport(&self) {
        self.lock_state().transport_wanted = true;
    }

    /// Whether this session may join the delivery network (`want_transport`, or messages on).
    pub fn transport_wanted(&self) -> bool {
        self.lock_state().transport_wanted
    }

    /// Nearby phones was changed. A node already made keeps the mode it was made in until Basecamp is
    /// opened again (`delivery_module` makes one a run); one still to be made is made in this one.
    pub fn set_mesh(&self, mode: Mode) {
        self.lock_state().mesh = mode;
    }

    /// The messaging node as Nearby phones needs to know it.
    pub fn mesh_node(&self) -> mesh_share::MsgNode {
        let st = self.lock_state();
        mesh_share::MsgNode { made: st.made, found: st.found, ready: st.phase == TransportPhase::Ready }
    }

    /// Whether messages are on for this device, as last seen (`note_messages_on`).
    pub fn messages_on(&self) -> bool {
        self.lock_state().store.messages_on
    }

    /// What a Names Remote frame may be sealed with from now on (`remote::Remote::keys`). Nothing else
    /// is kept, and what was kept before the keys were known is looked at again.
    pub fn set_remote_keys(&self, keys: Vec<[u8; 32]>) {
        let mut st = self.lock_state();
        if st.remote_keys.as_ref() == Some(&keys) {
            return;
        }
        st.remote_keys = Some(keys);
        let mut kept = std::mem::take(&mut st.control_in);
        kept.retain(|frame| st.remote_opens(frame));
        st.control_in = kept;
    }

    /// The Names Remote frames that arrived since the last call.
    pub fn take_remote_frames(&self) -> Vec<Vec<u8>> {
        self.lock_state().control_in.drain(..).collect()
    }

    /// Queues a Names Remote frame for `to`'s inbox, through the same pump and gap as the messages.
    /// It never enters the message store.
    pub fn send_control(&self, to: &[u8; 32], payload: Vec<u8>) {
        {
            let mut st = self.lock_state();
            let topic = msg_crypto::inbox_topic(to);
            st.room_for_control(&topic);
            st.next_control += 1;
            let id = format!("control-{}", st.next_control);
            st.control_out.push_back(Control { id, topic, payload, made: now_ms(), tries: 0, request_id: None, dispatched_at: 0 });
        }
        self.pump_sends();
        self.drain_events();
    }

    /// Drains all buffered events from `delivery_module` subscriptions without touching the SDK.
    pub fn drain_events(&self) {
        let mut pending = Vec::new();
        {
            let subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
            for sub in subs.iter() {
                while let Ok(ev) = sub.try_recv() {
                    pending.push(ev);
                }
            }
        }
        if pending.is_empty() {
            return;
        }
        let mut st = self.lock_state();
        for ev in &pending {
            st.handle_event(ev);
        }
    }

    /// Call-thread-only pump: wires `delivery_module` event subscriptions, starts or reuses
    /// the delivery node, subscribes to our inbox topic, and dispatches queued outbound sends.
    /// Nothing at all, not even a look at whether a node runs, until the transport is wanted
    /// (`transport_wanted`, or Nearby phones is on): with both off, Names never joins the network
    /// (0.21.18).
    pub fn pump(&self, dir: &Path) {
        if self.ensure_identity(dir).is_err() {
            return;
        }
        let wanted = self.transport_wanted();
        if !wanted && self.lock_state().mesh == Mode::Off {
            return;
        }
        self.drain_events();

        let presence = peer::presence(DELIVERY_MODULE);
        if presence == Presence::Down {
            let mut st = self.lock_state();
            st.conn = ConnState::Disconnected;
            st.starting_until = None;
            st.next_subscribe = None;
            st.made = None;
            st.found = false;
            st.cluster = None;
            st.cluster_asked = false;
            st.network_asked_at = None;
            if !matches!(st.phase, TransportPhase::Idle) {
                st.phase = TransportPhase::Idle;
                st.subscribed_topic = None;
            }
            return;
        }

        self.ensure_subscriptions();
        self.advance_transport();
        self.ask_network();
        self.pump_sends();
        let ready = {
            let st = self.lock_state();
            st.phase == TransportPhase::Ready && !st.other_network()
        };
        // A pass is for this device's own messages: phones served with messages off need none.
        if ready && wanted {
            let main = self.lock_state().main_name.clone();
            rln::pump(&self.rln, main.as_deref());
        }
    }

    /// The messaging pass in plain words (`rln::Rln::status_json`).
    pub fn rln_status(&self) -> Value {
        self.rln.lock().unwrap_or_else(|e| e.into_inner()).status_json()
    }

    /// Retry for the messaging pass (the Messages page's button).
    pub fn rln_retry(&self) {
        rln::retry(&self.rln);
    }

    /// `produce_auth`: the name and device slot Names asked a pass for, if a request is open.
    pub fn rln_take_arm(&self, name: &str) -> Result<(String, u8), String> {
        self.rln.lock().unwrap_or_else(|e| e.into_inner()).take_arm(name)
    }

    /// Subscribes to `delivery_module` events once on the call thread, and spawns a single
    /// lightweight background drainer in production builds so arrivals save while idle.
    fn ensure_subscriptions(&self) {
        {
            let st = self.lock_state();
            if st.events_wired {
                return;
            }
        }
        let mut created = Vec::new();
        for event in DELIVERY_EVENTS {
            match peer::subscribe(DELIVERY_MODULE, event) {
                Ok(sub) => created.push(sub),
                Err(_) => return,
            }
        }
        {
            let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
            *subs = created;
        }
        {
            let mut st = self.lock_state();
            st.events_wired = true;
            #[cfg(not(test))]
            if !st.drain_thread_started {
                st.drain_thread_started = true;
                let state = Arc::clone(&self.state);
                let subs = Arc::clone(&self.subs);
                let _ = std::thread::Builder::new()
                    .name("names-msg-events".to_owned())
                    .spawn(move || loop {
                        std::thread::sleep(Duration::from_millis(150));
                        let mut batch = Vec::new();
                        {
                            let guard = subs.lock().unwrap_or_else(|e| e.into_inner());
                            for sub in guard.iter() {
                                while let Ok(ev) = sub.try_recv() {
                                    batch.push(ev);
                                }
                            }
                        }
                        if !batch.is_empty() {
                            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                            for ev in &batch {
                                st.handle_event(ev);
                            }
                        }
                    });
            }
        }
    }

    /// Asks a node Names didn't make which network it is on: once joined, then every 10 seconds
    /// until its record says.
    fn ask_network(&self) {
        {
            let mut st = self.lock_state();
            let due = st.network_asked_at.is_none_or(|at| at.elapsed() >= STATUS_REFRESH_EVERY);
            if st.phase != TransportPhase::Ready || !st.found || st.cluster.is_some() || !due {
                return;
            }
            st.network_asked_at = Some(Instant::now());
        }
        let state = Arc::clone(&self.state);
        peer::ask(
            DELIVERY_MODULE,
            "getNodeInfo",
            &json!(["ENR"]),
            DELIVERY_QUICK,
            Box::new(move |answer| {
                let enr = answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused));
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.cluster_asked = true;
                st.cluster = enr.ok().and_then(|v| v.as_str().and_then(enr_cluster));
            }),
        );
    }

    fn advance_transport(&self) {
        let (action, topic) = {
            let mut st = self.lock_state();
            let topic = st.identity.as_ref().map(Identity::topic).unwrap_or_default();
            let act = match st.phase {
                TransportPhase::Idle => {
                    st.phase = TransportPhase::Probing;
                    st.conn = ConnState::Connecting;
                    Some("probe")
                }
                TransportPhase::NeedCreate => {
                    st.phase = TransportPhase::Creating;
                    Some("create")
                }
                TransportPhase::NeedStart => {
                    st.phase = TransportPhase::Starting;
                    st.starting_until = Some(Instant::now() + START_GRACE);
                    Some("start")
                }
                TransportPhase::NeedSubscribe => {
                    if topic.is_empty() || st.next_subscribe.is_some_and(|t| Instant::now() < t) {
                        None
                    } else {
                        st.phase = TransportPhase::Subscribing;
                        Some("subscribe")
                    }
                }
                TransportPhase::Ready => {
                    let due = st
                        .last_status_poll
                        .is_none_or(|t| t.elapsed() >= STATUS_REFRESH_EVERY);
                    if due {
                        st.last_status_poll = Some(Instant::now());
                        Some("refresh")
                    } else {
                        None
                    }
                }
                _ => None,
            };
            (act, topic)
        };

        let state = Arc::clone(&self.state);
        match action {
            Some("probe") => {
                // Probe `getConnectionStatus` first: if another app already created the delivery
                // node, this succeeds and we reuse it without calling `createNode` or `start`.
                peer::ask(
                    DELIVERY_MODULE,
                    "getConnectionStatus",
                    &json!([]),
                    DELIVERY_QUICK,
                    Box::new(move |answer| {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        match answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                            Ok(val) => {
                                if let Some(raw) = extract_status_str(&val) {
                                    if let Some(conn) = ConnState::from_delivery_str(&raw) {
                                        st.conn = conn;
                                    }
                                }
                                st.last_error = None;
                                st.last_status_poll = Some(Instant::now());
                                st.found = st.made.is_none();
                                st.phase = TransportPhase::NeedSubscribe;
                            }
                            Err(Failure::Refused(_)) => {
                                // Node not created yet.
                                st.phase = TransportPhase::NeedCreate;
                            }
                            Err(Failure::NotLoaded | Failure::Held | Failure::NoAnswer(_) | Failure::OffThread) => {
                                st.conn = ConnState::Disconnected;
                                st.phase = TransportPhase::Idle;
                            }
                        }
                    }),
                );
            }
            Some("create") => {
                let dir = self.lock_state().dir.clone().unwrap_or_default();
                let (mode, cfg) = match mesh_share::delivery_plan(&dir, &*crate::mesh_world::world()) {
                    Ok(plan) => plan,
                    Err(why) => {
                        let mut st = self.lock_state();
                        st.last_error = Some(why);
                        st.phase = TransportPhase::Idle;
                        return;
                    }
                };
                peer::ask(
                    DELIVERY_MODULE,
                    "createNode",
                    &json!([cfg]),
                    DELIVERY_QUICK,
                    Box::new(move |answer| {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        match answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                            Ok(_) => {
                                st.last_error = None;
                                st.made = Some(mode);
                                st.found = false;
                                st.phase = TransportPhase::NeedStart;
                            }
                            Err(Failure::Refused(why)) if already_exists_msg(&why) => {
                                st.last_error = None;
                                st.found = st.made.is_none();
                                st.phase = TransportPhase::NeedStart;
                            }
                            Err(err) => {
                                st.last_error = Some(failure_text(&err));
                                st.phase = TransportPhase::Idle;
                            }
                        }
                    }),
                );
            }
            Some("start") => {
                peer::ask(
                    DELIVERY_MODULE,
                    "start",
                    &json!([]),
                    DELIVERY_QUICK,
                    Box::new(move |answer| {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        match answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                            Ok(_) => {
                                st.last_error = None;
                                st.phase = TransportPhase::NeedSubscribe;
                            }
                            Err(Failure::Refused(why)) if already_exists_msg(&why) => {
                                st.last_error = None;
                                st.phase = TransportPhase::NeedSubscribe;
                            }
                            Err(Failure::Refused(why)) if start_busy_msg(&why) => {
                                st.last_error = None;
                                st.starting_until = Some(Instant::now() + START_BUSY_GRACE);
                                st.next_subscribe = Some(Instant::now() + START_POLL);
                                st.phase = TransportPhase::NeedSubscribe;
                            }
                            Err(err) => {
                                st.last_error = Some(failure_text(&err));
                                st.phase = TransportPhase::Idle;
                            }
                        }
                    }),
                );
            }
            Some("subscribe") => {
                let topic_clone = topic.clone();
                peer::ask(
                    DELIVERY_MODULE,
                    "subscribe",
                    &json!([topic]),
                    DELIVERY_QUICK,
                    Box::new(move |answer| {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        match answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                            Ok(_) => {
                                st.subscribed_topic = Some(topic_clone);
                                st.last_error = None;
                                st.starting_until = None;
                                st.next_subscribe = None;
                                st.phase = TransportPhase::Ready;
                            }
                            Err(Failure::Refused(why))
                                if why.to_ascii_lowercase().contains("not started")
                                    || why.to_ascii_lowercase().contains("not running") =>
                            {
                                let now = Instant::now();
                                let until = *st.starting_until.get_or_insert(now + START_BUSY_GRACE);
                                if now < until {
                                    st.next_subscribe = Some(now + START_POLL);
                                    st.phase = TransportPhase::NeedSubscribe;
                                } else {
                                    st.last_error = Some(text::clean_remote(&why, 240));
                                    st.starting_until = None;
                                    st.phase = TransportPhase::NeedStart;
                                }
                            }
                            Err(err) => {
                                st.last_error = Some(failure_text(&err));
                                st.phase = TransportPhase::NeedSubscribe;
                            }
                        }
                    }),
                );
            }
            Some("refresh") => {
                peer::ask(
                    DELIVERY_MODULE,
                    "getConnectionStatus",
                    &json!([]),
                    DELIVERY_QUICK,
                    Box::new(move |answer| {
                        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                        if let Ok(val) = answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                            if let Some(raw) = extract_status_str(&val) {
                                if let Some(conn) = ConnState::from_delivery_str(&raw) {
                                    st.conn = conn;
                                }
                            }
                        }
                    }),
                );
            }
            _ => {}
        }
    }

    fn pump_sends(&self) {
        let now = now_ms();
        let next_send = {
            let mut st = self.lock_state();
            // Fail any in-flight sends whose delivery event never arrived past SEND_WAIT_MS.
            let mut timed_out = false;
            for msg in &mut st.store.messages {
                if msg.direction == "out"
                    && msg.state == "waiting"
                    && msg.request_id.is_some()
                    && msg.sent_dispatched_at.is_some_and(|t| now.saturating_sub(t) >= SEND_WAIT_MS)
                {
                    msg.state = "failed".to_owned();
                    msg.error = Some("Timed out waiting for the messaging network.".to_owned());
                    msg.request_id = None;
                    msg.sent_dispatched_at = None;
                    timed_out = true;
                }
            }
            if timed_out {
                st.save_store();
            }
            st.control_out.retain(|c| {
                now.saturating_sub(c.made) < CONTROL_KEEP_MS && (c.request_id.is_none() || now.saturating_sub(c.dispatched_at) < SEND_WAIT_MS)
            });

            // Not gated on the connection status: liblogosdelivery reports "Disconnected" while it has relay peers and
            // its messages propagate (seen 2026-12-04 on the Mini and the phone), so a reply sat waiting for ever. A send
            // it can't make ends in messageError, which marks the message "Not sent" with Retry.
            if st.phase != TransportPhase::Ready || st.in_flight_msg_id.is_some() {
                return;
            }
            // A node another app made: a send waits until its network is known to be ours (a record
            // that names none, or an engine that gives none, holds nothing back).
            if st.other_network() || (st.found && !st.cluster_asked) {
                return;
            }
            // RLN on and no usable messaging pass yet: a send would only fail, so it waits (0.21.19).
            if self.rln.lock().unwrap_or_else(|e| e.into_inner()).holds_sends() {
                return;
            }
            if st.last_send_at.is_some_and(|t| t.elapsed() < SEND_GAP) {
                return;
            }
            let control = st.control_out.iter().find(|c| c.request_id.is_none()).map(|c| (c.id.clone(), c.topic.clone(), c.payload.clone()));
            let message = st
                .store
                .messages
                .iter()
                .find(|m| {
                    m.direction == "out"
                        && m.state == "waiting"
                        && m.request_id.is_none()
                        && m.to_topic.is_some()
                        && m.payload_b64.is_some()
                })
                .map(|m| (m.id.clone(), m.to_topic.clone().unwrap(), m.payload_b64.clone().unwrap()));
            // One at a time and in turns, so neither keeps the other waiting.
            let next = match (control, message) {
                (Some(control), message) if message.is_none() || !st.control_last => Some(Outgoing::Control(control)),
                (_, message) => message.map(Outgoing::Message),
            };
            if let Some(next) = &next {
                let id = match next {
                    Outgoing::Control((id, _, _)) => id,
                    Outgoing::Message((id, _, _)) => id,
                };
                st.in_flight_msg_id = Some(id.clone());
                st.last_send_at = Some(Instant::now());
                st.control_last = matches!(next, Outgoing::Control(_));
            }
            next
        };

        let (msg_id, topic, payload_b64) = match next_send {
            Some(Outgoing::Message(message)) => message,
            Some(Outgoing::Control((id, topic, payload))) => return self.dispatch_control(id, topic, payload),
            None => return,
        };
        let Ok(payload_bytes) = BASE64.decode(&payload_b64) else {
            let mut st = self.lock_state();
            st.in_flight_msg_id = None;
            if let Some(m) = st.store.messages.iter_mut().find(|m| m.id == msg_id) {
                m.state = "failed".to_owned();
                m.error = Some("Stored message payload was corrupted.".to_owned());
            }
            st.save_store();
            return;
        };

        let encoded_payload = logos_rust_sdk::bytes::encode(&payload_bytes);
        let state = Arc::clone(&self.state);
        peer::ask(
            DELIVERY_MODULE,
            "send",
            &json!([topic, encoded_payload]),
            DELIVERY_SEND_TIMEOUT,
            Box::new(move |answer| {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.in_flight_msg_id = None;
                let mut dirty = false;
                match answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                    Ok(val) => {
                        let req_id = extract_request_id(&val);
                        if let Some(m) = st.store.messages.iter_mut().find(|m| m.id == msg_id) {
                            if m.state == "waiting" {
                                if let Some(req_id) = req_id {
                                    m.request_id = Some(req_id);
                                    m.sent_dispatched_at = Some(now_ms());
                                } else {
                                    // Delivery module accepted send without returning a requestId.
                                    m.state = "sent".to_owned();
                                    m.error = None;
                                    m.payload_b64 = None;
                                    m.to_topic = None;
                                }
                                dirty = true;
                            }
                        }
                    }
                    Err(Failure::Refused(why)) => {
                        if let Some(m) = st.store.messages.iter_mut().find(|m| m.id == msg_id) {
                            m.state = "failed".to_owned();
                            m.error = Some(rln::plain_send_error(&why).unwrap_or_else(|| text::clean_remote(&why, 240)));
                            m.request_id = None;
                            dirty = true;
                        }
                    }
                    Err(Failure::NotLoaded | Failure::Held | Failure::NoAnswer(_) | Failure::OffThread) => {
                        // Keep queued as "waiting" so it retries once the network is back.
                    }
                }
                if dirty {
                    st.save_store();
                }
            }),
        );
    }

    fn dispatch_control(&self, id: String, topic: String, payload: Vec<u8>) {
        let state = Arc::clone(&self.state);
        peer::ask(
            DELIVERY_MODULE,
            "send",
            &json!([topic, logos_rust_sdk::bytes::encode(&payload)]),
            DELIVERY_SEND_TIMEOUT,
            Box::new(move |answer| {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.in_flight_msg_id = None;
                let Some(at) = st.control_out.iter().position(|c| c.id == id) else { return };
                match answer.and_then(|v| unwrap_delivery_result(&v).map_err(Failure::Refused)) {
                    Ok(val) => match extract_request_id(&val) {
                        Some(req_id) => {
                            st.control_out[at].request_id = Some(req_id);
                            st.control_out[at].dispatched_at = now_ms();
                        }
                        None => {
                            st.control_out.remove(at);
                        }
                    },
                    Err(Failure::Refused(_)) => {
                        st.control_out[at].tries += 1;
                        if st.control_out[at].tries >= CONTROL_TRIES {
                            st.control_out.remove(at);
                        }
                    }
                    // No answer: kept, and tried again once the network is back.
                    Err(_) => {}
                }
            }),
        );
    }

    // ── Public module method implementations ────────────────────────────

    pub fn status(
        &self,
        dir: &Path,
        main_name: Option<&str>,
        main_msg: Option<&str>,
        main_pq_ok: bool,
        main_checking: bool,
    ) -> Result<Value, String> {
        let identity = self.ensure_identity(dir)?;
        let addr = identity.public_hex();
        let main_canon = main_msg
            .and_then(msg_crypto::parse_msg_address)
            .map(|b| registry::hex(&b));
        let turned_on = main_name.is_some()
            && main_canon.as_deref() == Some(addr.as_str())
            && (identity.mlkem_ek().is_none() || main_pq_ok);
        self.note_messages_on(turned_on, main_canon.as_deref());
        // The free messaging pass is signed for by the main name's holder (any held main name will do).
        self.lock_state().main_name = main_name.map(str::to_owned);
        self.pump(dir);
        let presence = peer::presence(DELIVERY_MODULE);
        let st = self.lock_state();
        let topic = identity.topic();
        let unread_total: usize = st.store.conversations.values().map(|c| c.unread).sum();
        Ok(json!({
            "state": st.ui_network_state(presence),
            "connection": st.conn.raw_label(),
            "subscribed": st.subscribed_topic.as_deref() == Some(topic.as_str()),
            "address": addr,
            "short_address": msg_crypto::short_fp(&addr),
            "share_address": format!("msg:{addr}"),
            "topic": topic,
            "main_name": main_name,
            "main_msg": main_canon,
            "main_checking": main_checking,
            "turned_on": turned_on,
            // Whether this session has joined (or may join) the delivery network (0.21.18).
            "transport_wanted": st.transport_wanted,
            "unread_total": unread_total,
            "error": st.last_error,
            // Whether Basecamp's messaging module answers at all, so "Offline" can say why (0.21.6).
            "presence": match presence { peer::Presence::Up => "up", peer::Presence::Down => "down", peer::Presence::Unknown => "unknown" },
            // This computer's messaging pass (RLN membership): Active / In progress / Needs funds / Refused (0.21.19).
            "rln": self.rln_status(),
        }))
    }

    /// Names of unpinned incoming conversations so the caller can lazily check them on chain.
    pub fn unpinned_named_peers(&self, dir: &Path) -> Vec<String> {
        if self.ensure_identity(dir).is_err() {
            return Vec::new();
        }
        let st = self.lock_state();
        st.store
            .conversations
            .values()
            .filter_map(|c| {
                let name = c.peer_name.as_deref()?;
                if st.store.pins.contains_key(name) {
                    None
                } else {
                    Some(name.to_owned())
                }
            })
            .take(8)
            .collect()
    }

    /// Applies an on-chain lookup result for an unpinned incoming named peer: if its on-chain
    /// `msg` address matches an authentic incoming message from that name, pins `(msg, sha256(ek))`
    /// on first contact and marks matching authentic messages verified.
    pub fn apply_peer_lookup(&self, name: &str, lookup: &NameLookup) {
        let NameLookup::Address {
            address: chain_addr,
            pq_ek,
        } = lookup
        else {
            return;
        };
        let mut st = self.lock_state();
        if st.store.pins.contains_key(name) {
            return;
        }
        let convo_id = format!("d:{name}");
        let has_matching = st.store.messages.iter().any(|m| {
            m.conversation_id == convo_id
                && m.direction == "in"
                && m.authentic
                && m.from_key == *chain_addr
        });
        if !has_matching {
            return;
        }
        st.store.pins.insert(
            name.to_owned(),
            PinRecord {
                address: chain_addr.clone(),
                pq_hash: pq_ek.as_ref().map(msg_crypto::ek_sha256_hex),
                pinned_at: now_ms(),
                changed_to: None,
                changed_to_pq_hash: None,
                changed: false,
            },
        );
        let mut last_verified_in_ver: Option<u8> = None;
        for m in &mut st.store.messages {
            if m.conversation_id == convo_id
                && m.direction == "in"
                && m.authentic
                && m.from_key == *chain_addr
            {
                m.verified = true;
                last_verified_in_ver = Some(m.version);
            }
        }
        if let Some(convo) = st.store.conversations.get_mut(&convo_id) {
            convo.peer_address = Some(chain_addr.clone());
            if let Some(ver) = last_verified_in_ver {
                convo.last_in_version = Some(ver);
            }
        }
        st.save_store();
    }

    pub fn conversations(&self, dir: &Path) -> Result<Value, String> {
        let _ = self.ensure_identity(dir)?;
        self.want_transport();
        self.pump(dir);
        let st = self.lock_state();
        let mut rows: Vec<(&Conversation, Option<&StoredMessage>, usize, usize)> = st
            .store
            .conversations
            .values()
            .map(|c| {
                let mut last: Option<&StoredMessage> = None;
                let mut count = 0usize;
                let mut unverified = 0usize;
                for m in &st.store.messages {
                    if m.conversation_id == c.id {
                        count += 1;
                        if m.direction == "in" && !m.verified {
                            unverified += 1;
                        }
                        last = Some(m);
                    }
                }
                (c, last, count, unverified)
            })
            .collect();
        rows.sort_by(|a, b| b.0.last_activity_ms.cmp(&a.0.last_activity_ms).then_with(|| a.0.id.cmp(&b.0.id)));
        let list: Vec<Value> = rows
            .into_iter()
            .map(|(c, last, count, unverified)| conversation_json(c, &st.store.pins, last, count, unverified))
            .collect();
        Ok(Value::Array(list))
    }

    pub fn read(&self, dir: &Path, conversation_id: &str) -> Result<Value, String> {
        let _ = self.ensure_identity(dir)?;
        self.want_transport();
        self.pump(dir);
        let cid = conversation_id.trim();
        if cid.is_empty() {
            return Err("Choose a conversation.".to_owned());
        }
        let st = self.lock_state();
        let convo = st
            .store
            .conversations
            .get(cid)
            .ok_or_else(|| "Conversation not found.".to_owned())?;
        let mut msgs = Vec::new();
        let mut unverified = 0usize;
        let mut last: Option<&StoredMessage> = None;
        for m in &st.store.messages {
            if m.conversation_id == cid {
                if m.direction == "in" && !m.verified {
                    unverified += 1;
                }
                last = Some(m);
                msgs.push(message_json(m));
            }
        }
        Ok(json!({
            "conversation": conversation_json(convo, &st.store.pins, last, msgs.len(), unverified),
            "messages": msgs,
        }))
    }

    pub fn mark_read(&self, dir: &Path, conversation_id: &str) -> Result<Value, String> {
        let _ = self.ensure_identity(dir)?;
        let cid = conversation_id.trim();
        if cid.is_empty() {
            return Err("Choose a conversation.".to_owned());
        }
        let mut st = self.lock_state();
        let convo = st
            .store
            .conversations
            .get_mut(cid)
            .ok_or_else(|| "Conversation not found.".to_owned())?;
        if convo.unread != 0 {
            convo.unread = 0;
            st.save_store();
        }
        Ok(json!({ "conversation_id": cid, "unread": 0 }))
    }

    /// Starts or opens a conversation with `to` (LNS name or messaging address), resolving
    /// LNS names on chain, pinning on first contact, and flagging changed addresses.
    pub fn start_chat(
        &self,
        dir: &Path,
        to: &str,
        mut resolve: impl FnMut(&str) -> Result<NameLookup, String>,
    ) -> Result<Value, String> {
        let _ = self.ensure_identity(dir)?;
        self.want_transport();
        self.pump(dir);
        let target = parse_target(to)?;
        let now = now_ms();
        match target {
            Target::Address(addr) => {
                let cid = format!("k:{addr}");
                let mut st = self.lock_state();
                st.store.ensure_conversation(&cid, None, Some(&addr), now);
                st.save_store();
                let convo = st.store.conversations.get(&cid).unwrap();
                Ok(json!({
                    "conversation_id": cid,
                    "conversation": conversation_json(convo, &st.store.pins, None, 0, 0),
                }))
            }
            Target::Name(name) => {
                let (chain_addr, pq_ek) = match resolve(&name)? {
                    NameLookup::NotRegistered => return Err(format!("{name} isn't registered")),
                    NameLookup::NoMsgEntry => return Err(format!("{name} hasn't turned on messages")),
                    NameLookup::Address { address, pq_ek } => (address, pq_ek),
                };
                let chain_pq_hash = pq_ek.as_ref().map(msg_crypto::ek_sha256_hex);
                let cid = format!("d:{name}");
                let mut st = self.lock_state();
                let mut address_changed = false;
                if let Some(pin) = st.store.pins.get_mut(&name) {
                    if !pin.matches(&chain_addr, chain_pq_hash.as_deref()) {
                        pin.mark_changed(chain_addr.clone(), chain_pq_hash);
                        address_changed = true;
                    } else {
                        pin.clear_changed();
                    }
                } else {
                    st.store.pins.insert(
                        name.clone(),
                        PinRecord {
                            address: chain_addr.clone(),
                            pq_hash: chain_pq_hash,
                            pinned_at: now,
                            changed_to: None,
                            changed_to_pq_hash: None,
                            changed: false,
                        },
                    );
                }
                let pinned_addr = st.store.pins.get(&name).map(|p| p.address.clone());
                st.store.ensure_conversation(&cid, Some(&name), pinned_addr.as_deref(), now);
                st.save_store();
                let convo = st.store.conversations.get(&cid).unwrap();
                let count = st.store.messages.iter().filter(|m| m.conversation_id == cid).count();
                let last = st.store.messages.iter().rev().find(|m| m.conversation_id == cid);
                let unverified = st.store.messages.iter().filter(|m| m.conversation_id == cid && m.direction == "in" && !m.verified).count();
                Ok(json!({
                    "conversation_id": cid,
                    "address_changed": address_changed,
                    "conversation": conversation_json(convo, &st.store.pins, last, count, unverified),
                }))
            }
        }
    }

    /// Seals and queues a Names Messages message (v2 when the recipient publishes a valid v2 key,
    /// else v1) to `to` (LNS name or messaging address).
    /// Enforces pinning on `(msg, sha256(ek))`: stops sending if either changed.
    pub fn send(
        &self,
        dir: &Path,
        to: &str,
        text: &str,
        main_name: Option<&str>,
        mut resolve: impl FnMut(&str) -> Result<NameLookup, String>,
    ) -> Result<Value, String> {
        let identity = self.ensure_identity(dir)?;
        self.want_transport();
        self.pump(dir);

        if text.trim().is_empty() {
            return Err("Enter a message to send.".to_owned());
        }
        if text.encode_utf16().count() > msg_crypto::MAX_TEXT {
            return Err(format!("Messages are at most {} characters.", msg_crypto::MAX_TEXT));
        }

        let target = parse_target(to)?;
        let now = now_ms();
        let (convo_id, peer_name, target_addr_hex, target_pq_ek) = match target {
            Target::Address(addr) => (format!("k:{addr}"), None, addr, None),
            Target::Name(name) => {
                let (chain_addr, pq_ek) = match resolve(&name)? {
                    NameLookup::NotRegistered => return Err(format!("{name} isn't registered")),
                    NameLookup::NoMsgEntry => return Err(format!("{name} hasn't turned on messages")),
                    NameLookup::Address { address, pq_ek } => (address, pq_ek),
                };
                let chain_pq_hash = pq_ek.as_ref().map(msg_crypto::ek_sha256_hex);
                let mut st = self.lock_state();
                if let Some(pin) = st.store.pins.get_mut(&name) {
                    if !pin.matches(&chain_addr, chain_pq_hash.as_deref()) {
                        pin.mark_changed(chain_addr.clone(), chain_pq_hash);
                        let cid = format!("d:{name}");
                        let pinned = pin.address.clone();
                        st.store.ensure_conversation(&cid, Some(&name), Some(&pinned), now);
                        st.save_store();
                        return Err(format!(
                            "{name}'s messaging address changed. Accept the new address before sending."
                        ));
                    }
                    pin.clear_changed();
                } else {
                    st.store.pins.insert(
                        name.clone(),
                        PinRecord {
                            address: chain_addr.clone(),
                            pq_hash: chain_pq_hash,
                            pinned_at: now,
                            changed_to: None,
                            changed_to_pq_hash: None,
                            changed: false,
                        },
                    );
                }
                (format!("d:{name}"), Some(name), chain_addr, pq_ek)
            }
        };

        let to_bytes = msg_crypto::parse_hex32(&target_addr_hex)
            .ok_or_else(|| "Invalid recipient messaging address.".to_owned())?;
        let from_field = main_name
            .filter(|n| msg_crypto::is_valid_from(n))
            .map(str::to_owned)
            .unwrap_or_else(|| msg_crypto::nameless_from(identity.public()));

        let (wire, wire_version) = if let Some(ek) = target_pq_ek {
            (
                msg_crypto::seal_v2_padded(&to_bytes, &ek, &from_field, identity.secret(), text, now)?,
                msg_crypto::MSG_VERSION_V2,
            )
        } else {
            (
                msg_crypto::seal_padded(&to_bytes, &from_field, identity.secret(), text, now)?,
                msg_crypto::MSG_VERSION,
            )
        };
        let to_topic = msg_crypto::inbox_topic(&to_bytes);
        let payload_b64 = BASE64.encode(&wire);

        let stored = {
            let mut st = self.lock_state();
            let convo = st.store
                .ensure_conversation(&convo_id, peer_name.as_deref(), Some(&target_addr_hex), now);
            convo.last_out_version = Some(wire_version);
            let msg_id = st.store.next_id();
            let msg = StoredMessage {
                id: msg_id,
                conversation_id: convo_id.clone(),
                direction: "out".to_owned(),
                from: from_field,
                from_key: identity.public_hex(),
                text: text.to_owned(),
                ts: now,
                received_at: now,
                version: wire_version,
                authentic: true,
                verified: true,
                source: None,
                state: "waiting".to_owned(),
                error: None,
                request_id: None,
                message_hash: None,
                to_topic: Some(to_topic),
                payload_b64: Some(payload_b64),
                sent_dispatched_at: None,
            };
            st.store.messages.push(msg.clone());
            st.store.enforce_cap();
            st.save_store();
            msg
        };

        // Immediately attempt delivery if transport is ready and online.
        self.pump_sends();
        self.drain_events();

        let latest = {
            let st = self.lock_state();
            st.store
                .messages
                .iter()
                .find(|m| m.id == stored.id)
                .map(message_json)
                .unwrap_or_else(|| message_json(&stored))
        };
        Ok(json!({
            "conversation_id": convo_id,
            "message": latest,
        }))
    }

    /// Re-queues a failed outgoing message by its id.
    pub fn retry(&self, dir: &Path, message_id: &str) -> Result<Value, String> {
        self.retry_with(dir, message_id, |_| {
            Err("couldn't read the recipient's post-quantum messaging key; try again".to_owned())
        })
    }

    /// Re-queues a failed outgoing message by its id, re-sealing it to the contact's accepted
    /// messaging key when the stored ciphertext is missing or was sealed to an earlier key.
    pub fn retry_with(
        &self,
        dir: &Path,
        message_id: &str,
        mut resolve: impl FnMut(&str) -> Result<NameLookup, String>,
    ) -> Result<Value, String> {
        let identity = self.ensure_identity(dir)?;
        // 0.21.18: using Messages (a Retry) is what starts the transport.
        self.want_transport();
        self.pump(dir);
        let id = message_id.trim();

        let reseal_job = {
            let st = self.lock_state();
            let msg = st
                .store
                .messages
                .iter()
                .find(|m| m.id == id && m.direction == "out")
                .ok_or_else(|| "Message not found.".to_owned())?;
            if msg.state != "failed" {
                return Ok(
                    json!({ "conversation_id": msg.conversation_id, "message": message_json(msg) }),
                );
            }
            if let Some(name) = msg.conversation_id.strip_prefix("d:") {
                if let Some(pin) = st.store.pins.get(name) {
                    if pin.changed {
                        return Err(format!(
                            "{name}'s messaging address changed. Accept the new address before sending."
                        ));
                    }
                    let expected_topic =
                        msg_crypto::parse_hex32(&pin.address).map(|b| msg_crypto::inbox_topic(&b));
                    let version_mismatch =
                        pin.pq_hash.is_some() != (msg.version == msg_crypto::MSG_VERSION_V2);
                    if msg.payload_b64.is_none()
                        || msg.to_topic != expected_topic
                        || version_mismatch
                    {
                        Some((
                            name.to_owned(),
                            pin.clone(),
                            msg.from.clone(),
                            msg.text.clone(),
                            msg.ts,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };

        let resealed = if let Some((name, pin, from, text, ts)) = reseal_job {
            let pq_ek = if let Some(expected_hash) = pin.pq_hash.as_deref() {
                match resolve(&name)? {
                    NameLookup::Address {
                        address,
                        pq_ek: Some(ek),
                    } if address == pin.address
                        && msg_crypto::ek_sha256_hex(&ek) == expected_hash =>
                    {
                        Some(ek)
                    }
                    NameLookup::Address { .. } => {
                        return Err(format!(
                            "{name}'s messaging address changed. Accept the new address before sending."
                        ));
                    }
                    NameLookup::NotRegistered => return Err(format!("{name} isn't registered")),
                    NameLookup::NoMsgEntry => {
                        return Err(format!("{name} hasn't turned on messages"))
                    }
                }
            } else {
                None
            };
            Some(seal_outgoing(
                &identity,
                &pin.address,
                pq_ek.as_ref(),
                &from,
                &text,
                ts,
            )?)
        } else {
            None
        };

        let convo_id = {
            let mut st = self.lock_state();
            // Refuse retry if the conversation's pinned name has an unaccepted address change.
            let target_cid = st
                .store
                .messages
                .iter()
                .find(|m| m.id == id && m.direction == "out")
                .map(|m| m.conversation_id.clone())
                .ok_or_else(|| "Message not found.".to_owned())?;
            if let Some(name) = target_cid.strip_prefix("d:") {
                if st.store.pins.get(name).is_some_and(|p| p.changed) {
                    return Err(format!(
                        "{name}'s messaging address changed. Accept the new address before sending."
                    ));
                }
            }
            let new_version = {
                let msg = st
                    .store
                    .messages
                    .iter_mut()
                    .find(|m| m.id == id && m.direction == "out")
                    .ok_or_else(|| "Message not found.".to_owned())?;
                if msg.state != "failed" {
                    return Ok(
                        json!({ "conversation_id": target_cid, "message": message_json(msg) }),
                    );
                }
                let mut new_version = None;
                if let Some((to_topic, payload_b64, version)) = resealed {
                    msg.to_topic = Some(to_topic);
                    msg.payload_b64 = Some(payload_b64);
                    msg.version = version;
                    new_version = Some(version);
                }
                if msg.payload_b64.is_none() || msg.to_topic.is_none() {
                    return Err("This message can't be retried; send it again.".to_owned());
                }
                msg.state = "waiting".to_owned();
                msg.error = None;
                msg.request_id = None;
                msg.sent_dispatched_at = None;
                new_version
            };
            if let Some(version) = new_version {
                if let Some(convo) = st.store.conversations.get_mut(&target_cid) {
                    convo.last_out_version = Some(version);
                }
            }
            st.save_store();
            target_cid
        };
        self.pump_sends();
        self.drain_events();
        let st = self.lock_state();
        let latest = st
            .store
            .messages
            .iter()
            .find(|m| m.id == id)
            .map(message_json)
            .ok_or_else(|| "Message not found.".to_owned())?;
        Ok(json!({ "conversation_id": convo_id, "message": latest }))
    }

    /// Accepts a pinned LNS name's changed messaging address (or post-quantum key), updating the
    /// pin, re-sealing any unsent/failed messages to the new key, and allowing sending to resume.
    pub fn accept_address(
        &self,
        dir: &Path,
        name: &str,
        mut resolve: impl FnMut(&str) -> Result<NameLookup, String>,
    ) -> Result<Value, String> {
        let identity = self.ensure_identity(dir)?;
        let name = registry::parse_name(name)?;
        let resolved = match resolve(&name) {
            Ok(NameLookup::Address { address, pq_ek }) => {
                let pq_hash = pq_ek.as_ref().map(msg_crypto::ek_sha256_hex);
                Some((address, pq_ek, pq_hash))
            }
            Ok(NameLookup::NotRegistered) => return Err(format!("{name} isn't registered")),
            Ok(NameLookup::NoMsgEntry) => return Err(format!("{name} hasn't turned on messages")),
            Err(why) => {
                // If the chain is briefly unreachable but we already recorded a change, accept it.
                let st = self.lock_state();
                match st.store.pins.get(&name).filter(|p| p.changed) {
                    Some(pin) => Some((
                        pin.changed_to.clone().unwrap_or_else(|| pin.address.clone()),
                        None,
                        pin.changed_to_pq_hash.clone(),
                    )),
                    None => return Err(why),
                }
            }
        };
        let (new_addr, new_pq_ek, new_pq_hash) =
            resolved.ok_or_else(|| format!("{name} hasn't turned on messages"))?;
        let mut st = self.lock_state();
        st.store.pins.insert(
            name.clone(),
            PinRecord {
                address: new_addr.clone(),
                pq_hash: new_pq_hash.clone(),
                pinned_at: now_ms(),
                changed_to: None,
                changed_to_pq_hash: None,
                changed: false,
            },
        );
        let cid = format!("d:{name}");
        let mut resealed_version = None;
        for m in st.store.messages.iter_mut() {
            if m.conversation_id != cid
                || m.direction != "out"
                || !matches!(m.state.as_str(), "waiting" | "failed")
            {
                continue;
            }
            if new_pq_ek.is_some() || new_pq_hash.is_none() {
                match seal_outgoing(
                    &identity,
                    &new_addr,
                    new_pq_ek.as_ref(),
                    &m.from,
                    &m.text,
                    m.ts,
                ) {
                    Ok((to_topic, payload_b64, version)) => {
                        m.to_topic = Some(to_topic);
                        m.payload_b64 = Some(payload_b64);
                        m.version = version;
                        resealed_version = Some(version);
                        continue;
                    }
                    Err(_) => {}
                }
            }
            // Could not re-seal yet (e.g. offline PQ accept): drop the stale ciphertext so it
            // can never be sent to the old key; Retry will re-seal once the key is read.
            m.to_topic = None;
            m.payload_b64 = None;
            if m.state == "waiting" {
                m.state = "failed".to_owned();
                m.error =
                    Some("Recipient's messaging key changed; retry to re-encrypt.".to_owned());
            }
        }
        if let Some(convo) = st.store.conversations.get_mut(&cid) {
            convo.peer_address = Some(new_addr.clone());
            if let Some(version) = resealed_version {
                convo.last_out_version = Some(version);
            }
        }
        st.save_store();
        Ok(json!({
            "name": name,
            "address": new_addr,
            "short_address": msg_crypto::short_fp(&new_addr),
        }))
    }
}

fn seal_outgoing(
    identity: &Identity,
    to_addr_hex: &str,
    pq_ek: Option<&[u8; msg_crypto::MLKEM_EK_LEN]>,
    from_field: &str,
    text: &str,
    ts: u64,
) -> Result<(String, String, u8), String> {
    let to_bytes = msg_crypto::parse_hex32(to_addr_hex)
        .ok_or_else(|| "Invalid recipient messaging address.".to_owned())?;
    let (wire, wire_version) = if let Some(ek) = pq_ek {
        (
            msg_crypto::seal_v2_padded(&to_bytes, ek, from_field, identity.secret(), text, ts)?,
            msg_crypto::MSG_VERSION_V2,
        )
    } else {
        (
            msg_crypto::seal_padded(&to_bytes, from_field, identity.secret(), text, ts)?,
            msg_crypto::MSG_VERSION,
        )
    };
    Ok((
        msg_crypto::inbox_topic(&to_bytes),
        BASE64.encode(&wire),
        wire_version,
    ))
}

// ── JSON formatting helpers ─────────────────────────────────────────────

fn conversation_json(
    c: &Conversation,
    pins: &BTreeMap<String, PinRecord>,
    last: Option<&StoredMessage>,
    message_count: usize,
    unverified_count: usize,
) -> Value {
    let pin = c.peer_name.as_deref().and_then(|n| pins.get(n));
    let address_changed = pin.is_some_and(|p| p.changed);
    let changed_to = pin.filter(|p| p.changed).and_then(|p| p.changed_to.clone());
    let addr = pin
        .map(|p| p.address.as_str())
        .or(c.peer_address.as_deref())
        .or_else(|| c.id.strip_prefix("k:"));
    json!({
        "id": c.id,
        "name": c.peer_name,
        "address": addr,
        "short_address": addr.map(msg_crypto::short_fp),
        "preview": last.map(|m| m.text.as_str()).unwrap_or(""),
        "last_activity_ms": c.last_activity_ms,
        "unread": c.unread,
        "message_count": message_count,
        "address_changed": address_changed,
        "changed_to": changed_to,
        "changed_to_short": changed_to.as_deref().map(msg_crypto::short_fp),
        "unverified_count": unverified_count,
        "pq": c.is_pq(),
    })
}

fn message_json(m: &StoredMessage) -> Value {
    json!({
        "id": m.id,
        "conversation_id": m.conversation_id,
        "direction": m.direction,
        "from": m.from,
        "from_key": m.from_key,
        "text": m.text,
        "ts": m.ts,
        "version": m.version,
        "verified": m.verified,
        "state": m.state,
        "error": m.error,
        "source": m.source,
    })
}

// ── File I/O (atomic 0600 via cli::write_private) ───────────────────────

fn load_or_create_identity(dir: &Path) -> Result<Identity, String> {
    let path = dir.join(KEY_FILE);
    if path.exists() {
        let raw = std::fs::read_to_string(&path)
            .map_err(|_| "could not read the messaging key file".to_owned())?;
        let doc: Value = serde_json::from_str(&raw)
            .map_err(|_| "the messaging key file is unreadable; not replacing it".to_owned())?;
        return parse_identity_json(&doc);
    }
    let identity = msg_crypto::new_identity()?;
    let seed = identity.seed().expect("new identity always has a seed");
    let doc = json!({
        "version": 2,
        "seed": registry::hex(seed),
        "secret": registry::hex(identity.secret()),
        "public": identity.public_hex(),
        "created": now_secs(),
    });
    cli::write_private(&path, doc.to_string().as_bytes())
        .map_err(|e| format!("could not save the messaging key: {e}"))?;
    Ok(identity)
}

fn parse_identity_json(doc: &Value) -> Result<Identity, String> {
    let secret = doc["secret"]
        .as_str()
        .and_then(msg_crypto::parse_hex32)
        .ok_or_else(|| "the messaging key file is malformed; not replacing it".to_owned())?;
    let public = doc["public"]
        .as_str()
        .and_then(msg_crypto::parse_hex32)
        .ok_or_else(|| "the messaging key file is malformed; not replacing it".to_owned())?;
    if let Some(seed_str) = doc["seed"].as_str() {
        let seed = msg_crypto::parse_hex32(seed_str)
            .ok_or_else(|| "the messaging key seed is malformed; not replacing it".to_owned())?;
        let id = msg_crypto::identity_from_seed(seed)?;
        if *id.secret() != secret || id.public_hex() != registry::hex(&msg_crypto::canon_key(&public)) {
            return Err("the messaging key file does not match its seed; not replacing it".to_owned());
        }
        return Ok(id);
    }
    msg_crypto::identity_from_x25519(secret, &public)
}

fn load_store(dir: &Path, identity: &Identity) -> MsgStore {
    let path = dir.join(STORE_FILE);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return MsgStore::default();
    };
    let key = msg_crypto::store_key(identity.secret());
    let parsed = serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|doc| doc["blob"].as_str().map(str::to_owned))
        .and_then(|blob| msg_crypto::decrypt_blob(&key, "store", &blob))
        .and_then(|plain| MsgStore::from_json(&plain));
    match parsed {
        Some(store) => store,
        None => {
            // Keep an unreadable store aside rather than silently overwriting it.
            let aside = dir.join(format!("{STORE_FILE}.unreadable-{}", now_secs()));
            let _ = std::fs::rename(&path, &aside);
            MsgStore::default()
        }
    }
}

// ── delivery_module reply & event parsing helpers ───────────────────────

fn unwrap_delivery_result(val: &Value) -> Result<Value, String> {
    if let Some(obj) = val.as_object() {
        if obj.get("ok") == Some(&Value::Bool(false)) || obj.get("success") == Some(&Value::Bool(false)) {
            let err = obj
                .get("error")
                .or_else(|| obj.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("delivery_module refused the call");
            return Err(err.to_owned());
        }
        if let Some(inner) = obj.get("value").or_else(|| obj.get("result")) {
            if !inner.is_null() {
                return Ok(inner.clone());
            }
        }
    }
    Ok(val.clone())
}

fn extract_status_str(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        return Some(s.to_owned());
    }
    val.get("connectionStatus")
        .or_else(|| val.get("status"))
        .or_else(|| val.get("state"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn extract_request_id(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    val.get("requestId")
        .or_else(|| val.get("request_id"))
        .or_else(|| val.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn already_exists_msg(why: &str) -> bool {
    let lower = why.to_ascii_lowercase();
    lower.contains("already") && (lower.contains("exist") || lower.contains("created") || lower.contains("started") || lower.contains("running"))
}

/// `start` refused because the node is still starting or still stopping.
fn start_busy_msg(why: &str) -> bool {
    let lower = why.to_ascii_lowercase();
    lower.contains("start is in progress") || lower.contains("before a stop completes")
}

fn failure_text(f: &Failure) -> String {
    match f {
        Failure::NotLoaded => "Messaging network module is not running.".to_owned(),
        Failure::Held => "Messaging network module did not answer recently.".to_owned(),
        Failure::OffThread => "Internal error: delivery call off main thread.".to_owned(),
        Failure::NoAnswer(s) | Failure::Refused(s) => text::clean_remote(s, 240),
    }
}

fn ev_val<'a>(data: &'a Value, idx: usize, key: &str) -> Option<&'a Value> {
    if let Some(arr) = data.as_array() {
        arr.get(idx)
    } else if let Some(obj) = data.as_object() {
        obj.get(key)
    } else {
        None
    }
}

fn ev_str(data: &Value, idx: usize, key: &str) -> Option<String> {
    ev_val(data, idx, key).and_then(Value::as_str).map(str::to_owned)
}

fn ev_bool(data: &Value, idx: usize, key: &str) -> Option<bool> {
    ev_val(data, idx, key).and_then(Value::as_bool)
}

fn decode_delivery_payload(val: &Value) -> Option<Vec<u8>> {
    if let Some(bytes) = logos_rust_sdk::bytes::decode(val) {
        return Some(bytes);
    }
    if let Some(s) = val.as_str() {
        if let Ok(b) = BASE64.decode(s.trim()) {
            if matches!(b.first(), Some(&msg_crypto::MSG_VERSION | &msg_crypto::MSG_VERSION_V2 | &remote_crypto::FRAME)) {
                return Some(b);
            }
        }
        if s.len() >= 146 && s.len() % 2 == 0 && (s.starts_with("01") || s.starts_with("02") || s.starts_with("10")) {
            if let Ok(b) = registry::unhex(s) {
                return Some(b);
            }
        }
    }
    logos_rust_sdk::bytes::decode_lenient(val)
}

// ── Unit-test stand-in for `delivery_module` ────────────────────────────

#[cfg(test)]
pub mod test_stand_in {
    use crate::peer::{Event, Failure};
    use serde_json::{json, Value};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::mpsc::{self, Receiver, Sender};

    #[derive(Default)]
    pub struct MockDelivery {
        pub node_created: bool,
        pub node_started: bool,
        /// How many `subscribe` tries a start takes; a `start` meanwhile is refused and stops the node.
        pub start_takes: u32,
        pub starting: Option<u32>,
        pub connection: String,
        pub subscribed: Vec<String>,
        pub sent: Vec<(String, Vec<u8>)>,
        pub calls: Vec<String>,
        pub next_req: u64,
        pub send_error: Option<String>,
        pub auto_ack_send: bool,
        pub rln_state: Option<Value>,
        /// The config the node was made with, and the peer id it says.
        pub made_with: Option<String>,
        pub peer_id: String,
        /// The node's record, None: this engine gives none.
        pub enr: Option<String>,
        listeners: HashMap<String, Vec<Sender<Event>>>,
    }

    impl MockDelivery {
        pub fn reset_fresh() -> Self {
            Self {
                node_created: false,
                node_started: false,
                start_takes: 0,
                starting: None,
                connection: "Connected".to_owned(),
                subscribed: Vec::new(),
                sent: Vec::new(),
                calls: Vec::new(),
                next_req: 1,
                send_error: None,
                auto_ack_send: true,
                rln_state: None,
                made_with: None,
                peer_id: "16Uiu2HAmDeARaCYu83oD6H4WZSSzt4Qb3iNjD2N8uL6VEFxqPzeT".to_owned(),
                enr: None,
                listeners: HashMap::new(),
            }
        }

        pub fn emit(&self, name: &str, data: Value) {
            if let Some(list) = self.listeners.get(name) {
                for tx in list {
                    let _ = tx.send(Event {
                        name: name.to_owned(),
                        data: data.clone(),
                    });
                }
            }
        }
    }

    thread_local! {
        static MOCK: RefCell<MockDelivery> = RefCell::new(MockDelivery::reset_fresh());
    }

    pub fn reset(already_running: bool) {
        MOCK.with(|m| {
            let mut mock = MockDelivery::reset_fresh();
            if already_running {
                mock.node_created = true;
                mock.node_started = true;
            }
            *m.borrow_mut() = mock;
        });
    }

    pub fn with<R>(f: impl FnOnce(&mut MockDelivery) -> R) -> R {
        MOCK.with(|m| f(&mut m.borrow_mut()))
    }

    pub fn emit(name: &str, data: Value) {
        MOCK.with(|m| m.borrow().emit(name, data));
    }

    pub fn subscribe(event: &str) -> Receiver<Event> {
        let (tx, rx) = mpsc::channel();
        MOCK.with(|m| {
            m.borrow_mut()
                .listeners
                .entry(event.to_owned())
                .or_default()
                .push(tx);
        });
        rx
    }

    pub fn answer(method: &str, args: &Value) -> Result<Value, Failure> {
        MOCK.with(|m| {
            let mut mock = m.borrow_mut();
            mock.calls.push(method.to_owned());
            match method {
                "getConnectionStatus" => {
                    if !mock.node_created {
                        Err(Failure::Refused("node not created".to_owned()))
                    } else {
                        Ok(json!(mock.connection))
                    }
                }
                "createNode" => {
                    if mock.node_created {
                        return Err(Failure::Refused("Context already initialized".to_owned()));
                    }
                    mock.made_with = args[0].as_str().map(str::to_owned);
                    mock.node_created = true;
                    Ok(json!("ok"))
                }
                // As 0.4.2 answers: `PeerId`, never `MyPeerId`; no port while it isn't started.
                "getNodeInfo" => {
                    let cfg: Value = mock.made_with.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default();
                    match args[0].as_str() {
                        Some("PeerId") => Ok(json!({"success": true, "error": null, "value": mock.peer_id})),
                        Some("ENR") if mock.enr.is_some() => Ok(json!({"success": true, "error": null, "value": mock.enr})),
                        Some("MyBoundPorts") => {
                            let port = if mock.node_started { cfg["tcpPort"].as_u64().filter(|p| *p != 0).unwrap_or(51234) } else { 0 };
                            Ok(json!({"success": true, "error": null, "value": json!({"tcp": port, "quic": port}).to_string()}))
                        }
                        other => Err(Failure::Refused(format!("Invalid node info id: {other:?}"))),
                    }
                }
                // RLN off unless a test says otherwise (rln.rs).
                "rlnState" => Ok(mock.rln_state.clone().unwrap_or_else(|| json!({"state": "Disabled", "message": ""}))),
                "start" => {
                    if mock.starting.take().is_some() {
                        let why = "cannot start while a start is in progress";
                        mock.emit("nodeStarted", json!([false, why, 1]));
                        return Err(Failure::Refused(why.to_owned()));
                    }
                    if mock.start_takes > 0 {
                        mock.starting = Some(mock.start_takes);
                        return Ok(json!("ok"));
                    }
                    mock.node_started = true;
                    mock.emit("nodeStarted", json!([true, "started", 1]));
                    mock.emit("connectionStateChanged", json!([mock.connection.clone(), 2]));
                    Ok(json!("ok"))
                }
                "subscribe" => {
                    if let Some(left) = mock.starting {
                        mock.starting = (left > 1).then_some(left - 1);
                        mock.node_started = left <= 1;
                        return Err(Failure::Refused("Subscribe failed: node is not started".to_owned()));
                    }
                    if !mock.node_started {
                        return Err(Failure::Refused("Subscribe failed: node is not started".to_owned()));
                    }
                    if let Some(topic) = args.get(0).and_then(Value::as_str) {
                        mock.subscribed.push(topic.to_owned());
                    }
                    Ok(json!("ok"))
                }
                "send" => {
                    if let Some(err) = mock.send_error.clone() {
                        return Err(Failure::Refused(err));
                    }
                    let topic = args.get(0).and_then(Value::as_str).unwrap_or_default().to_owned();
                    let payload = args
                        .get(1)
                        .and_then(logos_rust_sdk::bytes::decode_lenient)
                        .unwrap_or_default();
                    let req_id = format!("req-{}", mock.next_req);
                    mock.next_req += 1;
                    mock.sent.push((topic, payload));
                    if mock.auto_ack_send {
                        mock.emit("messageSent", json!([req_id.clone(), format!("hash-{req_id}"), 3]));
                    }
                    Ok(json!(req_id))
                }
                _ => Err(Failure::Refused(format!("unknown method {method}"))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "logos-names-msg-test-{}-{tag}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 0.21.18: with messages off and Messages never opened, Names asks `delivery_module` nothing
    /// (no node made or started, no inbox topic), however often the status is read.
    #[test]
    fn no_delivery_calls_while_messages_are_off_until_messages_is_opened() {
        let dir = temp_dir("off");
        for already_running in [false, true] {
            test_stand_in::reset(already_running);
            let m = Messenger::new();
            for _ in 0..8 {
                // No main name; a main name not read yet; a main name whose `msg` is another device's.
                let _ = m.status(&dir, None, None, false, false).unwrap();
                let _ = m.status(&dir, Some("bob"), None, false, true).unwrap();
                let other = msg_crypto::new_identity().unwrap().public_hex();
                let st = m.status(&dir, Some("bob"), Some(&other), true, false).unwrap();
                assert_eq!(st["turned_on"], false);
                assert_eq!(st["transport_wanted"], false);
            }
            let calls = test_stand_in::with(|d| (d.calls.clone(), d.subscribed.clone(), d.node_created, d.node_started));
            assert!(calls.0.is_empty(), "no delivery_module call with messages off: {:?}", calls.0);
            assert!(calls.1.is_empty());
            assert_eq!((calls.2, calls.3), (already_running, already_running), "the node is left as it was");

            // Opening Messages (its list) joins: probe, create/start when needed, subscribe.
            let _ = m.conversations(&dir).unwrap();
            for _ in 0..6 {
                let _ = m.status(&dir, None, None, false, false).unwrap();
            }
            let calls = test_stand_in::with(|d| d.calls.clone());
            assert!(calls.contains(&"getConnectionStatus".to_owned()), "{calls:?}");
            assert!(calls.contains(&"subscribe".to_owned()), "{calls:?}");
            assert_eq!(m.status(&dir, None, None, false, false).unwrap()["transport_wanted"], true);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0.21.18: messages on for the main name joins at once, and is remembered (in the encrypted
    /// store) so the next launch joins before the name is read again; the entry moving to another
    /// device forgets it.
    #[test]
    fn messages_on_joins_and_is_remembered_across_a_restart() {
        let dir = temp_dir("on");
        test_stand_in::reset(false);
        let m = Messenger::new();
        let me = m.ensure_identity(&dir).unwrap();
        let ours = me.public_hex();
        for _ in 0..6 {
            let st = m.status(&dir, Some("bob"), Some(&ours), true, false).unwrap();
            assert_eq!(st["turned_on"], true);
        }
        let calls = test_stand_in::with(|d| d.calls.clone());
        assert!(calls.contains(&"createNode".to_owned()) && calls.contains(&"subscribe".to_owned()), "{calls:?}");

        // A restart: nothing read yet about the main name, and the node is joined anyway.
        test_stand_in::reset(false);
        let again = Messenger::new();
        for _ in 0..6 {
            let _ = again.status(&dir, Some("bob"), None, false, true).unwrap();
        }
        let calls = test_stand_in::with(|d| d.calls.clone());
        assert!(calls.contains(&"subscribe".to_owned()), "remembered on: {calls:?}");

        // The main name's `msg` now names another device: the next launch doesn't join by itself.
        let other = msg_crypto::new_identity().unwrap().public_hex();
        let _ = again.status(&dir, Some("bob"), Some(&other), true, false).unwrap();
        test_stand_in::reset(false);
        let third = Messenger::new();
        for _ in 0..6 {
            let _ = third.status(&dir, Some("bob"), None, false, true).unwrap();
        }
        let calls = test_stand_in::with(|d| d.calls.clone());
        assert!(calls.is_empty(), "off again: {calls:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reuses_existing_delivery_node_and_creates_when_absent() {
        let dir = temp_dir("reuse");

        // 1. Delivery node already running -> skip createNode & start, just subscribe.
        test_stand_in::reset(true);
        let m1 = Messenger::new();
        m1.want_transport(); // as when Messages is opened (0.21.18)
        for _ in 0..4 {
            let _ = m1.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        let calls1 = test_stand_in::with(|d| d.calls.clone());
        assert!(!calls1.contains(&"createNode".to_owned()), "must reuse existing node: {calls1:?}");
        assert!(!calls1.contains(&"start".to_owned()), "must not restart existing node: {calls1:?}");
        assert!(calls1.contains(&"subscribe".to_owned()));
        let st1 = m1.status(&dir, Some("bob"), None, false, false).unwrap();
        assert_eq!(st1["state"], "online");

        // 2. Delivery node not created yet -> createNode, start, subscribe.
        test_stand_in::reset(false);
        let m2 = Messenger::new();
        m2.want_transport(); // as when Messages is opened (0.21.18)
        for _ in 0..6 {
            let _ = m2.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        let calls2 = test_stand_in::with(|d| d.calls.clone());
        assert!(calls2.contains(&"createNode".to_owned()));
        assert!(calls2.contains(&"start".to_owned()));
        assert!(calls2.contains(&"subscribe".to_owned()));
        let st2 = m2.status(&dir, Some("bob"), None, false, false).unwrap();
        assert_eq!(st2["state"], "online");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record from a live `logos.test` node (cluster 2, shards 7 and 0), 2026-12-28.
    const ENR_CLUSTER_2: &str = "enr:-KG4QLWPQcFKpVbrPmOxcdkgx9V_zoMX-Uos8dUv27xa0wg0M4ee_cERLYbTCr14VfegHdRrrUXZtpKoTVdlTOkjS_IngmlkgnY0im11bHRpYWRkcnOAgnJzhwACAgAHAACJc2VjcDI1NmsxoQPc6LHPfBVCxjqXA4yBpkuzhONrG8kB2eoTQdZbxrVOp4N0Y3CC0qSDdWRwgsqyhXdha3UyAQ";

    /// The same record on another cluster (its signature is not checked here).
    fn enr_on(cluster: u8) -> String {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let mut raw = b64.decode(&ENR_CLUSTER_2[4..]).unwrap();
        let at = raw.windows(4).position(|w| w == [0x82, b'r', b's', 0x87]).unwrap();
        raw[at + 5] = cluster;
        format!("enr:{}", b64.encode(raw))
    }

    #[test]
    fn a_node_record_says_its_cluster() {
        assert_eq!(enr_cluster(ENR_CLUSTER_2), Some(2));
        assert_eq!(enr_cluster(&enr_on(3)), Some(3));
        for bad in ["", "enr:", "enr:!!", "enr:-KG4", &ENR_CLUSTER_2[..120], "nothing"] {
            assert_eq!(enr_cluster(bad), None, "{bad}");
        }
        // Cut anywhere, it never panics.
        for end in 4..ENR_CLUSTER_2.len() {
            let _ = enr_cluster(&ENR_CLUSTER_2[..end]);
        }
    }

    /// 2026-12-28: Parallel Shelf had made the node on cluster 3; Names said Online and Sent.
    #[test]
    fn another_apps_node_on_another_network_is_said_and_holds_messages() {
        let dir = temp_dir("othernet");
        let to = format!("msg:{}", msg_crypto::new_identity().unwrap().public_hex());
        let sends = || test_stand_in::with(|d| d.calls.iter().filter(|c| *c == "send").count());
        for (enr, state, sent) in [(Some(enr_on(3)), "other_network", 0), (Some(ENR_CLUSTER_2.to_owned()), "online", 1), (None, "online", 1)] {
            let _ = std::fs::remove_dir_all(&dir);
            test_stand_in::reset(true);
            test_stand_in::with(|d| d.enr = enr);
            let m = Messenger::new();
            m.want_transport();
            for _ in 0..4 {
                let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
            }
            m.send(&dir, &to, "hello", None, |_| unreachable!()).unwrap();
            for _ in 0..3 {
                let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
            }
            assert_eq!(m.status(&dir, Some("bob"), None, false, false).unwrap()["state"], state);
            assert_eq!(sends(), sent, "{state}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0.25.1: a node that takes a while to start is asked to start once. Asking again made
    /// `delivery_module` stop it, so messages never came on (Jef's MacBook, 2026-12-24).
    #[test]
    fn a_slow_start_is_waited_for_and_never_asked_twice() {
        let dir = temp_dir("slowstart");
        let starts = || test_stand_in::with(|d| d.calls.iter().filter(|c| *c == "start").count());
        test_stand_in::reset(false);
        test_stand_in::with(|d| d.start_takes = 4);
        let m = Messenger::new();
        m.want_transport();
        for _ in 0..12 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        assert_eq!(starts(), 1);
        assert_eq!(m.status(&dir, Some("bob"), None, false, false).unwrap()["state"], "online");

        // Another app's node, still starting: left to finish.
        test_stand_in::reset(false);
        test_stand_in::with(|d| (d.node_created, d.starting) = (true, Some(4)));
        let m = Messenger::new();
        m.want_transport();
        for _ in 0..12 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        assert_eq!(starts(), 0);
        assert_eq!(m.status(&dir, Some("bob"), None, false, false).unwrap()["state"], "online");

        // A node that stays stopped is started, but only once the wait is over.
        test_stand_in::reset(false);
        test_stand_in::with(|d| d.node_created = true);
        let m = Messenger::new();
        m.want_transport();
        for _ in 0..8 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        assert_eq!(starts(), 0);
        m.lock_state().starting_until = Some(Instant::now());
        for _ in 0..4 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        assert_eq!(starts(), 1);
        assert_eq!(m.status(&dir, Some("bob"), None, false, false).unwrap()["state"], "online");

        // A refused start is waited out, not repeated.
        test_stand_in::reset(false);
        test_stand_in::with(|d| (d.node_created, d.starting) = (true, Some(99)));
        let m = Messenger::new();
        m.want_transport();
        m.lock_state().phase = TransportPhase::NeedStart;
        for _ in 0..8 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        assert_eq!(starts(), 1);
        assert_eq!(m.lock_state().phase, TransportPhase::NeedSubscribe);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinning_blocks_on_address_change_until_accepted_and_verifies_incoming() {
        let dir = temp_dir("trust");
        test_stand_in::reset(true);

        let alice1 = msg_crypto::new_identity().unwrap();
        let alice2 = msg_crypto::new_identity().unwrap();
        let m = Messenger::new();
        m.want_transport(); // as when Messages is opened (0.21.18)
        // Bring transport to Ready.
        for _ in 0..4 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        let bob_id = m.ensure_identity(&dir).unwrap();

        // First send pins alice -> alice1.
        let sent = m
            .send(&dir, "alice", "hello", Some("bob"), |_| {
                Ok(NameLookup::v1(alice1.public_hex()))
            })
            .unwrap();
        assert_eq!(sent["conversation_id"], "d:alice");
        assert_eq!(sent["message"]["state"], "sent");

        // Incoming message from alice1 verifies; message from alice2 claiming "alice" is Not verified.
        let good_wire = msg_crypto::seal_padded(bob_id.public(), "alice", alice1.secret(), "hi bob", 1_794_489_600_000).unwrap();
        let bad_wire = msg_crypto::seal_padded(bob_id.public(), "alice", alice2.secret(), "impostor", 1_794_489_601_000).unwrap();
        test_stand_in::emit("messageReceived", json!(["h-good", bob_id.topic(), logos_rust_sdk::bytes::encode(&good_wire), "live", 10]));
        // Duplicate messageHash is ignored.
        test_stand_in::emit("messageReceived", json!(["h-good", bob_id.topic(), logos_rust_sdk::bytes::encode(&good_wire), "history", 10]));
        test_stand_in::emit("messageReceived", json!(["h-bad", bob_id.topic(), logos_rust_sdk::bytes::encode(&bad_wire), "live", 11]));

        let thread = m.read(&dir, "d:alice").unwrap();
        let msgs = thread["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3, "dedupe must drop duplicate messageHash");
        assert_eq!(msgs[1]["text"], "hi bob");
        assert_eq!(msgs[1]["verified"], true);
        assert_eq!(msgs[2]["text"], "impostor");
        assert_eq!(msgs[2]["verified"], false);
        assert_eq!(thread["conversation"]["pq"], false);

        // Chain `msg` for alice changes to alice2 -> sending is blocked!
        let err = m
            .send(&dir, "alice", "blocked", Some("bob"), |_| {
                Ok(NameLookup::v1(alice2.public_hex()))
            })
            .unwrap_err();
        assert!(err.contains("address changed"), "{err}");

        // Accept new address -> sending resumes.
        let accepted = m
            .accept_address(&dir, "alice", |_| Ok(NameLookup::v1(alice2.public_hex())))
            .unwrap();
        assert_eq!(accepted["address"], alice2.public_hex());

        let resumed = m
            .send(&dir, "alice", "after accept", Some("bob"), |_| {
                Ok(NameLookup::v1(alice2.public_hex()))
            })
            .unwrap();
        assert_eq!(resumed["message"]["state"], "sent");

        // Persistence across restart (encrypted on disk, reloads identically).
        let raw_store = std::fs::read_to_string(dir.join(STORE_FILE)).unwrap();
        assert!(!raw_store.contains("hi bob"), "store on disk must be encrypted");
        let m_reloaded = Messenger::new();
        let reloaded = m_reloaded.read(&dir, "d:alice").unwrap();
        assert_eq!(reloaded["messages"].as_array().unwrap().len(), 4);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_send_and_retry_and_plain_lookup_errors() {
        let dir = temp_dir("retry");
        test_stand_in::reset(true);
        let m = Messenger::new();
        m.want_transport(); // as when Messages is opened (0.21.18)
        for _ in 0..4 {
            let _ = m.status(&dir, None, None, false, false).unwrap();
        }

        // Plain answers for unregistered name and name without `msg` entry.
        assert_eq!(
            m.start_chat(&dir, "ghost", |_| Ok(NameLookup::NotRegistered)).unwrap_err(),
            "ghost isn't registered"
        );
        assert_eq!(
            m.start_chat(&dir, "alice", |_| Ok(NameLookup::NoMsgEntry)).unwrap_err(),
            "alice hasn't turned on messages"
        );

        // Send fails when delivery_module returns an error -> state "failed" with reason, then Retry succeeds.
        let peer_id = msg_crypto::new_identity().unwrap();
        test_stand_in::with(|d| d.send_error = Some("no peers".to_owned()));
        let res = m
            .send(&dir, &format!("msg:{}", peer_id.public_hex()), "try me", None, |_| unreachable!())
            .unwrap();
        assert_eq!(res["message"]["state"], "failed");
        assert_eq!(res["message"]["error"], "no peers");
        let msg_id = res["message"]["id"].as_str().unwrap().to_owned();

        test_stand_in::with(|d| d.send_error = None);
        let retried = m.retry(&dir, &msg_id).unwrap();
        assert_eq!(retried["message"]["state"], "sent");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v2_send_receive_pq_flag_and_pq_hash_pinning() {
        let dir = temp_dir("v2-pq");
        test_stand_in::reset(true);

        let alice = msg_crypto::new_identity().unwrap();
        let alice_ek = *alice.mlkem_ek().unwrap();
        let other = msg_crypto::new_identity().unwrap();
        let other_ek = *other.mlkem_ek().unwrap();

        let m = Messenger::new();
        m.want_transport(); // as when Messages is opened (0.21.18)
        for _ in 0..4 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }
        let bob_id = m.ensure_identity(&dir).unwrap();
        let bob_ek = *bob_id.mlkem_ek().unwrap();

        // 1. Send to alice who has a valid v2 key -> wire is v2 (0x02) and opens with alice's identity.
        let sent = m
            .send(&dir, "alice", "pq hello", Some("bob"), |_| {
                Ok(NameLookup::v2(alice.public_hex(), alice_ek))
            })
            .unwrap();
        assert_eq!(sent["message"]["state"], "sent");
        assert_eq!(sent["message"]["version"], 2);
        let sent_wire = test_stand_in::with(|d| d.sent.last().unwrap().1.clone());
        assert_eq!(sent_wire[0], msg_crypto::MSG_VERSION_V2);
        let opened_by_alice = msg_crypto::open(&alice, &sent_wire).expect("alice opens v2");
        assert_eq!(opened_by_alice.version, msg_crypto::MSG_VERSION_V2);
        assert_eq!(opened_by_alice.text, "pq hello");
        assert!(opened_by_alice.authentic);

        // One-way v2 only -> pq flag is false until a v2 message arrives from alice too.
        assert_eq!(m.read(&dir, "d:alice").unwrap()["conversation"]["pq"], false);
        assert_eq!(m.conversations(&dir).unwrap()[0]["pq"], false);

        // 2. Receive v2 from alice -> last message each way was v2 -> pq is true!
        let v2_in = msg_crypto::seal_v2_padded(bob_id.public(), &bob_ek, "alice", alice.secret(), "pq reply", 1_794_489_600_000).unwrap();
        test_stand_in::emit("messageReceived", json!(["h-v2-1", bob_id.topic(), logos_rust_sdk::bytes::encode(&v2_in), "live", 20]));
        assert_eq!(m.read(&dir, "d:alice").unwrap()["conversation"]["pq"], true);
        assert_eq!(m.conversations(&dir).unwrap()[0]["pq"], true);

        // Persistence across reload preserves pq == true.
        let m_reloaded = Messenger::new();
        assert_eq!(m_reloaded.read(&dir, "d:alice").unwrap()["conversation"]["pq"], true);

        // 3. Receive v1 from alice -> last incoming is v1 -> pq drops to false.
        let v1_in = msg_crypto::seal_padded(bob_id.public(), "alice", alice.secret(), "v1 reply", 1_794_489_601_000).unwrap();
        test_stand_in::emit("messageReceived", json!(["h-v1-1", bob_id.topic(), logos_rust_sdk::bytes::encode(&v1_in), "live", 21]));
        assert_eq!(m.read(&dir, "d:alice").unwrap()["conversation"]["pq"], false);

        // 4. Alice keeps the same `msg` X25519 address but rotates `msg.pq.*` -> address changed!
        let err = m
            .send(&dir, "alice", "blocked on pq change", Some("bob"), |_| {
                Ok(NameLookup::v2(alice.public_hex(), other_ek))
            })
            .unwrap_err();
        assert!(err.contains("address changed"), "{err}");
        assert_eq!(m.read(&dir, "d:alice").unwrap()["conversation"]["address_changed"], true);

        // Accept the new pin -> sending resumes with new ek.
        m.accept_address(&dir, "alice", |_| Ok(NameLookup::v2(alice.public_hex(), other_ek)))
            .unwrap();
        assert_eq!(m.read(&dir, "d:alice").unwrap()["conversation"]["address_changed"], false);
        let resumed = m
            .send(&dir, "alice", "after pq accept", Some("bob"), |_| {
                Ok(NameLookup::v2(alice.public_hex(), other_ek))
            })
            .unwrap();
        assert_eq!(resumed["message"]["state"], "sent");

        // 5. Alice drops `msg.pq.*` (downgrade to v1) with same `msg` address -> address changed!
        let downgrade_err = m
            .send(&dir, "alice", "blocked on downgrade", Some("bob"), |_| {
                Ok(NameLookup::v1(alice.public_hex()))
            })
            .unwrap_err();
        assert!(downgrade_err.contains("address changed"), "{downgrade_err}");

        // 6. Nameless address without a name always sends v1 (0x01).
        let raw_sent = m
            .send(&dir, &format!("msg:{}", other.public_hex()), "v1 only", Some("bob"), |_| unreachable!())
            .unwrap();
        assert_eq!(raw_sent["message"]["version"], 1);
        let raw_wire = test_stand_in::with(|d| d.sent.last().unwrap().1.clone());
        assert_eq!(raw_wire[0], msg_crypto::MSG_VERSION);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_after_accept_address_reseals_to_new_key() {
        let dir = temp_dir("retry-reseal");
        test_stand_in::reset(true);

        let alice1 = msg_crypto::new_identity().unwrap();
        let alice2 = msg_crypto::new_identity().unwrap();
        let alice2_ek = *alice2.mlkem_ek().unwrap();

        let m = Messenger::new();
        m.want_transport(); // as when Messages is opened (0.21.18)
        for _ in 0..4 {
            let _ = m.status(&dir, Some("bob"), None, false, false).unwrap();
        }

        // Send fails to alice1 (v1).
        test_stand_in::with(|d| d.send_error = Some("offline".to_owned()));
        let failed = m
            .send(&dir, "alice", "secret note", Some("bob"), |_| {
                Ok(NameLookup::v1(alice1.public_hex()))
            })
            .unwrap();
        assert_eq!(failed["message"]["state"], "failed");
        let msg_id = failed["message"]["id"].as_str().unwrap().to_owned();

        // Alice rotates to alice2 (v2 PQ); accept the new key and retry.
        test_stand_in::with(|d| d.send_error = None);
        m.accept_address(&dir, "alice", |_| {
            Ok(NameLookup::v2(alice2.public_hex(), alice2_ek))
        })
        .unwrap();
        let retried = m.retry(&dir, &msg_id).unwrap();
        assert_eq!(retried["message"]["state"], "sent");
        assert_eq!(retried["message"]["version"], 2);

        // Must have been delivered to alice2's inbox and sealed to alice2, not alice1.
        let (topic, wire) = test_stand_in::with(|d| d.sent.last().unwrap().clone());
        assert_eq!(topic, alice2.topic());
        assert!(
            msg_crypto::open(&alice1, &wire).is_none(),
            "old key must not open retried message"
        );
        let opened = msg_crypto::open(&alice2, &wire).expect("new key opens retried message");
        assert_eq!(opened.text, "secret note");
        assert_eq!(opened.version, msg_crypto::MSG_VERSION_V2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Names Remote frames never touch the chats, whatever they hold, and go out through the same
    /// pump as the messages, in turns with them.
    #[test]
    fn remote_frames_stay_out_of_the_chats_and_share_the_pump() {
        let dir = temp_dir("remote-frames");
        test_stand_in::reset(true);
        let m = Messenger::new();
        let me = m.ensure_identity(&dir).unwrap();
        for _ in 0..6 {
            let _ = m.status(&dir, Some("bob"), Some(&me.public_hex()), true, false).unwrap();
        }
        let from = msg_crypto::new_identity().unwrap();
        let good = remote_crypto::seal(me.public(), from.secret(), &[5; 32], r#"{"v":1,"t":"unpair"}"#).unwrap();
        let mut cut = good.clone();
        cut.truncate(200);
        for (hash, wire) in [("h1", &good), ("h1", &good), ("h2", &cut), ("h3", &vec![remote_crypto::FRAME])] {
            test_stand_in::emit("messageReceived", json!([hash, me.topic(), logos_rust_sdk::bytes::encode(wire), "live", 10]));
        }
        m.pump(&dir);
        assert_eq!(m.conversations(&dir).unwrap(), json!([]));
        assert_eq!(m.take_remote_frames(), [good.clone()], "whole ones, once");
        assert!(m.take_remote_frames().is_empty());

        // Two frames and a message waiting: one frame, the message, the other frame.
        test_stand_in::with(|d| d.auto_ack_send = false);
        let peer = msg_crypto::new_identity().unwrap();
        m.lock_state().in_flight_msg_id = Some("held".into());
        m.send_control(peer.public(), good.clone());
        m.send_control(peer.public(), good.clone());
        let _ = m.send(&dir, &format!("msg:{}", peer.public_hex()), "hi", None, |_| Err("no lookup".to_owned()));
        m.lock_state().in_flight_msg_id = None;
        for _ in 0..6 {
            m.pump(&dir);
        }
        let sent: Vec<u8> = test_stand_in::with(|d| d.sent.iter().map(|(_, wire)| wire[0]).collect());
        assert_eq!(sent.len(), 3, "{sent:?}");
        assert_eq!((sent[0], sent[2]), (remote_crypto::FRAME, remote_crypto::FRAME));
        assert_ne!(sent[1], remote_crypto::FRAME);
        // One failed by the network is sent again; one sent is forgotten.
        test_stand_in::emit("messageError", json!(["req-1", "h", "no peers"]));
        test_stand_in::emit("messageSent", json!(["req-3", "h3", 3]));
        m.pump(&dir);
        m.pump(&dir);
        assert_eq!(test_stand_in::with(|d| d.sent.len()), 4);
        assert_eq!(m.lock_state().control_out.len(), 1);
        let chat = std::fs::read_to_string(dir.join("wallet-messages.json")).unwrap_or_default();
        assert!(!chat.contains("control-"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Frames anyone can post don't keep a phone's request out, and only the keys in use count.
    #[test]
    fn remote_noise_never_fills_the_inbox_before_a_real_frame() {
        let dir = temp_dir("remote-noise");
        test_stand_in::reset(true);
        let m = Messenger::new();
        let me = m.ensure_identity(&dir).unwrap();
        for _ in 0..6 {
            let _ = m.status(&dir, Some("bob"), Some(&me.public_hex()), true, false).unwrap();
        }
        let from = msg_crypto::new_identity().unwrap();
        let frame = |psk: u8| remote_crypto::seal(me.public(), from.secret(), &[psk; 32], r#"{"v":1,"t":"unpair"}"#).unwrap();
        let mut n = 0;
        let mut arrive = |wire: &[u8]| {
            n += 1;
            test_stand_in::emit("messageReceived", json!([format!("n{n}"), me.topic(), logos_rust_sdk::bytes::encode(wire), "live", 10]));
        };
        // Before the keys are known a whole frame is kept, and looked at again once they are.
        let (early, noise) = (frame(5), frame(9));
        arrive(&noise);
        arrive(&early);
        m.pump(&dir);
        m.set_remote_keys(vec![[4; 32], [5; 32]]);
        assert_eq!(m.take_remote_frames(), [early]);
        for _ in 0..MAX_CONTROL + 10 {
            arrive(&frame(9));
        }
        let (one, two) = (frame(5), frame(4));
        arrive(&one);
        arrive(&two);
        m.pump(&dir);
        assert_eq!(m.take_remote_frames(), [one, two]);
        // A pairing cancelled, a phone gone: its key opens nothing any more.
        m.set_remote_keys(vec![[4; 32]]);
        arrive(&frame(5));
        m.pump(&dir);
        assert!(m.take_remote_frames().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remote_one_phones_answers_dont_push_out_anothers() {
        let dir = temp_dir("remote-evict");
        test_stand_in::reset(true);
        let m = Messenger::new();
        m.ensure_identity(&dir).unwrap();
        let (quiet, busy) = ([8; 32], [9; 32]);
        m.send_control(&quiet, vec![1]);
        for n in 0..200u8 {
            m.send_control(&busy, vec![2, n]);
        }
        m.send_control(&quiet, vec![3]);
        let queued = |to: &[u8; 32]| m.lock_state().control_out.iter().filter(|c| c.topic == msg_crypto::inbox_topic(to)).map(|c| c.payload.clone()).collect::<Vec<_>>();
        assert_eq!(queued(&quiet), [vec![1], vec![3]]);
        let kept = queued(&busy);
        assert_eq!(kept.len(), MAX_CONTROL - 2);
        assert_eq!(kept.last().unwrap(), &vec![2, 199], "the oldest go first");
        let _ = std::fs::remove_dir_all(dir);
    }
}
