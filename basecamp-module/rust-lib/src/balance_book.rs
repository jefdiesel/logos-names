//! The wallet's public accounts as last read, and when each is read again (0.21.18).
//!
//! Before 0.21.18 every balance read sent every public account id of the wallet to the
//! sequencer at once (`names balance`, the `wallet` read's summaries, `module account-list`),
//! which links them as one person's. Now:
//!   - the last known balance (and, on home, the name) of each public account is kept in
//!     `balances-known.json` (mode 600) and shown at once;
//!   - each account is read on its own (one id per read), at most one at a time, with a random
//!     gap between reads: first reads spread over 90 s after the module starts (all read within
//!     about 2 minutes for up to about 9 accounts), then every
//!     5 to 10 minutes, each drawn at random;
//!   - the main account is read first after a start (`first`), not spread like the others;
//!   - an account with something on its way (a send, a registration it pays, a bridge that should
//!     arrive) is read again within 20 to 40 s, and one the person just sent from or to (`soon`)
//!     skips the gap and, if already in flight when marked, is read once more as soon as that read
//!     ends.
//! Spacing only takes away the timing that ties the reads together: they still come from one IP
//! until the RPC goes over Tor.
//!
//! The plan is kept in memory per scope (wallet folder + sequencer), so a restart spreads the
//! reads again. `Scope` is the pure planner (tests drive it with their own clock and draws); the
//! functions below keep one per scope behind a lock.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The file the last known balances are kept in, in the module's folder.
pub const FILE: &str = "balances-known.json";

/// The first read of each account after a start: at a random time within this. With the gap
/// below and the app's 10 s ask, a wallet of up to about 9 public accounts is all read within
/// about 2 minutes; a larger one at about one account per 10 s after that.
pub const LOAD_SPREAD: Duration = Duration::from_secs(90);
/// Between two reads (of any accounts): a random gap in this range.
pub const MIN_GAP: Duration = Duration::from_secs(4);
pub const MAX_GAP: Duration = Duration::from_secs(10);
/// After a read, the account is read again at a random time in this range.
pub const SLOW_MIN: Duration = Duration::from_secs(5 * 60);
pub const SLOW_MAX: Duration = Duration::from_secs(10 * 60);
/// An account with something on its way: read again within this range.
pub const PENDING_MIN: Duration = Duration::from_secs(20);
pub const PENDING_MAX: Duration = Duration::from_secs(40);
/// An account the person just sent from or to.
pub const SOON_MAX: Duration = Duration::from_secs(5);
/// A read that failed (or was dropped because the wallet changed under it).
pub const RETRY_MIN: Duration = Duration::from_secs(30);
pub const RETRY_MAX: Duration = Duration::from_secs(60);

/// A random wait in `[low, high]`, from `random`.
pub fn between(low: Duration, high: Duration, random: u64) -> Duration {
    let span = high.saturating_sub(low).as_millis() as u64;
    low + Duration::from_millis(if span == 0 { 0 } else { random % (span + 1) })
}

/// A random number (0 when the system has none).
pub fn random() -> u64 {
    let mut bytes = [0u8; 8];
    getrandom::getrandom(&mut bytes).map(|()| u64::from_le_bytes(bytes)).unwrap_or(0)
}

/// What is known of one public account: its balance (decimal text), its name (home only, null
/// when it has none or isn't known), and when it was read (seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub balance: String,
    pub name: Value,
    pub at: u64,
}

/// One scope's plan: when each account is read next, the read under way, and the gap.
#[derive(Debug, Default)]
pub struct Scope {
    next: HashMap<String, Instant>,
    in_flight: Option<String>,
    in_flight_since: Option<Instant>,
    not_before: Option<Instant>,
    /// Accounts the person just sent from or to: read next, without the gap.
    soon_due: BTreeSet<String>,
    /// Asked for (`soon`) while their read was under way: read once more as soon as it ends.
    again: BTreeSet<String>,
    /// Accounts already given their start-of-run `first` turn (or already read in this scope),
    /// so repeating `first` on later asks is a no-op even if the account leaves and returns.
    firsted: BTreeSet<String>,
}

/// A read said to be under way for this long without an end is taken as lost (a read that failed
/// before saying so), so one lost read never stops the others.
pub const LOST_AFTER: Duration = Duration::from_secs(120);

impl Scope {
    /// The account to read now, if any: at most one at a time, never before the gap after the
    /// last read, and the one whose turn came first. New accounts get a first read spread over
    /// `LOAD_SPREAD`; accounts in `pending` are brought within `PENDING_MAX`. Accounts no longer
    /// in `accounts` are forgotten.
    pub fn plan(&mut self, accounts: &[String], pending: &BTreeSet<String>, now: Instant, draw: &mut dyn FnMut() -> u64) -> Option<String> {
        self.next.retain(|account, _| accounts.contains(account));
        for account in accounts {
            if !self.next.contains_key(account) {
                self.next.insert(account.clone(), now + between(Duration::ZERO, LOAD_SPREAD, draw()));
            }
        }
        for account in accounts.iter().filter(|account| pending.contains(*account)) {
            let soon = now + between(PENDING_MIN, PENDING_MAX, draw());
            let at = self.next.entry(account.clone()).or_insert(soon);
            if *at > soon {
                *at = soon;
            }
        }
        if self.in_flight_since.is_some_and(|since| now.saturating_duration_since(since) >= LOST_AFTER) {
            if let Some(lost) = self.in_flight.take() {
                self.next.insert(lost, now);
            }
            self.in_flight_since = None;
        }
        if self.in_flight.is_some() {
            return None;
        }
        // An account the person just sent from or to doesn't wait for the gap.
        let soon = self
            .next
            .iter()
            .filter(|(account, at)| **at <= now && self.soon_due.contains(*account))
            .min_by_key(|(account, at)| (**at, (*account).clone()))
            .map(|(account, _)| account.clone());
        if soon.is_none() && self.not_before.is_some_and(|at| now < at) {
            return None;
        }
        let account = match soon {
            Some(account) => account,
            None => self.next.iter().filter(|(_, at)| **at <= now).min_by_key(|(account, at)| (**at, (*account).clone()))?.0.clone(),
        };
        self.soon_due.remove(&account);
        self.firsted.insert(account.clone());
        self.in_flight = Some(account.clone());
        self.in_flight_since = Some(now);
        self.not_before = Some(now + between(MIN_GAP, MAX_GAP, draw()));
        Some(account)
    }

    /// The read of `account` ended: `ok` (its answer kept) or not (tried again within a minute).
    pub fn done(&mut self, account: &str, ok: bool, now: Instant, draw: &mut dyn FnMut() -> u64) {
        if self.in_flight.as_deref() == Some(account) {
            self.in_flight = None;
            self.in_flight_since = None;
        }
        self.firsted.insert(account.to_owned());
        let after = if self.again.remove(account) {
            Duration::ZERO
        } else if ok {
            between(SLOW_MIN, SLOW_MAX, draw())
        } else {
            between(RETRY_MIN, RETRY_MAX, draw())
        };
        self.next.insert(account.to_owned(), now + after);
    }

    /// The person just sent from or to `account`: read next, without waiting for the gap, and
    /// once more right away if a read of `account` is already in flight.
    pub fn soon(&mut self, account: &str, now: Instant, draw: &mut dyn FnMut() -> u64) {
        self.soon_due.insert(account.to_owned());
        if self.in_flight.as_deref() == Some(account) {
            self.again.insert(account.to_owned());
        }
        let soon = now + between(Duration::ZERO, SOON_MAX, draw());
        let at = self.next.entry(account.to_owned()).or_insert(soon);
        if *at > soon {
            *at = soon;
        }
    }

    /// The person looks at `account` now (0.26.10: Refresh, the register page): `soon` with no wait,
    /// so the next `plan` picks it unless a read is under way. No other account's turn moves.
    pub fn ask(&mut self, account: &str, now: Instant) {
        self.soon_due.insert(account.to_owned());
        if self.in_flight.as_deref() == Some(account) {
            self.again.insert(account.to_owned());
        }
        let due = now.checked_sub(Duration::from_millis(1)).unwrap_or(now);
        let at = self.next.entry(account.to_owned()).or_insert(due);
        if *at > due {
            *at = due;
        }
    }

    /// `account` is read first after a start: its first read is due now, not spread like the others.
    /// No-op once `account` has been picked or read in this scope (`in_flight` or `firsted`).
    /// Note: `firsted` is only recorded when `account` is actually picked by `plan` (or `done`),
    /// so an early startup call before `account` enters `accounts` does not burn its first-read turn.
    pub fn first(&mut self, account: &str, now: Instant) {
        if self.in_flight.as_deref() == Some(account) || self.firsted.contains(account) {
            return;
        }
        let earlier = now.checked_sub(Duration::from_millis(1)).unwrap_or(now);
        let at = self.next.entry(account.to_owned()).or_insert(earlier);
        if *at > earlier {
            *at = earlier;
        }
    }

    /// The read under way, if any.
    pub fn in_flight(&self) -> Option<&str> {
        self.in_flight.as_deref()
    }

    /// When `account` is read next (tests).
    #[cfg(test)]
    pub fn next_of(&self, account: &str) -> Option<Instant> {
        self.next.get(account).copied()
    }
}

/// The scope of a wallet's reads: its folder and the sequencer read.
pub fn scope_of(wallet: &Path, sequencer: &str) -> String {
    format!("{}|{}", wallet.display(), sequencer)
}

static PLANS: Mutex<BTreeMap<String, Scope>> = Mutex::new(BTreeMap::new());

fn plans() -> std::sync::MutexGuard<'static, BTreeMap<String, Scope>> {
    PLANS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `Scope::plan` for `scope`, with real draws.
pub fn plan(scope: &str, accounts: &[String], pending: &BTreeSet<String>) -> Option<String> {
    plans().entry(scope.to_owned()).or_default().plan(accounts, pending, Instant::now(), &mut random)
}

/// `Scope::done` for `scope`.
pub fn done(scope: &str, account: &str, ok: bool) {
    plans().entry(scope.to_owned()).or_default().done(account, ok, Instant::now(), &mut random);
}

/// `Scope::first` for `scope`.
pub fn first(scope: &str, account: &str) {
    plans().entry(scope.to_owned()).or_default().first(account, Instant::now());
}

/// Every account `scope` plans to read, so that asking for one doesn't drop the others (`Scope::plan`).
pub fn planned(scope: &str) -> Vec<String> {
    plans().get(scope).map(|plan| plan.next.keys().cloned().collect()).unwrap_or_default()
}

/// `soon` in every scope of `wallet` (the zone in use may read it from another sequencer).
pub fn soon_in_wallet(wallet: &Path, accounts: &[String]) {
    let prefix = format!("{}|", wallet.display());
    let mut plans = plans();
    for (_, plan) in plans.iter_mut().filter(|(scope, _)| scope.starts_with(&prefix)) {
        for account in accounts {
            plan.soon(account, Instant::now(), &mut random);
        }
    }
}

/// `Scope::ask` in every scope of `wallet`: the names' sequencer and the bridge network's reads are
/// planned apart, and both show this account.
pub fn ask_in_wallet(wallet: &Path, account: &str) {
    let prefix = format!("{}|", wallet.display());
    for (_, plan) in plans().iter_mut().filter(|(scope, _)| scope.starts_with(&prefix)) {
        plan.ask(account, Instant::now());
    }
}

/// Tests: `Scope::ask` in `scope`.
#[cfg(test)]
pub fn ask_in_scope(scope: &str, account: &str) {
    plans().entry(scope.to_owned()).or_default().ask(account, Instant::now());
}

/// Tests: every account of `scope` due now, and no gap.
#[cfg(test)]
pub fn all_due_now(scope: &str) {
    let mut plans = plans();
    let plan = plans.entry(scope.to_owned()).or_default();
    let now = Instant::now();
    for at in plan.next.values_mut() {
        *at = now;
    }
    plan.not_before = None;
}

/// Tests: every account of each scope `pick` takes due now, and no gap.
#[cfg(test)]
pub fn all_due_now_where(pick: impl Fn(&str) -> bool) {
    let mut plans = plans();
    let now = Instant::now();
    for (_, plan) in plans.iter_mut().filter(|(scope, _)| pick(scope)) {
        for at in plan.next.values_mut() {
            *at = now;
        }
        plan.not_before = None;
    }
}

/// Tests: `accounts` of `scope` count as read once since the start. With the short first-read gap
/// (JEF-4) paused, every read already uses `MIN_GAP..=MAX_GAP`, so there is nothing to mark.
#[cfg(test)]
pub fn past_first_reads(scope: &str, accounts: &[String]) {
    let _ = (scope, accounts);
}

/// Tests: how long until `account` is read again in `scope`.
#[cfg(test)]
pub fn next_in(scope: &str, account: &str) -> Option<Duration> {
    plans().get(scope)?.next_of(account).map(|at| at.saturating_duration_since(Instant::now()))
}

/// Tests: no gap before the next read in `scope`.
#[cfg(test)]
pub fn no_gap(scope: &str) {
    plans().entry(scope.to_owned()).or_default().not_before = None;
}

/// The read under way in `scope`, if any.
#[cfg_attr(not(test), allow(dead_code))]
pub fn in_flight(scope: &str) -> Option<String> {
    plans().get(scope).and_then(|plan| plan.in_flight().map(str::to_owned))
}

/// Every account known in `scope`, as kept in `dir`.
pub fn known(dir: &Path, scope: &str) -> BTreeMap<String, Known> {
    let all = load(dir);
    let Some(accounts) = all.get(scope).and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    accounts
        .iter()
        .filter_map(|(account, row)| {
            Some((
                account.clone(),
                Known {
                    balance: row["balance"].as_str().filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))?.to_owned(),
                    name: row.get("name").cloned().unwrap_or(Value::Null),
                    at: row["at"].as_u64().unwrap_or(0),
                },
            ))
        })
        .collect()
}

/// Keeps what was read of `account` in `scope`. `name` None keeps the name known before.
pub fn keep(dir: &Path, scope: &str, account: &str, balance: u128, name: Option<Value>, at: u64) {
    let mut all = load(dir);
    let accounts = all.entry(scope.to_owned()).or_insert_with(|| Value::Object(Map::new()));
    if !accounts.is_object() {
        *accounts = Value::Object(Map::new());
    }
    let Some(accounts) = accounts.as_object_mut() else { return };
    let name = name.unwrap_or_else(|| accounts.get(account).and_then(|row| row.get("name")).cloned().unwrap_or(Value::Null));
    accounts.insert(account.to_owned(), json!({ "balance": balance.to_string(), "name": name, "at": at }));
    save(dir, &all);
}

fn load(dir: &Path) -> Map<String, Value> {
    std::fs::read(dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

fn save(dir: &Path, all: &Map<String, Value>) {
    let _ = std::fs::create_dir_all(dir);
    let _ = crate::cli::write_private(&dir.join(FILE), Value::Object(all.clone()).to_string().as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draws(values: &[u64]) -> impl FnMut() -> u64 + '_ {
        let mut at = 0;
        move || {
            let value = values[at % values.len()];
            at += 1;
            value
        }
    }

    fn accounts(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("Public/A{i}")).collect()
    }

    /// At a start, no account is read at once together: one at a time, each after a gap of at
    /// least MIN_GAP, the first reads spread over LOAD_SPREAD.
    #[test]
    fn a_start_reads_one_account_at_a_time_spaced_over_two_minutes() {
        let start = Instant::now();
        let mut plan = Scope::default();
        let list = accounts(8);
        let mut draw = random;
        let mut reads: Vec<(Duration, String)> = Vec::new();
        let mut t = Duration::ZERO;
        while t <= Duration::from_secs(400) {
            let now = start + t;
            if let Some(account) = plan.plan(&list, &BTreeSet::new(), now, &mut draw) {
                assert!(plan.plan(&list, &BTreeSet::new(), now, &mut draw).is_none(), "one read at a time");
                reads.push((t, account.clone()));
                plan.done(&account, true, now + Duration::from_secs(1), &mut draw);
            }
            t += Duration::from_secs(1);
        }
        // Every account once in the first 2 minutes plus the gaps (8 reads, gaps at most 15 s).
        let first: BTreeSet<&String> = reads.iter().filter(|(t, _)| *t <= LOAD_SPREAD + MAX_GAP * 8).map(|(_, a)| a).collect();
        assert_eq!(first.len(), 8, "{reads:?}");
        for pair in reads.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= MIN_GAP, "{reads:?}");
        }
        // After its read, an account waits at least SLOW_MIN.
        for account in &list {
            let times: Vec<Duration> = reads.iter().filter(|(_, a)| a == account).map(|(t, _)| *t).collect();
            for pair in times.windows(2) {
                assert!(pair[1] - pair[0] >= SLOW_MIN, "{account}: {times:?}");
            }
        }
    }

    /// 0.26.10: an account the person looks at is the next one read, with no wait and no gap, and no
    /// other account's turn moves; then it waits its 5 to 10 minutes again.
    #[test]
    fn an_account_asked_for_is_read_at_once_and_alone() {
        let start = Instant::now();
        let mut plan = Scope::default();
        let list = accounts(3);
        let mut draw = draws(&[4_000, 90_000]);
        for account in &list {
            plan.done(account, true, start, &mut draw);
        }
        let turns: Vec<_> = list.iter().map(|account| plan.next_of(account)).collect();
        let now = start + Duration::from_secs(30);
        plan.not_before = Some(now + Duration::from_secs(8));
        plan.ask(&list[2], now);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), now, &mut draw), Some(list[2].clone()));
        plan.done(&list[2], true, now, &mut draw);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), now + Duration::from_secs(60), &mut draw), None, "nothing else was brought forward");
        assert_eq!((plan.next_of(&list[0]), plan.next_of(&list[1])), (turns[0], turns[1]));
        assert!(plan.next_of(&list[2]).unwrap() >= now + SLOW_MIN);
        // Asked for while it is being read: that read began before the ask, so once more after it.
        let later = now + SLOW_MAX * 2;
        plan.ask(&list[2], later);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), later, &mut draw), Some(list[2].clone()));
        plan.ask(&list[2], later);
        plan.done(&list[2], true, later, &mut draw);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), later, &mut draw), Some(list[2].clone()));
    }

    #[test]
    fn pending_and_just_sent_accounts_come_sooner_and_the_rest_waits() {
        let start = Instant::now();
        let mut plan = Scope::default();
        let list = accounts(3);
        let mut draw = draws(&[10_000, 3_000, 7_000, 500]);
        // All read once, then nothing due for 5 minutes.
        for account in &list {
            plan.done(account, true, start, &mut draw);
        }
        assert_eq!(plan.plan(&list, &BTreeSet::new(), start + Duration::from_secs(60), &mut draw), None);
        // A1 has a send on its way: read within PENDING_MAX, and only A1.
        let pending: BTreeSet<String> = [list[1].clone()].into();
        let now = start + Duration::from_secs(60);
        assert_eq!(plan.plan(&list, &pending, now, &mut draw), None);
        let at = plan.next_of(&list[1]).unwrap();
        assert!(at >= now + PENDING_MIN && at <= now + PENDING_MAX, "{:?}", at - now);
        assert_eq!(plan.plan(&list, &pending, at, &mut draw), Some(list[1].clone()));
        plan.done(&list[1], true, at, &mut draw);
        // The person sends from A2 to A0: both within SOON_MAX (after the gap), A1 isn't.
        let sent = at + Duration::from_secs(1);
        plan.soon(&list[2], sent, &mut draw);
        plan.soon(&list[0], sent, &mut draw);
        let mut read = Vec::new();
        let mut t = sent;
        while t < sent + Duration::from_secs(60) {
            if let Some(account) = plan.plan(&list, &BTreeSet::new(), t, &mut draw) {
                read.push(account.clone());
                plan.done(&account, true, t, &mut draw);
            }
            t += Duration::from_secs(1);
        }
        read.sort();
        assert_eq!(read, vec![list[0].clone(), list[2].clone()]);
    }

    #[test]
    fn a_failed_read_is_tried_again_within_a_minute_and_others_are_not_blocked() {
        let start = Instant::now();
        let mut plan = Scope::default();
        let list = accounts(2);
        let mut draw = draws(&[0]);
        let first = plan.plan(&list, &BTreeSet::new(), start, &mut draw).unwrap();
        plan.done(&first, false, start, &mut draw);
        let at = plan.next_of(&first).unwrap();
        assert!(at >= start + RETRY_MIN && at <= start + RETRY_MAX);
        let second = plan.plan(&list, &BTreeSet::new(), start + MAX_GAP, &mut draw).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn a_read_that_never_ends_is_taken_as_lost_after_two_minutes() {
        let start = Instant::now();
        let mut plan = Scope::default();
        let list = accounts(2);
        let mut draw = draws(&[0]);
        let first = plan.plan(&list, &BTreeSet::new(), start, &mut draw).unwrap();
        assert_eq!(plan.plan(&list, &BTreeSet::new(), start + Duration::from_secs(60), &mut draw), None);
        let again = plan.plan(&list, &BTreeSet::new(), start + LOST_AFTER, &mut draw);
        assert!(again.is_some());
        let _ = first;
    }

    #[test]
    fn known_balances_are_kept_private_and_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("names-balance-book-{}-{}", std::process::id(), random()));
        let _ = std::fs::remove_dir_all(&dir);
        let scope = scope_of(Path::new("/w"), "https://seq");
        assert!(known(&dir, &scope).is_empty());
        keep(&dir, &scope, "Public/A", 1500, Some(Value::from("alice")), 100);
        keep(&dir, &scope, "Public/B", 0, None, 101);
        keep(&dir, &scope, "Public/A", 1200, None, 102);
        let kept = known(&dir, &scope);
        assert_eq!(kept["Public/A"], Known { balance: "1200".into(), name: Value::from("alice"), at: 102 });
        assert_eq!(kept["Public/B"].balance, "0");
        assert!(known(&dir, &scope_of(Path::new("/w"), "https://other")).is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_reads_the_main_account_first_regardless_of_draws() {
        let start = Instant::now();
        let list = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        for seed in [0u64, 1, 42, 90_000, u64::MAX] {
            let mut plan = Scope::default();
            let values = [seed, seed.wrapping_add(17), seed.wrapping_add(5000)];
            let mut draw = draws(&values);
            plan.first("b", start);
            assert_eq!(plan.plan(&list, &BTreeSet::new(), start, &mut draw), Some("b".to_owned()));
        }
    }

    #[test]
    fn first_only_applies_once_per_scope() {
        let start = Instant::now();
        let list = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let mut plan = Scope::default();
        let values = [10_000u64, 20_000, 30_000];
        let mut draw = draws(&values);
        plan.first("b", start);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), start, &mut draw), Some("b".to_owned()));
        // Calling first again while in flight is a no-op.
        plan.first("b", start + Duration::from_millis(200));
        let ended = start + Duration::from_millis(500);
        plan.done("b", true, ended, &mut draw);
        // Calling first again after done must not return "b" before its gap.
        plan.first("b", ended);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), ended, &mut draw), None);
        // Even after the gap passes, "b" stays on its slow schedule.
        let after_gap = start + MAX_GAP + Duration::from_secs(1);
        plan.first("b", after_gap);
        assert_ne!(plan.plan(&list, &BTreeSet::new(), after_gap, &mut draw), Some("b".to_owned()));
        assert!(plan.next_of("b").is_some_and(|at| at >= ended + SLOW_MIN));
        // Even if "b" temporarily leaves the list and comes back, first stays a no-op.
        let without_b = vec!["a".to_owned(), "c".to_owned()];
        let later = after_gap + Duration::from_secs(1);
        let _ = plan.plan(&without_b, &BTreeSet::new(), later, &mut draw);
        plan.first("b", later);
        assert!(plan.next_of("b").is_none());
    }

    #[test]
    fn first_still_reads_main_first_after_startup_plan_without_main() {
        let start = Instant::now();
        let mut plan = Scope::default();
        let values = [28_000u64, 49_000, 60_000, 70_000];
        let mut draw = draws(&values);
        // Startup call before wallet accounts loaded: `accounts` is empty or holds only a watched account.
        plan.first("Public/main", start);
        assert_eq!(plan.plan(&["Public/watched".to_owned()], &BTreeSet::new(), start, &mut draw), None);
        // Wallet accounts arrive a second later: `Public/main` must still be picked FIRST.
        let t1 = start + Duration::from_secs(1);
        let full = vec!["Public/watched".to_owned(), "Public/alpha".to_owned(), "Public/main".to_owned()];
        plan.first("Public/main", t1);
        assert_eq!(plan.plan(&full, &BTreeSet::new(), t1, &mut draw), Some("Public/main".to_owned()));
    }

    #[test]
    fn soon_while_in_flight_rereads_on_done_and_skips_the_gap() {
        let start = Instant::now();
        let list = accounts(3);
        let mut plan = Scope::default();
        let mut draw = draws(&[0, 5_000, 10_000]);
        // Start reading A0; mark A0 soon while it is in flight.
        plan.first(&list[0], start);
        assert_eq!(plan.plan(&list, &BTreeSet::new(), start, &mut draw), Some(list[0].clone()));
        plan.soon(&list[0], start + Duration::from_secs(1), &mut draw);
        let ended = start + Duration::from_secs(2);
        plan.done(&list[0], true, ended, &mut draw);
        assert!(plan.next_of(&list[0]).is_some_and(|at| at <= ended), "in-flight soon must be due at once on done");

        // With not_before still ahead, a soon account is planned at once and an ordinary due account is not.
        let mut gap_plan = Scope::default();
        let mut gap_draw = draws(&[0]);
        gap_plan.first(&list[0], start);
        gap_plan.first(&list[1], start);
        gap_plan.first(&list[2], start);
        // First read sets not_before = start + MIN_GAP (draw 0).
        assert_eq!(gap_plan.plan(&list, &BTreeSet::new(), start, &mut gap_draw), Some(list[0].clone()));
        gap_plan.done(&list[0], true, start + Duration::from_secs(1), &mut gap_draw);
        let inside_gap = start + Duration::from_secs(1);
        // Ordinary due accounts A1 and A2 wait for not_before.
        assert_eq!(gap_plan.plan(&list, &BTreeSet::new(), inside_gap, &mut gap_draw), None);
        // Marking A2 soon (draw 0 -> due now) skips the gap and plans A2 immediately.
        gap_plan.soon(&list[2], inside_gap, &mut gap_draw);
        assert_eq!(gap_plan.plan(&list, &BTreeSet::new(), inside_gap, &mut gap_draw), Some(list[2].clone()));
    }
}
