//! The messaging pass (RLN membership) Names Messages need to send on `logos.test` (0.21.19).
//!
//! The delivery node runs with RLN on (`msg::DELIVERY_NODE_CFG`, preset `logos.test`): every
//! message carries a rate-limit proof, which needs an RLN membership on the relay registry. The
//! node gets one by itself: `delivery_module` starts `rln_module`, which first asks Logos's public
//! free allocators (`peer-any`) and otherwise waits for its own account to be funded.
//!
//! Names adds one thing (Jef, 2026-12-07 and 2026-12-11: "if you reg a name you get RLN included",
//! public allocators first, ours as the fallback): when the public path stalls, ends in "needs
//! funds" or fails, Names asks OUR allocator (on the Mac mini) for a free pass with auth type
//! `lez-lns-holder`, signed by the account that holds the main name (`names rln-auth`, through
//! the module's `produce_auth`, armed only while Names itself has such a request open). Two
//! device slots per name, a new pair every 90 days and after a transfer (the allocator's rule).
//!
//! Every call here is an `ask` from the call thread (`peer.rs` rules); one step per pump tick.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::msg::DELIVERY_MODULE;
use crate::peer::{self, Failure};
use crate::text;

/// Basecamp module name of the RLN membership manager.
pub const RLN_MODULE: &str = "rln_module";
/// The module allowed to call `produce_auth` (it asks allocators on rln_module's behalf).
pub const ALLOCATION_CLIENT_MODULE: &str = "membership_allocation_client_module";
/// The auth vector our allocator serves.
pub const AUTH_TYPE: &str = "lez-lns-holder";
/// The auth domain of RLN membership requests.
pub const AUTH_DOMAIN: &str = "rln-membership";
/// Our allocator's libp2p identity (Mac mini, `local.lns-rln-allocator`).
pub const OUR_ALLOCATOR_PEER: &str = "16Uiu2HAmScXJG1bri59NrKc3Z4RERt9q2zSsveedt1dhqrM7Ghf1";
/// Where it is reached from outside: none yet. The allocator speaks libp2p over plain TCP, and no
/// public TCP address for the Mini is decided (no port forward; a Cloudflare tunnel carries no
/// raw TCP to a stock client). Until one is set, the fallback is off unless `ALLOCATOR_ENV` names one.
pub const OUR_ALLOCATOR_ADDR: &str = "";
/// `peer@multiaddr` naming our allocator (tests on the Mini: `…@/ip4/127.0.0.1/tcp/30310`).
pub const ALLOCATOR_ENV: &str = "NAMES_RLN_ALLOCATOR";
/// The relay registry of LEZ v0.4.1's `logos.test` (delivery_module ≥ 0.4.0). A node on another one
/// (Basecamp 0.3.x's delivery_module names the LEZ v0.3 zone's) can't get a pass that works here.
pub const RELAY_REGISTRY: &str = "logos:testnet:e72240617cdefc92c4f7ec302bbc0127e74ea426ec5680fcea4ba3058071c834";
/// The rate asked of our allocator (its cap): 100 messages per 10-minute epoch.
pub const OUR_RATE: u64 = 100;
/// Device slots per name our allocator serves.
pub const DEVICE_SLOTS: u8 = 2;

const READ_STATE_EVERY: Duration = Duration::from_secs(60);
const READ_MEMBERSHIP_EVERY: Duration = Duration::from_secs(20);
/// How long the public free allocators get before ours is asked.
const PUBLIC_PATIENCE: Duration = Duration::from_secs(240);
/// How long `produce_auth` may sign for a request Names opened, and how many times.
const ARM_FOR: Duration = Duration::from_secs(240);
const ARM_SIGNATURES: u8 = 6;
/// A request to ours with no outcome after this is asked again.
const OURS_PATIENCE: Duration = Duration::from_secs(420);
const ASK_WAIT: Duration = Duration::from_secs(20);

/// Our allocator: peer id and multiaddr.
pub fn allocator() -> Option<(String, String)> {
    if let Ok(v) = std::env::var(ALLOCATOR_ENV) {
        if let Some((peer, addr)) = v.trim().split_once('@') {
            if !peer.is_empty() && addr.starts_with('/') {
                return Some((peer.to_owned(), addr.to_owned()));
            }
        }
    }
    (!OUR_ALLOCATOR_ADDR.is_empty()).then(|| (OUR_ALLOCATOR_PEER.to_owned(), OUR_ALLOCATOR_ADDR.to_owned()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ours {
    /// Not asked in this session.
    Idle,
    /// `register_membership` sent, its answer not back yet.
    Sending,
    /// Accepted by rln_module (pending); the allocator's outcome shows in the membership.
    Asked { at: Instant },
    /// Refused, in plain words; a transient refusal (unreachable, key changed) is asked again later.
    Refused { why: String, at: Instant, transient: bool },
}

/// A refusal worth asking again (the allocator unreachable or busy, the holder's key changed).
fn transient(why: &str) -> bool {
    let lower = why.to_ascii_lowercase();
    ["unreachable", "dial", "timed out", "timeout", "no_provider", "not the current key", "not_submitted", "insufficient", "unconfirmed", "busy"]
        .iter()
        .any(|w| lower.contains(w))
}

const RETRY_TRANSIENT: Duration = Duration::from_secs(600);

fn refused(why: &str) -> Ours {
    Ours::Refused { why: plain_reason(why), at: Instant::now(), transient: transient(why) }
}

#[derive(Debug, Clone)]
struct Armed {
    name: String,
    device: u8,
    until: Instant,
    left: u8,
}

/// What Names knows about this node's messaging pass.
#[derive(Debug)]
pub struct Rln {
    registry: Option<String>,
    identifier: Option<String>,
    /// delivery_module's `rlnState().state`: Disabled | Initializing | Ready | Failed.
    node_state: Option<String>,
    node_message: String,
    state_read_at: Option<Instant>,
    membership: Option<Value>,
    membership_read_at: Option<Instant>,
    /// When this session first saw no usable membership (the public allocators' clock).
    without_since: Option<Instant>,
    asking: bool,
    ensured: bool,
    ours: Ours,
    /// The failed record (its hash) seen when ours was asked: an older failure isn't ours.
    failed_before: Option<String>,
    device: u8,
    armed: Option<Armed>,
    main_name: Option<String>,
}

impl Default for Rln {
    fn default() -> Self {
        Self {
            registry: None,
            identifier: None,
            node_state: None,
            node_message: String::new(),
            state_read_at: None,
            membership: None,
            membership_read_at: None,
            without_since: None,
            asking: false,
            ensured: false,
            ours: Ours::Idle,
            failed_before: None,
            device: 0,
            armed: None,
            main_name: None,
        }
    }
}

fn lock(r: &Arc<Mutex<Rln>>) -> std::sync::MutexGuard<'_, Rln> {
    r.lock().unwrap_or_else(|e| e.into_inner())
}

/// A JSON reply that may arrive as a string holding JSON (`tstr` methods).
fn as_json(v: Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(&s).unwrap_or(Value::String(s)),
        other => other,
    }
}

/// delivery_module wraps answers as `{success|ok, value|result}`.
fn unwrap_result(v: Value) -> Result<Value, String> {
    let v = as_json(v);
    if let Some(o) = v.as_object() {
        if o.get("success") == Some(&Value::Bool(false)) || o.get("ok") == Some(&Value::Bool(false)) {
            return Err(o.get("error").and_then(Value::as_str).unwrap_or("refused").to_owned());
        }
        if let Some(inner) = o.get("value").or_else(|| o.get("result")).filter(|x| !x.is_null()) {
            return Ok(as_json(inner.clone()));
        }
    }
    Ok(v)
}

/// rln_module's typed error `{"error":{"class","kind","message"}}`, as one sentence.
fn rln_error(v: &Value) -> Option<String> {
    let e = v.get("error")?;
    Some(match e {
        Value::String(s) => s.clone(),
        other => other.get("message").and_then(Value::as_str).unwrap_or("rln_module refused").to_owned(),
    })
}

fn state_of(m: &Value) -> &str {
    m.get("state").and_then(Value::as_str).unwrap_or("unknown")
}

fn step_of(m: &Value) -> &str {
    m.pointer("/provisioning/step").and_then(Value::as_str).unwrap_or("")
}

fn usable(m: &Value) -> bool {
    matches!(state_of(m), "active" | "grace_period")
}

/// rln_module reports a membership as `"pending"` from the start of provisioning, while it is
/// still looking for an allocator or waiting for funds (seen with rln_module 0.20.3: "pending"
/// during `allocating`, before anything went to the chain). These steps come before the chain.
fn before_chain(m: &Value) -> bool {
    matches!(step_of(m), "allocating" | "delegating" | "awaiting_funding" | "waiting_for_wallet")
}

impl Rln {
    /// Signing for `produce_auth`: the name and device slot of the request Names opened, if one is
    /// open and the name is the one asked for. Each signature counts against the arm.
    pub fn take_arm(&mut self, name: &str) -> Result<(String, u8), String> {
        let Some(armed) = self.armed.as_mut() else {
            return Err("Names has no messaging-pass request open".to_owned());
        };
        if Instant::now() >= armed.until || armed.left == 0 {
            self.armed = None;
            return Err("Names' messaging-pass request has closed".to_owned());
        }
        if !name.is_empty() && name != armed.name {
            return Err("that name isn't the one Names asked a pass for".to_owned());
        }
        armed.left -= 1;
        Ok((armed.name.clone(), armed.device))
    }

    /// Whether sends should wait: RLN runs on this node and there is no usable pass yet (a send
    /// now would only fail). Off (no RLN) or active: send.
    pub fn holds_sends(&self) -> bool {
        match self.node_state.as_deref() {
            Some("Disabled") | None => false,
            Some(_) => !self.membership.as_ref().is_some_and(usable),
        }
    }

    /// Whether ours should be asked now (public first: only once that path stalls or ends).
    fn wants_ours(&self, now: Instant) -> bool {
        if self.main_name.is_none() || self.registry.is_none() || self.identifier.is_none() || allocator().is_none() {
            return false;
        }
        match &self.ours {
            Ours::Idle => {}
            Ours::Asked { at } if now.duration_since(*at) >= OURS_PATIENCE => {}
            Ours::Refused { at, transient: true, .. } if now.duration_since(*at) >= RETRY_TRANSIENT => {}
            _ => return false,
        }
        let Some(m) = &self.membership else { return false };
        if usable(m) || state_of(m) == "pending" {
            return false;
        }
        match state_of(m) {
            "failed" | "expired" | "erased" | "slashed" | "erased_awaits_withdrawal" => true,
            _ => match step_of(m) {
                "awaiting_funding" | "refused" => true,
                _ => self.without_since.is_some_and(|t| now.duration_since(t) >= PUBLIC_PATIENCE),
            },
        }
    }

    /// The pass in plain words for the Messages page and registration result: `{state, phase?, text, …}`
    /// with state one of `off`, `checking`, `active`, `in_progress`, `needs_funds`, `refused`.
    /// When `state` is `in_progress`, `phase` is `"confirming"` once `rln_module` reports the
    /// membership as `"pending"` past the steps that come before the chain (registration sent,
    /// waiting to become usable), and `"asking"` before.
    pub fn status_json(&self) -> Value {
        let node = self.node_state.as_deref().unwrap_or("");
        if node == "Disabled" {
            return json!({ "state": "off", "text": "" });
        }
        if node == "Unsupported" || self.registry.as_deref().is_some_and(|r| r != RELAY_REGISTRY) {
            return json!({ "state": "refused", "retry": false,
                "text": "This Basecamp's messaging module is too old for messages on this network: update Basecamp to 0.4.1 or later." });
        }
        if node == "Failed" {
            let why = text::clean_remote(&self.node_message, 200);
            return json!({ "state": "refused", "retry": false,
                "text": format!("Messaging can't send yet: the pass system didn't start ({}). Restart Basecamp.", if why.is_empty() { "no reason given".to_owned() } else { why }) });
        }
        let Some(m) = &self.membership else {
            return json!({ "state": "checking", "phase": "asking", "text": "Messaging pass: asking…" });
        };
        if usable(m) {
            let rate = m.get("rate_limit").and_then(Value::as_u64).unwrap_or(0);
            return json!({ "state": "active", "phase": "ready", "rate_limit": rate,
                "text": if rate > 0 { format!("Messaging pass: ready ({rate} messages per 10 minutes)") } else { "Messaging pass: ready".to_owned() } });
        }
        if state_of(m) == "pending" && !before_chain(m) {
            return json!({ "state": "in_progress", "phase": "confirming", "text": "Messaging pass: confirming…" });
        }
        match &self.ours {
            Ours::Sending | Ours::Asked { .. } => {
                return json!({ "state": "in_progress", "phase": "asking", "text": "Messaging pass: asking…" });
            }
            Ours::Refused { why, transient, .. } => {
                if step_of(m) == "awaiting_funding" {
                    return needs_funds(m, Some(why));
                }
                let again = if *transient { " Names asks again by itself in a few minutes." } else { "" };
                return json!({ "state": "refused", "retry": true,
                    "text": format!("No messaging pass yet: {why}.{again} What you write waits until there is one.") });
            }
            Ours::Idle => {}
        }
        match step_of(m) {
            "awaiting_funding" => {
                if self.main_name.is_none() {
                    return needs_funds(m, Some("choose a main name to get the free pass that comes with it"));
                }
                if allocator().is_none() {
                    return needs_funds(m, Some("Names' free-pass service isn't reachable from here yet"));
                }
                json!({ "state": "in_progress", "phase": "asking", "text": "Messaging pass: asking…" })
            }
            "refused" => {
                let why = m.pointer("/provisioning/detail").and_then(Value::as_str).unwrap_or("refused");
                json!({ "state": "refused", "retry": true, "text": format!("No messaging pass yet: {}.", text::clean_remote(why, 200)) })
            }
            _ => match state_of(m) {
                "failed" | "expired" | "erased" | "slashed" => {
                    let why = m.get("failed_reason").and_then(Value::as_str).unwrap_or(state_of(m));
                    json!({ "state": "refused", "retry": true, "text": format!("No messaging pass yet: {}.", plain_reason(why)) })
                }
                _ => json!({ "state": "in_progress", "phase": "asking", "text": "Messaging pass: asking…" }),
            },
        }
    }
}

fn needs_funds(m: &Value, why: Option<&str>) -> Value {
    let p = m.get("provisioning").cloned().unwrap_or(Value::Null);
    json!({
        "state": "needs_funds",
        "retry": true,
        "payer": p.get("payer").cloned().unwrap_or(Value::Null),
        "required": p.get("required").cloned().unwrap_or(Value::Null),
        "balance": p.get("balance").cloned().unwrap_or(Value::Null),
        "text": match why {
            Some(w) => format!("No free messaging pass ({w}). This computer can pay for one itself: send the amount below to its messaging account."),
            None => "No free messaging pass. This computer can pay for one itself: send the amount below to its messaging account.".to_owned(),
        }
    })
}

/// An allocator's or rln_module's reason, in plain words.
pub fn plain_reason(why: &str) -> String {
    let lower = why.to_ascii_lowercase();
    if lower.contains("credential already used") || lower.contains("credential_used") {
        return "this name's free passes for this period are used (two devices per name, every 90 days)".to_owned();
    }
    if lower.contains("does not hold this name") || lower.contains("not the current key") || lower.contains("does not belong") {
        return "the allocator couldn't confirm you hold your main name; try again in a minute".to_owned();
    }
    if lower.contains("held by a private account") {
        return "your main name is held privately, so it can't sign for the free pass".to_owned();
    }
    if lower.contains("expired") {
        return "your main name has expired; renew it to get the free pass".to_owned();
    }
    if lower.contains("insufficient_balance") || lower.contains("not_submitted") {
        return "the free-pass service is out of funds right now; try again later".to_owned();
    }
    if lower.contains("no_provider") || lower.contains("dial") || lower.contains("unreachable") || lower.contains("timed out") {
        return "the free-pass service couldn't be reached; it tries again by itself".to_owned();
    }
    text::clean_remote(why, 160)
}

/// A send that failed for RLN reasons, in plain words; None for any other failure.
pub fn plain_send_error(err: &str) -> Option<String> {
    let lower = err.to_ascii_lowercase();
    if ["rate limit", "rate_limit", "quota", "budget_exhausted", "epoch"].iter().any(|w| lower.contains(w)) {
        return Some("Not sent: this computer reached its messaging limit for these 10 minutes. Press Retry in a few minutes.".to_owned());
    }
    if ["rln", "membership", "not_ready", "proof"].iter().any(|w| lower.contains(w)) {
        return Some("Not sent: this computer has no messaging pass yet (see the line at the top of Messages). Press Retry once it says ready.".to_owned());
    }
    None
}

/// One step of the pass's upkeep, from the call thread, while the delivery node is up.
pub fn pump(rln: &Arc<Mutex<Rln>>, main_name: Option<&str>) {
    let now = Instant::now();
    let step = {
        let mut r = lock(rln);
        r.main_name = main_name.map(str::to_owned);
        if r.armed.as_ref().is_some_and(|a| now >= a.until) {
            r.armed = None;
        }
        if r.asking {
            return;
        }
        if r.registry.is_none() || r.state_read_at.is_none_or(|t| now.duration_since(t) >= READ_STATE_EVERY) {
            Step::ReadState
        } else if r.node_state.as_deref() != Some("Ready") || r.registry.as_deref() != Some(RELAY_REGISTRY) {
            return;
        } else if r.membership_read_at.is_none_or(|t| now.duration_since(t) >= READ_MEMBERSHIP_EVERY) {
            Step::ReadMembership
        } else if r.wants_ours(now) {
            Step::AskOurs
        } else if !r.ensured
            && r.membership.as_ref().is_some_and(|m| state_of(m) == "unknown" && step_of(m).is_empty())
        {
            Step::Ensure
        } else {
            return;
        }
    };
    lock(rln).asking = true;
    let shared = Arc::clone(rln);
    let done_with = move |f: Box<dyn FnOnce(&mut Rln)>| {
        let mut r = lock(&shared);
        r.asking = false;
        f(&mut r);
    };
    match step {
        Step::ReadState => peer::ask_unheld(
            DELIVERY_MODULE,
            "rlnState",
            &json!([]),
            ASK_WAIT,
            Box::new(move |answer| {
                done_with(Box::new(move |r| {
                    r.state_read_at = Some(Instant::now());
                    if let Err(Failure::Refused(why)) = &answer {
                        // A delivery_module without rlnState (before 0.4.0) has no RLN bridge.
                        if why.to_ascii_lowercase().contains("unknown method") || why.to_ascii_lowercase().contains("no method") {
                            r.node_state = Some("Unsupported".to_owned());
                        }
                        return;
                    }
                    if let Ok(v) = answer.map_err(|_| ()).and_then(|v| unwrap_result(v).map_err(|_| ())) {
                        r.node_state = v.get("state").and_then(Value::as_str).map(str::to_owned);
                        r.node_message = v.get("message").and_then(Value::as_str).unwrap_or_default().to_owned();
                        let reg = v.get("registryId").and_then(Value::as_str).map(str::to_owned);
                        if reg != r.registry {
                            r.membership = None;
                            r.membership_read_at = None;
                        }
                        r.registry = reg;
                        r.identifier = v.get("rlnIdentifier").and_then(Value::as_str).map(str::to_owned);
                    }
                }))
            }),
        ),
        Step::ReadMembership => {
            let (reg, id) = {
                let r = lock(rln);
                (r.registry.clone().unwrap_or_default(), r.identifier.clone().unwrap_or_default())
            };
            peer::ask_unheld(
                RLN_MODULE,
                "get_membership_state",
                &json!([reg, id]),
                ASK_WAIT,
                Box::new(move |answer| {
                    done_with(Box::new(move |r| {
                        let now = Instant::now();
                        r.membership_read_at = Some(now);
                        let v = match answer {
                            Ok(v) => as_json(v),
                            // No rln_module (an older Basecamp): there is no pass to get.
                            Err(Failure::NotLoaded) => {
                                r.node_state = Some("Unsupported".to_owned());
                                return;
                            }
                            Err(_) => return,
                        };
                        if rln_error(&v).is_some() {
                            return;
                        }
                        if usable(&v) {
                            r.without_since = None;
                            if matches!(r.ours, Ours::Asked { .. }) {
                                r.ours = Ours::Idle;
                            }
                        } else if r.without_since.is_none() {
                            r.without_since = Some(now);
                        }
                        // Our allocator's outcome shows here: a failed delegated registration, newer than
                        // any failed record seen when ours was asked (an older failure isn't ours).
                        let hash = v.get("membership_hash").and_then(Value::as_str).map(str::to_owned);
                        if matches!(r.ours, Ours::Asked { .. }) && state_of(&v) == "failed" && hash != r.failed_before {
                            let why = v.get("failed_reason").and_then(Value::as_str).unwrap_or("refused").to_owned();
                            let used = why.to_ascii_lowercase().contains("credential");
                            if used && r.device + 1 < DEVICE_SLOTS {
                                r.device += 1;
                                r.ours = Ours::Idle;
                            } else {
                                r.ours = refused(&why);
                            }
                        }
                        r.membership = Some(v);
                    }))
                }),
            )
        }
        Step::Ensure => {
            let reg = lock(rln).registry.clone().unwrap_or_default();
            lock(rln).ensured = true;
            peer::ask_unheld(
                RLN_MODULE,
                "ensure_membership",
                &json!([reg, json!([{ "key": "rate_limit", "value": "100" }]).to_string()]),
                ASK_WAIT,
                Box::new(move |_| done_with(Box::new(|r| r.membership_read_at = None))),
            )
        }
        Step::AskOurs => {
            let (reg, id, name, device) = {
                let mut r = lock(rln);
                let name = r.main_name.clone().unwrap_or_default();
                r.armed = Some(Armed { name: name.clone(), device: r.device, until: now + ARM_FOR, left: ARM_SIGNATURES });
                r.ours = Ours::Sending;
                r.failed_before = r
                    .membership
                    .as_ref()
                    .filter(|m| state_of(m) == "failed")
                    .and_then(|m| m.get("membership_hash").and_then(Value::as_str).map(str::to_owned));
                (r.registry.clone().unwrap_or_default(), r.identifier.clone().unwrap_or_default(), name, r.device)
            };
            let options = ours_options(&name, device);
            peer::ask_unheld(
                RLN_MODULE,
                "register_membership",
                &json!([reg, id, options]),
                ASK_WAIT,
                Box::new(move |answer| {
                    done_with(Box::new(move |r| {
                        r.membership_read_at = None;
                        match answer.map(as_json) {
                            Ok(v) => match rln_error(&v) {
                                Some(why) => r.ours = refused(&why),
                                None => r.ours = Ours::Asked { at: Instant::now() },
                            },
                            // It may have gone through; the membership read says.
                            Err(Failure::NoAnswer(_)) => r.ours = Ours::Asked { at: Instant::now() },
                            Err(other) => r.ours = refused(&format!("{other:?} unreachable")),
                        }
                    }))
                }),
            )
        }
    }
}

enum Step {
    ReadState,
    ReadMembership,
    Ensure,
    AskOurs,
}

/// `register_membership`'s options for a delegated request to our allocator.
pub fn ours_options(name: &str, device: u8) -> String {
    let (peer, addr) = allocator().unwrap_or_default();
    let args = json!({ "name": name, "device": device }).to_string();
    json!([
        { "key": "rate_limit", "value": OUR_RATE.to_string() },
        { "key": "delegated", "value": "true" },
        { "key": "discover", "value": "false" },
        { "key": "allocator_peer_id", "value": peer },
        { "key": "allocator_multiaddr", "value": addr },
        { "key": "auth_type", "value": AUTH_TYPE },
        { "key": "auth_provider", "value": "names" },
        { "key": "auth_args", "value": args },
    ])
    .to_string()
}

/// The Retry button: forget the last refusal and look again now.
pub fn retry(rln: &Arc<Mutex<Rln>>) {
    let mut r = lock(rln);
    if matches!(r.ours, Ours::Refused { .. }) {
        r.ours = Ours::Idle;
    }
    r.ensured = false;
    r.membership_read_at = None;
    r.state_read_at = None;
    r.without_since = r.without_since.map(|_| Instant::now() - PUBLIC_PATIENCE);
}

/// `produce_auth`'s request checks: auth type and domain, and the args' name and device.
pub fn produce_request(args_json: &str) -> Result<(String, String), String> {
    let req: Value = serde_json::from_str(args_json).map_err(|e| format!("produce_auth args: {e}"))?;
    if req.get("auth_type").and_then(Value::as_str) != Some(AUTH_TYPE) {
        return Err(format!("this producer makes {AUTH_TYPE} only"));
    }
    if req.get("domain").and_then(Value::as_str) != Some(AUTH_DOMAIN) {
        return Err(format!("this producer signs for {AUTH_DOMAIN} only"));
    }
    let action = req.get("action_hex").and_then(Value::as_str).unwrap_or_default().trim();
    let action = action.strip_prefix("0x").unwrap_or(action).to_ascii_lowercase();
    if action.len() != 64 || !action.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("action_hex: expected 64 hex characters".to_owned());
    }
    let args = match req.get("args") {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    let name = args.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    Ok((action, name))
}

/// The CLI's `rln-auth` output → `{"payload_hex"}`.
pub fn produced(cli_out: &str) -> Result<Value, String> {
    let line = cli_out.lines().rev().find(|l| l.trim_start().starts_with('{')).ok_or("names rln-auth printed nothing")?;
    let v: Value = serde_json::from_str(line.trim()).map_err(|e| format!("names rln-auth output: {e}"))?;
    let payload = v.get("payload_hex").and_then(Value::as_str).ok_or("names rln-auth gave no payload")?;
    if payload.len() != 322 {
        return Err(format!("names rln-auth payload is {} hex characters, want 322", payload.len()));
    }
    Ok(json!({ "payload_hex": payload }))
}

// ── Unit-test stand-in for `rln_module` (and delivery_module's `rlnState`) ──

#[cfg(test)]
pub mod test_stand_in {
    use crate::peer::Failure;
    use serde_json::{json, Value};
    use std::cell::RefCell;

    #[derive(Default)]
    pub struct MockRln {
        pub membership: Value,
        pub calls: Vec<(String, Value)>,
        pub register_reply: Value,
    }

    thread_local! {
        static MOCK: RefCell<MockRln> = RefCell::new(MockRln { membership: json!({"state": "unknown"}), ..Default::default() });
    }

    pub fn with<R>(f: impl FnOnce(&mut MockRln) -> R) -> R {
        MOCK.with(|m| f(&mut m.borrow_mut()))
    }

    pub fn answer(method: &str, args: &Value) -> Result<Value, Failure> {
        MOCK.with(|m| {
            let mut mock = m.borrow_mut();
            mock.calls.push((method.to_owned(), args.clone()));
            match method {
                "get_membership_state" => Ok(Value::String(mock.membership.to_string())),
                "ensure_membership" => Ok(Value::String(json!({"state": "unknown", "provisioning": {"step": "delegating"}}).to_string())),
                "register_membership" => Ok(Value::String(mock.register_reply.to_string())),
                _ => Err(Failure::Refused(format!("unknown method {method}"))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(r: &mut Rln) {
        r.node_state = Some("Ready".into());
        r.registry = Some(RELAY_REGISTRY.into());
        r.identifier = Some("aa".repeat(32));
        r.state_read_at = Some(Instant::now());
        r.membership_read_at = Some(Instant::now());
        r.main_name = Some("alice".into());
    }

    #[test]
    fn public_first_then_ours() {
        std::env::set_var(ALLOCATOR_ENV, format!("{OUR_ALLOCATOR_PEER}@/ip4/127.0.0.1/tcp/30310"));
        let mut r = Rln::default();
        ready(&mut r);
        let now = Instant::now();
        r.membership = Some(json!({"state": "unknown", "provisioning": {"step": "delegating"}}));
        r.without_since = Some(now);
        assert!(!r.wants_ours(now), "public allocators get their time");
        assert!(r.wants_ours(now + PUBLIC_PATIENCE), "a stalled public path falls back to ours");
        r.membership = Some(json!({"state": "unknown", "provisioning": {"step": "awaiting_funding"}}));
        assert!(r.wants_ours(now), "needs funds: ours at once");
        r.membership = Some(json!({"state": "active", "leaf_index": 3, "rate_limit": 600}));
        assert!(!r.wants_ours(now + PUBLIC_PATIENCE));
        r.membership = Some(json!({"state": "pending"}));
        assert!(!r.wants_ours(now + PUBLIC_PATIENCE));
        r.membership = Some(json!({"state": "failed", "failed_reason": "x"}));
        assert!(r.wants_ours(now));
        r.main_name = None;
        assert!(!r.wants_ours(now), "no main name: nothing to sign with");
    }

    #[test]
    fn a_transient_refusal_is_asked_again_and_an_old_failure_is_not_ours() {
        std::env::set_var(ALLOCATOR_ENV, format!("{OUR_ALLOCATOR_PEER}@/ip4/127.0.0.1/tcp/30310"));
        let mut r = Rln::default();
        ready(&mut r);
        let now = Instant::now();
        r.membership = Some(json!({"state": "failed", "membership_hash": "old"}));
        r.ours = refused("no_provider: dial failed");
        assert!(!r.wants_ours(now), "not at once");
        // The refusal is noted just after `now`: a second later than its wait, so the test never
        // races the clock (it failed by microseconds in the 0.21.21 build).
        let later = now + RETRY_TRANSIENT + Duration::from_secs(1);
        assert!(r.wants_ours(later), "a transient refusal is asked again");
        r.ours = refused("credential already used");
        assert!(!r.wants_ours(later), "a used credential isn't");
        assert!(r.holds_sends(), "no usable pass: sends wait");
        r.membership = Some(json!({"state": "active"}));
        assert!(!r.holds_sends());
        r.node_state = Some("Disabled".into());
        r.membership = None;
        assert!(!r.holds_sends(), "RLN off: send as before");
    }

    /// The pump's steps through the stand-ins: state, membership, then ours when the public path
    /// needs funds; ours' later failure on the same old record isn't taken as ours.
    #[test]
    fn the_pump_falls_back_to_ours_and_ignores_an_older_failure() {
        std::env::set_var(ALLOCATOR_ENV, format!("{OUR_ALLOCATOR_PEER}@/ip4/127.0.0.1/tcp/30310"));
        crate::msg::test_stand_in::reset(true);
        crate::msg::test_stand_in::with(|d| d.rln_state = Some(json!({"state": "Ready", "registryId": RELAY_REGISTRY, "rlnIdentifier": "aa".repeat(32)})));
        test_stand_in::with(|m| {
            m.membership = json!({"state": "failed", "membership_hash": "h-old", "failed_reason": "earlier"});
            m.register_reply = json!({"state": "pending", "membership_hash": "h-new"});
        });
        let rln = Arc::new(Mutex::new(Rln::default()));
        pump(&rln, Some("alice")); // rlnState
        pump(&rln, Some("alice")); // get_membership_state
        pump(&rln, Some("alice")); // register_membership (ours)
        let calls: Vec<String> = test_stand_in::with(|m| m.calls.iter().map(|c| c.0.clone()).collect());
        assert_eq!(calls, ["get_membership_state", "register_membership"], "{calls:?}");
        assert!(matches!(lock(&rln).ours, Ours::Asked { .. }));
        assert!(lock(&rln).take_arm("alice").is_ok(), "produce_auth may sign for it now");
        lock(&rln).membership_read_at = None;
        pump(&rln, Some("alice")); // reads the same old failed record
        assert!(matches!(lock(&rln).ours, Ours::Asked { .. }), "the old failure isn't ours");
        test_stand_in::with(|m| m.membership = json!({"state": "failed", "membership_hash": "h-new", "failed_reason": "allocation_failed: credential already used"}));
        lock(&rln).membership_read_at = None;
        pump(&rln, Some("alice"));
        let r = lock(&rln);
        assert_eq!((r.device, r.ours.clone()), (1, Ours::Idle), "slot 0 used: slot 1 next");
    }

    #[test]
    fn statuses_say_the_four_states() {
        let mut r = Rln::default();
        ready(&mut r);
        r.membership = Some(json!({"state": "active", "rate_limit": 100}));
        assert_eq!(r.status_json()["state"], "active");
        assert!(r.status_json()["text"].as_str().unwrap().contains("100 messages"));
        r.membership = Some(json!({"state": "pending"}));
        assert_eq!(r.status_json()["state"], "in_progress");
        r.membership = Some(json!({"state": "unknown", "provisioning": {"step": "awaiting_funding", "payer": "ab", "required": "182000000"}}));
        r.ours = refused("insufficient_balance");
        let s = r.status_json();
        assert_eq!(s["state"], "needs_funds");
        assert_eq!(s["required"], "182000000");
        r.membership = Some(json!({"state": "failed", "failed_reason": "allocation_failed: credential already used"}));
        r.ours = refused("credential already used");
        assert_eq!(r.status_json()["state"], "refused");
        assert!(r.status_json()["text"].as_str().unwrap().contains("two devices per name"));
        r.node_state = Some("Disabled".into());
        assert_eq!(r.status_json()["state"], "off");
        r.node_state = Some("Ready".into());
        r.registry = Some("logos:testnet:fd322d32".into());
        assert!(r.status_json()["text"].as_str().unwrap().contains("update Basecamp"), "an old Basecamp's registry");
        r.node_state = Some("Unsupported".into());
        assert_eq!(r.status_json()["state"], "refused");
    }

    #[test]
    fn arming_limits_produce_auth() {
        let mut r = Rln::default();
        assert!(r.take_arm("alice").is_err(), "nothing open: never signs");
        r.armed = Some(Armed { name: "alice".into(), device: 1, until: Instant::now() + ARM_FOR, left: 2 });
        assert!(r.take_arm("mallory").is_err());
        assert_eq!(r.take_arm("alice").unwrap(), ("alice".to_owned(), 1));
        assert!(r.take_arm("").is_ok());
        assert!(r.take_arm("alice").is_err(), "the arm's signatures are used up");
        r.armed = Some(Armed { name: "alice".into(), device: 0, until: Instant::now() - Duration::from_secs(1), left: 2 });
        assert!(r.take_arm("alice").is_err(), "an expired arm never signs");
    }

    #[test]
    fn produce_requests_are_checked() {
        let ok = json!({"auth_type": AUTH_TYPE, "domain": AUTH_DOMAIN, "action_hex": "AB".repeat(32), "args": "{\"name\":\"alice\",\"device\":0}"});
        assert_eq!(produce_request(&ok.to_string()).unwrap(), ("ab".repeat(32), "alice".to_owned()));
        for bad in [
            json!({"auth_type": "peer-any", "domain": AUTH_DOMAIN, "action_hex": "ab".repeat(32)}),
            json!({"auth_type": AUTH_TYPE, "domain": "account-registry", "action_hex": "ab".repeat(32)}),
            json!({"auth_type": AUTH_TYPE, "domain": AUTH_DOMAIN, "action_hex": "ab"}),
        ] {
            assert!(produce_request(&bad.to_string()).is_err(), "{bad}");
        }
        let out = format!("note\n{{\"payload_hex\":\"{}\",\"account\":\"x\"}}\n", "00".repeat(161));
        assert_eq!(produced(&out).unwrap()["payload_hex"].as_str().unwrap().len(), 322);
        assert!(produced("{\"payload_hex\":\"00\"}").is_err());
    }

    #[test]
    fn options_name_our_allocator_and_the_vector() {
        let o: Value = serde_json::from_str(&ours_options("alice", 1)).unwrap();
        let get = |k: &str| o.as_array().unwrap().iter().find(|e| e["key"] == k).unwrap()["value"].clone();
        assert_eq!(get("auth_type"), AUTH_TYPE);
        assert_eq!(get("auth_provider"), "names");
        assert_eq!(get("delegated"), "true");
        assert_eq!(get("discover"), "false");
        assert_eq!(get("rate_limit"), "100");
        let args: Value = serde_json::from_str(get("auth_args").as_str().unwrap()).unwrap();
        assert_eq!(args, json!({"name": "alice", "device": 1}));
    }

    #[test]
    fn send_errors_in_plain_words() {
        assert!(plain_send_error("RLN membership not found").unwrap().contains("no messaging pass"));
        assert!(plain_send_error("budget_exhausted for epoch 12").unwrap().contains("limit"));
        assert!(plain_send_error("Unable to send within retry time window").is_none());
    }

    #[test]
    fn asking_confirming_and_ready_phases_and_words() {
        let mut r = Rln::default();
        ready(&mut r);

        // Before membership is read: checking / asking.
        let s = r.status_json();
        assert_eq!(s["state"], "checking");
        assert_eq!(s["phase"], "asking");
        assert_eq!(s["text"], "Messaging pass: asking…");

        // Public delegating: in_progress / asking.
        r.membership = Some(json!({"state": "unknown", "provisioning": {"step": "delegating"}}));
        let s = r.status_json();
        assert_eq!(s["state"], "in_progress");
        assert_eq!(s["phase"], "asking");
        assert_eq!(s["text"], "Messaging pass: asking…");

        // Our allocator asked, not yet pending on chain: still asking.
        r.ours = Ours::Asked { at: Instant::now() };
        let s = r.status_json();
        assert_eq!(s["state"], "in_progress");
        assert_eq!(s["phase"], "asking");
        assert_eq!(s["text"], "Messaging pass: asking…");

        // Pass registration sent and waiting to confirm on chain: confirming.
        r.membership = Some(json!({"state": "pending"}));
        let s = r.status_json();
        assert_eq!(s["state"], "in_progress");
        assert_eq!(s["phase"], "confirming");
        assert_eq!(s["text"], "Messaging pass: confirming…");
        r.membership = Some(json!({"state": "pending", "provisioning": {"step": "registering"}}));
        assert_eq!(r.status_json()["phase"], "confirming");

        // "pending" while rln_module still looks for an allocator (0.20.3 does this): still asking,
        // nothing is on the chain yet.
        for step in ["allocating", "delegating", "waiting_for_wallet"] {
            r.membership = Some(json!({"state": "pending", "provisioning": {"step": step}}));
            let s = r.status_json();
            assert_eq!(s["state"], "in_progress", "{step}");
            assert_eq!(s["phase"], "asking", "{step}");
            assert_eq!(s["text"], "Messaging pass: asking…", "{step}");
        }
        // "pending" while it waits for funds: never confirming (needs funds, or asking ours when
        // NAMES_RLN_ALLOCATOR is set, which other tests in this process may do).
        r.membership = Some(json!({"state": "pending", "provisioning": {"step": "awaiting_funding", "required": "187800000"}}));
        assert_ne!(r.status_json()["phase"], "confirming");

        // Usable pass with rate limit: ready (N messages per 10 minutes).
        r.membership = Some(json!({"state": "active", "rate_limit": 100}));
        let s = r.status_json();
        assert_eq!(s["state"], "active");
        assert_eq!(s["phase"], "ready");
        assert_eq!(s["rate_limit"], 100);
        assert_eq!(s["text"], "Messaging pass: ready (100 messages per 10 minutes)");

        // Usable pass without a rate limit figure.
        r.membership = Some(json!({"state": "active"}));
        let s = r.status_json();
        assert_eq!(s["state"], "active");
        assert_eq!(s["phase"], "ready");
        assert_eq!(s["text"], "Messaging pass: ready");

        // Grace period is also usable.
        r.membership = Some(json!({"state": "grace_period", "rate_limit": 50}));
        let s = r.status_json();
        assert_eq!(s["state"], "active");
        assert_eq!(s["phase"], "ready");
        assert_eq!(s["text"], "Messaging pass: ready (50 messages per 10 minutes)");
    }

    #[test]
    fn pump_uses_newly_set_main_name_for_free_pass() {
        std::env::set_var(ALLOCATOR_ENV, format!("{OUR_ALLOCATOR_PEER}@/ip4/127.0.0.1/tcp/30310"));
        crate::msg::test_stand_in::reset(true);
        crate::msg::test_stand_in::with(|d| {
            d.rln_state = Some(json!({"state": "Ready", "registryId": RELAY_REGISTRY, "rlnIdentifier": "bb".repeat(32)}));
        });
        test_stand_in::with(|m| {
            m.calls.clear();
            m.membership = json!({"state": "unknown", "provisioning": {"step": "awaiting_funding", "payer": "ab", "required": "182000000"}});
            m.register_reply = json!({"state": "pending", "membership_hash": "h-new"});
        });
        let rln = Arc::new(Mutex::new(Rln::default()));
        // Without a main name: reads state and membership, does not ask our allocator, reports needs_funds.
        pump(&rln, None);
        pump(&rln, None);
        pump(&rln, None);
        let calls_before: Vec<String> = test_stand_in::with(|m| m.calls.iter().map(|c| c.0.clone()).collect());
        assert_eq!(calls_before, ["get_membership_state"]);
        assert_eq!(lock(&rln).status_json()["state"], "needs_funds");
        assert!(lock(&rln).status_json()["text"].as_str().unwrap().contains("choose a main name"));

        // Once the newly registered name is set as the main name, the next pump asks our allocator with it.
        pump(&rln, Some("satoshi"));
        let calls_after: Vec<(String, Value)> = test_stand_in::with(|m| m.calls.clone());
        assert_eq!(calls_after.len(), 2, "{calls_after:?}");
        assert_eq!(calls_after[1].0, "register_membership");
        let opts: Value = serde_json::from_str(calls_after[1].1[2].as_str().unwrap()).unwrap();
        let auth_args_str = opts.as_array().unwrap().iter().find(|e| e["key"] == "auth_args").unwrap()["value"].as_str().unwrap();
        let auth_args: Value = serde_json::from_str(auth_args_str).unwrap();
        assert_eq!(auth_args, json!({"name": "satoshi", "device": 0}));
        assert_eq!(lock(&rln).take_arm("satoshi").unwrap(), ("satoshi".to_owned(), 0));
    }
}
