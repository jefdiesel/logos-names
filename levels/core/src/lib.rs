//! The Level Builder public directory on LEZ: a plain on-chain list of shared
//! platformer levels and games, read directly with account reads and no indexer.
//!
//! Like the board and the registry, all logic lives here so it can be tested on
//! the host; the guest (`levels/methods`) only wires [`handle`] to the LEZ
//! runtime.
//!
//! # Accounts (all PDAs of this program)
//!
//! - `dir` ([`dir_address`]): [`Directory`], holding the monotonic entry `count`.
//! - `entry/<index u64 big-endian>` ([`entry_address`]): [`Entry`], one shared
//!   level or game, numbered from `0` to `count - 1`.
//! - `cid/<sha256(cid)>` ([`seen_address`]): [`Seen`], a marker written once
//!   per ChunkTech CID so the same CID cannot be shared twice.
//!
//! # Who can change what
//!
//! - **Sharing** ([`Instruction::Share`]): any **public** account that holds an
//!   LNS top-level name in the pinned [`REGISTRY`] may share a level or game.
//!   The program verifies name ownership by sending [`require_holder`] to the
//!   registry's record actor (the same pattern as `board_core`), then asks `dir`
//!   to assign the next index, mark the CID seen, and write the entry. There is
//!   no fee other than the normal transaction fee, and no admin or owner key.
//! - **Hiding** ([`Instruction::Hide`]): only the entry's original `author`
//!   account may mark its entry `hidden = true` (readers skip hidden entries).
//!   Entries are never deleted, and hidden CIDs stay marked as seen.
//! - **Root-only instructions**: in LEZ 0.4 a signature authorizes the signer in
//!   every program a transaction reaches, so instructions are accepted only as
//!   the transaction's own root message (`input.from.is_none()`). Internal
//!   effects are accepted only from this program's own actors
//!   (`input.from_own_program()`).
//!
//! # Concurrency and public-only shares
//!
//! Shares are public on purpose (a shared level is public). Because every share
//! increments the single `dir` counter, two shares in the same block are ordered
//! by the sequencer. A private-account share is **not supported**: a private
//! transaction is proved against stale state and would race on the `dir`
//! counter, and the LEZ 0.4 wallet's blinded alias presentation is refused by
//! the `from == entry.author` check.
//!
//! # What readers must re-check
//!
//! - **Level metadata**: the program cannot fetch or parse ChunkTech level
//!   files, so `width`, `height`, `bytes`, and `difficulty` are what the
//!   sharer's app reported (bounds-checked on chain). Readers MUST re-check
//!   those values against the fetched level file rather than trusting them
//!   blindly.
//! - **LNS name**: the program cannot derive a name's on-chain identifier
//!   (Argon2id, 64 MiB), so `Share` carries both `name_id` (the v8 `slot_id`
//!   checked against [`REGISTRY`]) and the bare `name` string. Readers MUST
//!   verify locally that `tiered_id(Argon2id(entry.name), tier) == entry.name_id`
//!   before trusting `entry.name`, and drop or ignore spoofed names.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};
use names_core::{NameId, owner_tag, record_address, validate_label};

/// Default pinned LNS registry: registry v8 on the official LEZ v0.4.1 testnet.
pub const DEFAULT_REGISTRY_BASE58: &str = "7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U";

/// The names registry this directory trusts, pinned at build time so nobody can
/// pass a look-alike registry that claims they hold a name. Override with
/// `LOGOS_LEVELS_REGISTRY` (64 lowercase hex characters); defaults to registry
/// v8 of the official LEZ v0.4.1 testnet (`7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`).
/// Changing it changes the guest's image ID.
pub const REGISTRY: AccountId = match option_env!("LOGOS_LEVELS_REGISTRY") {
    Some(hex) => AccountId::new(hex_id(hex.as_bytes())),
    None => AccountId::new(hex_id(
        b"601f0e0e0fac3aad26611ea9d5ab4ff370ab2e807f8811c80361f281f105e467",
    )),
};

const fn hex_id(hex: &[u8]) -> [u8; 32] {
    const fn nibble(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("LOGOS_LEVELS_REGISTRY must be lowercase hex"),
        }
    }
    assert!(
        hex.len() == 64,
        "LOGOS_LEVELS_REGISTRY must be 64 hex characters"
    );
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (nibble(hex[2 * i]) << 4) | nibble(hex[2 * i + 1]);
        i += 1;
    }
    out
}

/// Tag of `names_core::Message::RequireHolder`.
const REGISTRY_REQUIRE_HOLDER: u8 = 2;

/// Layout version of every account this program writes.
pub const VERSION: u8 = 1;
/// Entry kind: a single platformer level.
pub const KIND_LEVEL: u8 = 1;
/// Entry kind: a multi-level game.
pub const KIND_GAME: u8 = 2;
/// Longest ChunkTech CID accepted (same limit as `board_core`).
pub const MAX_CID_LEN: usize = 100;
/// Longest level key accepted (`[a-z0-9-_]`).
pub const MAX_KEY_LEN: usize = 32;
/// Longest level title accepted, in Unicode scalar values.
pub const MAX_TITLE_LEN: usize = 64;
/// Minimum level width in cells.
pub const MIN_WIDTH: u32 = 1;
/// Maximum level width in cells.
pub const MAX_WIDTH: u32 = 65_535;
/// Minimum level height in cells.
pub const MIN_HEIGHT: u16 = 1;
/// Maximum level height in cells.
pub const MAX_HEIGHT: u16 = 1_024;
/// Minimum file size in bytes.
pub const MIN_BYTES: u32 = 1;
/// Maximum file size in bytes (16 MiB).
pub const MAX_BYTES: u32 = 16 * 1024 * 1024;
/// Maximum difficulty rating (`0` = not given, `1..=5`).
pub const MAX_DIFFICULTY: u8 = 5;
/// How far the block's timestamp may run ahead of the `now` an instruction claims.
pub const TIME_WINDOW_MS: u64 = 10 * 60 * 1000;

/// PDA seed domains.
pub const DIR_DOMAIN: &[u8] = b"logos-levels/v1/dir";
pub const ENTRY_DOMAIN: &[u8] = b"logos-levels/v1/entry/";
pub const CID_DOMAIN: &[u8] = b"logos-levels/v1/cid/";

/// The single directory counter account (`dir`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Directory {
    pub version: u8,
    /// Number of entries ever shared; valid indices are `0..count`.
    pub count: u64,
}

/// One shared level or game (`entry/<index u64 big-endian>`).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Entry {
    pub version: u8,
    /// Position in the directory, starting from `0`.
    pub index: u64,
    /// ChunkTech CID of the level or game file.
    pub cid: String,
    /// `1` = level ([`KIND_LEVEL`]), `2` = game ([`KIND_GAME`]).
    pub kind: u8,
    /// Slug/key (`1..=32` chars of `[a-z0-9-_]`).
    pub key: String,
    /// The dev's own level or game title (`1..=64` chars, no control characters).
    pub title: String,
    /// On-chain LNS v8 `slot_id` verified via [`require_holder`] against [`REGISTRY`].
    pub name_id: NameId,
    /// The dev's bare top-level LNS name. Readers MUST verify `name` derives to `name_id`.
    pub name: String,
    /// The public account that signed the share and is allowed to hide it.
    pub author: AccountId,
    /// Level length in cells (`1..=65535`); reported by the sharer, re-checked by readers.
    pub width: u32,
    /// Level height in cells (`1..=1024`); reported by the sharer, re-checked by readers.
    pub height: u16,
    /// File size in bytes (`1..=16 MiB`); reported by the sharer, re-checked by readers.
    pub bytes: u32,
    /// Difficulty rating (`0` = not given, `1..=5`); reported by the sharer.
    pub difficulty: u8,
    /// Share time in milliseconds since the Unix epoch, bounded by [`TIME_WINDOW_MS`].
    pub at: u64,
    /// Set by `author` via [`Instruction::Hide`]. Readers skip hidden entries.
    pub hidden: bool,
}

/// Deduplication marker at `cid/<sha256(cid)>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Seen {
    pub version: u8,
    /// Directory index of the entry that claimed this CID.
    pub index: u64,
}

/// Top-level message accepted by this program.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Message {
    /// `0x00`: Root transaction instruction sent to the signer's own actor.
    Instruction(Instruction),
    /// `0x01`: Internal self-effect sent between actors of this program.
    Effect(Effect),
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Instruction {
    /// `0x00`: Share a new level or game.
    /// Root actor: `(signer, program)`, signed by the public `signer` account.
    /// Also declare the actors from [`share_actors`].
    Share {
        name_id: NameId,
        kind: u8,
        cid: String,
        key: String,
        title: String,
        name: String,
        width: u32,
        height: u16,
        bytes: u32,
        difficulty: u8,
        now: u64,
    },
    /// `0x01`: Hide an existing entry. Only the entry's `author` may call this.
    /// Root actor: `(author, program)`. Also declare [`hide_actors`].
    Hide { index: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Effect {
    /// To `dir` from the sharer's actor: allocate `index = count`, bump `count`,
    /// mark the CID seen, and write the entry.
    Append(Entry),
    /// To `cid/<sha256(cid)>` from `dir`: write [`Seen`] once (refuses duplicates).
    MarkSeen { cid: String, index: u64 },
    /// To `entry/<index>` from `dir`: write [`Entry`] once.
    WriteEntry(Entry),
    /// To `entry/<index>` from `author`: set `hidden = true` if `entry.author == author`.
    HideEntry { author: AccountId, index: u64 },
}

// --- addresses ------------------------------------------------------------------------------

#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    use risc0_zkvm::sha::{Impl, Sha256 as _};
    let digest = Impl::hash_bytes(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

fn seed(parts: &[&[u8]]) -> PdaSeed {
    PdaSeed::new(sha256(&parts.concat()))
}

#[must_use]
pub fn dir_seed() -> PdaSeed {
    seed(&[DIR_DOMAIN])
}

#[must_use]
pub fn entry_seed(index: u64) -> PdaSeed {
    seed(&[ENTRY_DOMAIN, &index.to_be_bytes()])
}

#[must_use]
pub fn seen_seed(cid: &str) -> PdaSeed {
    seed(&[CID_DOMAIN, &sha256(cid.as_bytes())])
}

#[must_use]
pub fn dir_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &dir_seed())
}

#[must_use]
pub fn entry_address(program: &AccountId, index: u64) -> AccountId {
    AccountId::for_public_pda(program, &entry_seed(index))
}

#[must_use]
pub fn seen_address(program: &AccountId, cid: &str) -> AccountId {
    AccountId::for_public_pda(program, &seen_seed(cid))
}

/// Every actor a `Share` reaches besides its root `(signer, program)`.
#[must_use]
pub fn share_actors(
    program: &AccountId,
    name_id: &NameId,
    next_index: u64,
    cid: &str,
) -> Vec<Actor> {
    vec![
        Actor::new(record_address(&REGISTRY, name_id), REGISTRY),
        Actor::new(dir_address(program), *program),
        Actor::new(seen_address(program, cid), *program),
        Actor::new(entry_address(program, next_index), *program),
    ]
}

/// Every actor a `Hide` reaches besides its root `(author, program)`.
#[must_use]
pub fn hide_actors(program: &AccountId, index: u64) -> Vec<Actor> {
    vec![Actor::new(entry_address(program, index), *program)]
}

/// Asks the pinned LNS registry to refuse unless `signer` holds `name_id`.
#[must_use]
pub fn require_holder(name_id: &NameId, signer: &AccountId) -> SyncMessage {
    let mut message = vec![REGISTRY_REQUIRE_HOLDER];
    message.extend_from_slice(&owner_tag(name_id, signer));
    SyncMessage {
        to: Actor::new(record_address(&REGISTRY, name_id), REGISTRY),
        message,
        pda_seeds: Default::default(),
        grants: Default::default(),
    }
}

// --- validation -----------------------------------------------------------------------------

/// Same CID rule as `board_core`: 1–100 ASCII letters and digits.
pub fn check_cid(cid: &str) {
    assert!(
        !cid.is_empty()
            && cid.len() <= MAX_CID_LEN
            && cid.bytes().all(|b| b.is_ascii_alphanumeric()),
        "a CID is 1-{MAX_CID_LEN} ASCII letters and digits"
    );
}

/// A level/game key: 1–32 ASCII characters of `a-z`, `0-9`, `-`, `_`.
pub fn check_key(key: &str) {
    assert!(
        !key.is_empty()
            && key.len() <= MAX_KEY_LEN
            && key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'),
        "a key is 1-{MAX_KEY_LEN} characters of a-z, 0-9, - and _"
    );
}

/// A level/game title: 1–64 Unicode characters, not blank, no control characters.
pub fn check_title(title: &str) {
    let chars = title.chars().count();
    assert!(
        (1..=MAX_TITLE_LEN).contains(&chars) && !title.trim().is_empty(),
        "a title is 1-{MAX_TITLE_LEN} non-blank characters"
    );
    assert!(
        !title.chars().any(char::is_control),
        "a title may not contain control characters"
    );
}

/// Entry kind: `1` (level) or `2` (game).
pub fn check_kind(kind: u8) {
    assert!(
        kind == KIND_LEVEL || kind == KIND_GAME,
        "kind must be {KIND_LEVEL} (level) or {KIND_GAME} (game)"
    );
}

/// Level metadata bounds (`width`, `height`, `bytes`, `difficulty`).
pub fn check_metrics(width: u32, height: u16, bytes: u32, difficulty: u8) {
    assert!(
        (MIN_WIDTH..=MAX_WIDTH).contains(&width),
        "width must be {MIN_WIDTH}..={MAX_WIDTH}"
    );
    assert!(
        (MIN_HEIGHT..=MAX_HEIGHT).contains(&height),
        "height must be {MIN_HEIGHT}..={MAX_HEIGHT}"
    );
    assert!(
        (MIN_BYTES..=MAX_BYTES).contains(&bytes),
        "bytes must be {MIN_BYTES}..={MAX_BYTES}"
    );
    assert!(
        difficulty <= MAX_DIFFICULTY,
        "difficulty must be 0..={MAX_DIFFICULTY}"
    );
}

// --- the program ----------------------------------------------------------------------------

fn to_bytes<T: BorshSerialize>(value: &T) -> Vec<u8> {
    borsh::to_vec(value).expect("borsh serialization is infallible")
}

fn effect_to(seed: PdaSeed, program: &AccountId, effect: Effect) -> SyncMessage {
    // Carrying the seed lets this program admit new public PDAs itself.
    SyncMessage::new(
        Actor::new(AccountId::for_public_pda(program, &seed), *program),
        &Message::Effect(effect),
    )
    .with_pda_seeds([seed])
}

fn effect_existing(to: AccountId, program: &AccountId, effect: Effect) -> SyncMessage {
    SyncMessage::new(Actor::new(to, *program), &Message::Effect(effect))
}

fn bounded(response: Response, now: u64) -> Response {
    let end = now.checked_add(TIME_WINDOW_MS).expect("now is too large");
    response
        .try_timestamp_window(now..end)
        .expect("a window of positive length")
}

/// Handles a message to one of this program's actors. The guest's entry point.
#[must_use]
pub fn handle(input: &ReceiveInput, message: Message) -> Response {
    match message {
        Message::Instruction(instruction) => instruct(input, instruction),
        Message::Effect(effect) => {
            assert!(
                input.from_own_program(),
                "only this program may send an effect"
            );
            apply(input, effect)
        }
    }
}

/// Turns a signer's root instruction into registry checks and internal effects.
#[must_use]
pub fn instruct(input: &ReceiveInput, instruction: Instruction) -> Response {
    assert!(
        input.from.is_none(),
        "an instruction must be the transaction's root message"
    );
    assert!(input.is_authorized(), "the signer must sign");
    let program = input.receiver.program_account_id;
    let signer = input.receiver.account_id;
    match instruction {
        Instruction::Share {
            name_id,
            kind,
            cid,
            key,
            title,
            name,
            width,
            height,
            bytes,
            difficulty,
            now,
        } => {
            check_cid(&cid);
            check_key(&key);
            check_title(&title);
            check_kind(kind);
            check_metrics(width, height, bytes, difficulty);
            validate_label(&name).unwrap_or_else(|reason| panic!("{reason}"));
            assert!(now > 0, "now must be positive milliseconds");
            let draft = Entry {
                version: VERSION,
                index: 0,
                cid,
                kind,
                key,
                title,
                name_id,
                name,
                author: signer,
                width,
                height,
                bytes,
                difficulty,
                at: now,
                hidden: false,
            };
            bounded(
                Response::keep_state()
                    .send(require_holder(&name_id, &signer))
                    .send(effect_to(dir_seed(), &program, Effect::Append(draft))),
                now,
            )
        }
        Instruction::Hide { index } => Response::keep_state().send(effect_existing(
            entry_address(&program, index),
            &program,
            Effect::HideEntry {
                author: signer,
                index,
            },
        )),
    }
}

/// Applies one internal effect to the actor it targets.
#[must_use]
pub fn apply(input: &ReceiveInput, effect: Effect) -> Response {
    let program = input.receiver.program_account_id;
    let here = input.receiver.account_id;
    let from = input.from.expect("an effect has a sender").account_id;
    match effect {
        Effect::Append(mut entry) => {
            assert!(here == dir_address(&program), "append: not the dir account");
            assert!(
                from == entry.author,
                "append: the author must present its own public account ID"
            );
            assert!(!entry.hidden, "append: a new entry cannot start hidden");
            let mut dir = if input.pre_state.is_empty() {
                Directory {
                    version: VERSION,
                    count: 0,
                }
            } else {
                let loaded: Directory =
                    borsh::from_slice(&input.pre_state).expect("dir holds a valid Directory");
                assert!(loaded.version == VERSION, "dir has unknown version");
                loaded
            };
            let index = dir.count;
            dir.count = dir.count.checked_add(1).expect("directory count overflow");
            entry.index = index;
            let cid = entry.cid.clone();
            Response::set_state(to_bytes(&dir))
                .send(effect_to(
                    seen_seed(&cid),
                    &program,
                    Effect::MarkSeen { cid, index },
                ))
                .send(effect_to(
                    entry_seed(index),
                    &program,
                    Effect::WriteEntry(entry),
                ))
        }
        Effect::MarkSeen { cid, index } => {
            assert!(
                here == seen_address(&program, &cid),
                "mark_seen: not this CID's marker account"
            );
            assert!(
                from == dir_address(&program),
                "mark_seen: only dir may mark a CID seen"
            );
            assert!(input.pre_state.is_empty(), "that CID was already shared");
            Response::set_state(to_bytes(&Seen {
                version: VERSION,
                index,
            }))
        }
        Effect::WriteEntry(entry) => {
            assert!(
                here == entry_address(&program, entry.index),
                "write_entry: not this index's entry account"
            );
            assert!(
                from == dir_address(&program),
                "write_entry: only dir may write an entry"
            );
            assert!(input.pre_state.is_empty(), "that entry already exists");
            assert!(!entry.hidden, "write_entry: a new entry cannot start hidden");
            Response::set_state(to_bytes(&entry))
        }
        Effect::HideEntry { author, index } => {
            assert!(
                here == entry_address(&program, index),
                "hide: not this index's entry account"
            );
            assert!(
                from == author,
                "hide: effect must come from the author's actor"
            );
            assert!(!input.pre_state.is_empty(), "no such entry");
            let mut entry: Entry =
                borsh::from_slice(&input.pre_state).expect("entry holds a valid Entry");
            assert!(
                entry.version == VERSION && entry.index == index,
                "hide: corrupted entry"
            );
            assert!(entry.author == author, "only the entry's author may hide it");
            entry.hidden = true;
            Response::set_state(to_bytes(&entry))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet, VecDeque};

    const PROGRAM: AccountId = AccountId::new([7; 32]);
    const ALICE_NAME: NameId = [1; 32];
    const BOB_NAME: NameId = [2; 32];
    const ALICE: AccountId = AccountId::new([11; 32]);
    const BOB: AccountId = AccountId::new([22; 32]);
    const STRANGER: AccountId = AccountId::new([33; 32]);
    const NOW: u64 = 1_800_000_000_000;

    /// Minimal transactional multi-actor simulator running both `level_directory_core`
    /// and the real `names_core` registry for `RequireHolder`.
    #[derive(Default, Clone)]
    struct World {
        states: BTreeMap<Actor, Vec<u8>>,
    }

    impl World {
        fn register_name(&mut self, name_id: NameId, holder: AccountId) {
            let record = names_core::NameRecord {
                version: names_core::VERSION,
                owner: owner_tag(&name_id, &holder),
                expires: u64::MAX,
                sealed: Vec::new(),
                claimed: false,
                price_tier: names_core::PRICE_TIER_5,
                generation: [0; 32],
                subname_sale: None,
                nft_token_id: [0; 32],
                nft_shielded: false,
                listing: None,
                listing_nonce: 0,
                site_listed: None,
            };
            let actor = Actor::new(record_address(&REGISTRY, &name_id), REGISTRY);
            self.states.insert(actor, to_bytes(&record));
        }

        fn execute(
            &mut self,
            signer: AccountId,
            authorized: bool,
            instruction: Instruction,
        ) -> Result<(), String> {
            let snapshot = self.states.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let root = Actor::new(signer, PROGRAM);
                let msg_bytes = to_bytes(&Message::Instruction(instruction));
                let mut queue: VecDeque<(Option<Actor>, Actor, Vec<u8>)> = VecDeque::new();
                queue.push_back((None, root, msg_bytes));
                while let Some((from, receiver, message)) = queue.pop_front() {
                    let pre_state = self.states.get(&receiver).cloned().unwrap_or_default();
                    let grants: BTreeSet<Actor> = (authorized && receiver.account_id == signer)
                        .then_some(receiver)
                        .into_iter()
                        .collect();
                    let input = ReceiveInput {
                        receiver,
                        from,
                        grants,
                        pre_state: pre_state.into(),
                        message: message.clone(),
                    };
                    let response = if receiver.program_account_id == PROGRAM {
                        let decoded: Message =
                            borsh::from_slice(&message).expect("valid directory message");
                        handle(&input, decoded)
                    } else if receiver.program_account_id == REGISTRY {
                        let decoded: names_core::Message =
                            borsh::from_slice(&message).expect("valid registry message");
                        names_core::handle(&input, decoded)
                    } else {
                        panic!("unexpected program {:?}", receiver.program_account_id);
                    };
                    if let Some(post_state) = response.post_state {
                        self.states.insert(receiver, post_state.to_vec());
                    }
                    for next in response.sync_messages {
                        queue.push_back((Some(receiver), next.to, next.message));
                    }
                }
            }));
            match result {
                Ok(()) => Ok(()),
                Err(payload) => {
                    // Roll back atomically on any failure.
                    self.states = snapshot;
                    let msg = payload
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_owned())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "panic".to_owned());
                    Err(msg)
                }
            }
        }

        fn directory(&self) -> Option<Directory> {
            let bytes = self
                .states
                .get(&Actor::new(dir_address(&PROGRAM), PROGRAM))?;
            Some(borsh::from_slice(bytes).expect("valid Directory"))
        }

        fn entry(&self, index: u64) -> Option<Entry> {
            let bytes = self
                .states
                .get(&Actor::new(entry_address(&PROGRAM, index), PROGRAM))?;
            Some(borsh::from_slice(bytes).expect("valid Entry"))
        }

        fn seen(&self, cid: &str) -> Option<Seen> {
            let bytes = self
                .states
                .get(&Actor::new(seen_address(&PROGRAM, cid), PROGRAM))?;
            Some(borsh::from_slice(bytes).expect("valid Seen"))
        }
    }

    fn share(cid: &str, key: &str, title: &str) -> Instruction {
        Instruction::Share {
            name_id: ALICE_NAME,
            kind: KIND_LEVEL,
            cid: cid.into(),
            key: key.into(),
            title: title.into(),
            name: "alice".into(),
            width: 120,
            height: 24,
            bytes: 4_096,
            difficulty: 3,
            now: NOW,
        }
    }

    #[test]
    fn default_registry_matches_testnet_base58() {
        let expected: AccountId = DEFAULT_REGISTRY_BASE58.parse().expect("valid base58");
        assert_eq!(
            REGISTRY,
            expected,
            "expected hex: {}",
            expected
                .value()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
    }

    #[test]
    fn share_ok_writes_entry_seen_and_bumps_count() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);
        world.register_name(BOB_NAME, BOB);

        world
            .execute(ALICE, true, share("zLevelCid0001", "forest-1", "Forest Run"))
            .expect("first share succeeds");

        assert_eq!(
            world.directory(),
            Some(Directory {
                version: VERSION,
                count: 1
            })
        );
        assert_eq!(
            world.seen("zLevelCid0001"),
            Some(Seen {
                version: VERSION,
                index: 0
            })
        );
        assert_eq!(
            world.entry(0),
            Some(Entry {
                version: VERSION,
                index: 0,
                cid: "zLevelCid0001".into(),
                kind: KIND_LEVEL,
                key: "forest-1".into(),
                title: "Forest Run".into(),
                name_id: ALICE_NAME,
                name: "alice".into(),
                author: ALICE,
                width: 120,
                height: 24,
                bytes: 4_096,
                difficulty: 3,
                at: NOW,
                hidden: false,
            })
        );

        // Second share (a game by Bob) gets index 1 and bumps count to 2.
        let bob_share = Instruction::Share {
            name_id: BOB_NAME,
            kind: KIND_GAME,
            cid: "zGameCid0002".into(),
            key: "mega_quest".into(),
            title: "Mega Quest 2".into(),
            name: "bob".into(),
            width: 65_535,
            height: 1_024,
            bytes: MAX_BYTES,
            difficulty: 0,
            now: NOW + 5_000,
        };
        world
            .execute(BOB, true, bob_share)
            .expect("second share succeeds");

        assert_eq!(
            world.directory(),
            Some(Directory {
                version: VERSION,
                count: 2
            })
        );
        assert_eq!(
            world.seen("zGameCid0002"),
            Some(Seen {
                version: VERSION,
                index: 1
            })
        );
        let e1 = world.entry(1).expect("entry 1");
        assert_eq!(e1.index, 1);
        assert_eq!(e1.kind, KIND_GAME);
        assert_eq!(e1.author, BOB);
        assert_eq!(e1.difficulty, 0);
        assert!(!e1.hidden);
    }

    #[test]
    fn duplicate_cid_is_refused_and_does_not_bump_count() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);
        world.register_name(BOB_NAME, BOB);

        world
            .execute(ALICE, true, share("zSameCid99", "lvl-a", "Level A"))
            .expect("first share");

        let dup = Instruction::Share {
            name_id: BOB_NAME,
            kind: KIND_LEVEL,
            cid: "zSameCid99".into(),
            key: "lvl-b".into(),
            title: "Level B".into(),
            name: "bob".into(),
            width: 50,
            height: 20,
            bytes: 1_000,
            difficulty: 2,
            now: NOW + 1_000,
        };
        let err = world
            .execute(BOB, true, dup)
            .expect_err("duplicate CID must fail");
        assert!(err.contains("already shared"), "unexpected error: {err}");
        assert_eq!(world.directory().unwrap().count, 1);
        assert!(world.entry(1).is_none());
    }

    #[test]
    fn name_not_held_is_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        // Stranger tries to share using Alice's name_id.
        let err = world
            .execute(STRANGER, true, share("zCid1", "k1", "Title"))
            .expect_err("non-holder must fail");
        assert!(
            err.contains("does not own this name"),
            "unexpected error: {err}"
        );

        // Unregistered name_id.
        let mut unregistered = share("zCid2", "k2", "Title");
        if let Instruction::Share { ref mut name_id, .. } = unregistered {
            *name_id = [99; 32];
        }
        let err = world
            .execute(ALICE, true, unregistered)
            .expect_err("unregistered name must fail");
        assert!(err.contains("not registered"), "unexpected error: {err}");
        assert!(world.directory().is_none());
    }

    #[test]
    fn bad_cid_is_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        for bad in ["", "bad cid", "z-dash", "z/slash", &"a".repeat(MAX_CID_LEN + 1)] {
            let err = world
                .execute(ALICE, true, share(bad, "ok-key", "Title"))
                .expect_err("bad cid must fail");
            assert!(err.contains("CID"), "cid={bad:?}, err={err}");
        }
    }

    #[test]
    fn bad_key_is_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        for bad in [
            "",
            "UpperCase",
            "has space",
            "has.dot",
            "slash/no",
            &"k".repeat(MAX_KEY_LEN + 1),
        ] {
            let err = world
                .execute(ALICE, true, share("zValidCid1", bad, "Title"))
                .expect_err("bad key must fail");
            assert!(err.contains("key"), "key={bad:?}, err={err}");
        }
    }

    #[test]
    fn bad_title_is_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        for bad in [
            "",
            "   ",
            "has\nnewline",
            "has\ttab",
            "has\x00nul",
            "has\x7fdel",
            &"t".repeat(MAX_TITLE_LEN + 1),
        ] {
            let err = world
                .execute(ALICE, true, share("zValidCid1", "ok_key", bad))
                .expect_err("bad title must fail");
            assert!(
                err.contains("title") || err.contains("control"),
                "title={bad:?}, err={err}"
            );
        }
    }

    #[test]
    fn bad_kind_is_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        for bad_kind in [0u8, 3, 255] {
            let mut instr = share("zValidCid1", "ok-key", "Title");
            if let Instruction::Share { ref mut kind, .. } = instr {
                *kind = bad_kind;
            }
            let err = world
                .execute(ALICE, true, instr)
                .expect_err("bad kind must fail");
            assert!(err.contains("kind"), "kind={bad_kind}, err={err}");
        }
    }

    #[test]
    fn bad_metrics_and_name_and_time_are_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        // width out of range
        for width in [0, MAX_WIDTH + 1] {
            let mut instr = share("zCidW", "ok", "Title");
            if let Instruction::Share { width: ref mut w, .. } = instr {
                *w = width;
            }
            assert!(world.execute(ALICE, true, instr).is_err());
        }
        // height out of range
        for height in [0, MAX_HEIGHT + 1] {
            let mut instr = share("zCidH", "ok", "Title");
            if let Instruction::Share { height: ref mut h, .. } = instr {
                *h = height;
            }
            assert!(world.execute(ALICE, true, instr).is_err());
        }
        // bytes out of range
        for bytes in [0, MAX_BYTES + 1] {
            let mut instr = share("zCidB", "ok", "Title");
            if let Instruction::Share { bytes: ref mut b, .. } = instr {
                *b = bytes;
            }
            assert!(world.execute(ALICE, true, instr).is_err());
        }
        // difficulty out of range
        for diff in [6, 255] {
            let mut instr = share("zCidD", "ok", "Title");
            if let Instruction::Share { difficulty: ref mut d, .. } = instr {
                *d = diff;
            }
            assert!(world.execute(ALICE, true, instr).is_err());
        }
        // bad LNS name (uppercase, subname, empty)
        for bad_name in ["", "Alice", "sub.alice", "-bad"] {
            let mut instr = share("zCidN", "ok", "Title");
            if let Instruction::Share { name: ref mut n, .. } = instr {
                *n = bad_name.into();
            }
            assert!(world.execute(ALICE, true, instr).is_err());
        }
        // now == 0 or overflow
        for bad_now in [0, u64::MAX] {
            let mut instr = share("zCidT", "ok", "Title");
            if let Instruction::Share { now: ref mut t, .. } = instr {
                *t = bad_now;
            }
            assert!(world.execute(ALICE, true, instr).is_err());
        }
    }

    #[test]
    fn hide_by_author_ok_and_by_someone_else_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        world
            .execute(ALICE, true, share("zHideCid1", "cave-1", "Cave 1"))
            .expect("share");
        assert!(!world.entry(0).unwrap().hidden);

        // Stranger cannot hide Alice's entry.
        let err = world
            .execute(STRANGER, true, Instruction::Hide { index: 0 })
            .expect_err("stranger hide must fail");
        assert!(err.contains("only the entry's author"), "err={err}");
        assert!(!world.entry(0).unwrap().hidden);

        // Non-existent entry cannot be hidden.
        let err = world
            .execute(ALICE, true, Instruction::Hide { index: 1 })
            .expect_err("missing entry hide must fail");
        assert!(err.contains("no such entry"), "err={err}");

        // Author hides it.
        world
            .execute(ALICE, true, Instruction::Hide { index: 0 })
            .expect("author hide succeeds");
        assert!(world.entry(0).unwrap().hidden);
        // Entry is still present (no delete) and CID stays seen.
        assert_eq!(world.directory().unwrap().count, 1);
        assert!(world.seen("zHideCid1").is_some());
    }

    #[test]
    fn unsigned_and_relayed_and_foreign_effects_are_refused() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);

        // Unsigned share refused.
        let err = world
            .execute(ALICE, false, share("zUnsigned1", "k", "Title"))
            .expect_err("unsigned must fail");
        assert!(err.contains("must sign"), "err={err}");

        // Relayed instruction (from != None) refused.
        let instr = share("zRelay1", "k", "Title");
        let receiver = Actor::new(ALICE, PROGRAM);
        let relayed = ReceiveInput {
            receiver,
            from: Some(Actor::new(ALICE, AccountId::new([99; 32]))),
            grants: [receiver].into_iter().collect(),
            pre_state: Default::default(),
            message: to_bytes(&Message::Instruction(instr.clone())),
        };
        assert!(std::panic::catch_unwind(|| handle(&relayed, Message::Instruction(instr))).is_err());

        // Foreign effect (from another program) refused.
        let foreign = ReceiveInput {
            receiver: Actor::new(entry_address(&PROGRAM, 0), PROGRAM),
            from: Some(Actor::new(ALICE, AccountId::new([99; 32]))),
            grants: Default::default(),
            pre_state: Default::default(),
            message: Vec::new(),
        };
        assert!(
            std::panic::catch_unwind(|| handle(
                &foreign,
                Message::Effect(Effect::HideEntry {
                    author: ALICE,
                    index: 0,
                })
            ))
            .is_err()
        );
    }

    #[test]
    fn addresses_are_deterministic_and_distinct() {
        let p = PROGRAM;
        assert_eq!(dir_address(&p), dir_address(&p));
        assert_eq!(entry_address(&p, 0), entry_address(&p, 0));
        assert_eq!(seen_address(&p, "zCidA"), seen_address(&p, "zCidA"));

        assert_ne!(dir_address(&p), entry_address(&p, 0));
        assert_ne!(entry_address(&p, 0), entry_address(&p, 1));
        assert_ne!(seen_address(&p, "zCidA"), seen_address(&p, "zCidB"));
        assert_ne!(dir_address(&p), seen_address(&p, "zCidA"));
        // Different programs yield different PDAs.
        let other = AccountId::new([8; 32]);
        assert_ne!(dir_address(&p), dir_address(&other));
        assert_ne!(entry_address(&p, 0), entry_address(&other, 0));
        assert_ne!(seen_address(&p, "zCidA"), seen_address(&other, "zCidA"));
    }

    #[test]
    fn hex_id_parses_64_hex_chars() {
        assert_eq!(
            hex_id(b"0102030405060708091011121314151617181920212223242526272829303132")[..2],
            [1, 2]
        );
    }

    #[test]
    fn share_sets_timestamp_window_and_declares_pda_seeds() {
        let instr = share("zWinCid1", "win-key", "Window Level");
        let receiver = Actor::new(ALICE, PROGRAM);
        let input = ReceiveInput {
            receiver,
            from: None,
            grants: [receiver].into_iter().collect(),
            pre_state: Default::default(),
            message: to_bytes(&Message::Instruction(instr.clone())),
        };
        let response = handle(&input, Message::Instruction(instr));
        assert_eq!(response.validity.timestamps.start(), Some(NOW));
        assert_eq!(response.validity.timestamps.end(), Some(NOW + TIME_WINDOW_MS));
        assert_eq!(response.sync_messages.len(), 2);
        assert_eq!(response.sync_messages[0], require_holder(&ALICE_NAME, &ALICE));
        assert_eq!(response.sync_messages[1].to, Actor::new(dir_address(&PROGRAM), PROGRAM));
        assert_eq!(
            response.sync_messages[1].pda_seeds,
            [dir_seed()].into_iter().collect()
        );

        // Hide does not attach PDA seeds (must target an existing entry).
        let hide = Instruction::Hide { index: 0 };
        let hide_input = ReceiveInput {
            receiver,
            from: None,
            grants: [receiver].into_iter().collect(),
            pre_state: Default::default(),
            message: to_bytes(&Message::Instruction(hide.clone())),
        };
        let hide_resp = handle(&hide_input, Message::Instruction(hide));
        assert_eq!(hide_resp.sync_messages.len(), 1);
        assert!(hide_resp.sync_messages[0].pda_seeds.is_empty());

        // Helpers list every actor beyond root.
        assert_eq!(
            share_actors(&PROGRAM, &ALICE_NAME, 0, "zWinCid1"),
            vec![
                Actor::new(record_address(&REGISTRY, &ALICE_NAME), REGISTRY),
                Actor::new(dir_address(&PROGRAM), PROGRAM),
                Actor::new(seen_address(&PROGRAM, "zWinCid1"), PROGRAM),
                Actor::new(entry_address(&PROGRAM, 0), PROGRAM),
            ]
        );
        assert_eq!(
            hide_actors(&PROGRAM, 0),
            vec![Actor::new(entry_address(&PROGRAM, 0), PROGRAM)]
        );
    }

    #[test]
    fn unicode_title_up_to_64_chars_is_allowed() {
        let mut world = World::default();
        world.register_name(ALICE_NAME, ALICE);
        let title_64 = "★".repeat(MAX_TITLE_LEN);
        world
            .execute(ALICE, true, share("zUniCid1", "star_64", &title_64))
            .expect("64 unicode chars allowed");
        assert_eq!(world.entry(0).unwrap().title, title_64);

        let title_65 = "★".repeat(MAX_TITLE_LEN + 1);
        assert!(
            world
                .execute(ALICE, true, share("zUniCid2", "star_65", &title_65))
                .is_err()
        );
    }

    #[test]
    fn blinded_alias_sender_to_dir_is_refused() {
        let draft = Entry {
            version: VERSION,
            index: 0,
            cid: "zBlind1".into(),
            kind: KIND_LEVEL,
            key: "blind".into(),
            title: "Blind".into(),
            name_id: ALICE_NAME,
            name: "alice".into(),
            author: ALICE,
            width: 10,
            height: 10,
            bytes: 100,
            difficulty: 1,
            at: NOW,
            hidden: false,
        };
        let input = ReceiveInput {
            receiver: Actor::new(dir_address(&PROGRAM), PROGRAM),
            from: Some(Actor::new(STRANGER, PROGRAM)),
            grants: Default::default(),
            pre_state: Default::default(),
            message: Vec::new(),
        };
        assert!(
            std::panic::catch_unwind(|| handle(&input, Message::Effect(Effect::Append(draft))))
                .is_err()
        );
    }
}
