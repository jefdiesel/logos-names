use std::collections::{BTreeMap, BTreeSet};

use lee_core::program::TimestampValidityWindow;

use super::*;

/// The tests' stand-in for the short-name list: two locked names and two
/// three-character names, among ids the other tests don't use.
pub(super) const LOCKED_NAME: NameId = [0x11; 32];
pub(super) const LOCKED_NAME_2: NameId = [0x12; 32];
pub(super) const THREE_NAME: NameId = [0x33; 32];
pub(super) const THREE_NAME_2: NameId = [0x34; 32];

fn test_list() -> &'static shortlist::ShortList {
    static LIST: std::sync::OnceLock<shortlist::ShortList> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        shortlist::ShortList::new(vec![
            (LOCKED_NAME, TIER_LOCKED),
            (LOCKED_NAME_2, TIER_LOCKED),
            (THREE_NAME, TIER_THREE),
            (THREE_NAME_2, TIER_THREE),
        ])
        .expect("a valid test list")
    })
}

pub(super) fn verify_against_test_list(
    id: &NameId,
    proof: &LengthProof,
) -> Result<u8, &'static str> {
    let list = test_list();
    shortlist::verify_depth(&list.root(), id, proof, list.depth())
}

fn length_of(id: &NameId) -> LengthProof {
    test_list().prove(id).expect("a proof")
}

const PROGRAM: AccountId = AccountId::new([7; 32]);
const NFT_PROGRAM: AccountId = AccountId::new([9; 32]);
const OLD_PROGRAM: AccountId = AccountId::new([8; 32]);
/// Token pay: the ATA program, the fungible token program, the Names token and another token.
const ATA_PROGRAM: AccountId = AccountId::new([0xA7; 32]);
const TOKEN_PROGRAM: AccountId = AccountId::new([0x70; 32]);
const NAMES_DEF: AccountId = AccountId::new([0x4E; 32]);
const OTHER_DEF: AccountId = AccountId::new([0x4F; 32]);
const ALICE: AccountId = AccountId::new([1; 32]);
const BOB: AccountId = AccountId::new([2; 32]);
const CAROL: AccountId = AccountId::new([3; 32]);
const DAVE: AccountId = AccountId::new([4; 32]);
const DEED_PDA: AccountId = AccountId::new([0x0A; 32]);
const JEF: NameId = [0xAA; 32];
const ADA: NameId = [0xBB; 32];
const BLOG_SUB: NameId = [0xC1; 32];
const SHOP_SUB: NameId = [0xC2; 32];
const DEFAULT_TIER: u8 = PRICE_TIER_8_PLUS;
const NOW: u64 = 1_700_000_000_000;
const YEAR: u64 = TERM_LENGTHS_MS[1];
const MONTH: u64 = TERM_LENGTHS_MS[0];
const PRICES: [[u128; TERMS]; PRICE_TIERS] = DEFAULT_PRICES;
const DEPOSITS: [u128; 2] = [100_000_000, 2_000_000_000];
const SECRET: [u8; 32] = [5; 32];
const RECORD_VECTOR: &str = "7bwwvMLtxqqNYiXsd5bYaq8e31E1odYf6jAK5z7tmUdd";
const PAGE_VECTOR: &str = "8M4vmdxCXL4eS8QXiHSdbeUUPt5Vbx1UVjLcv2cPk9Y5";
const NAMES_PAY_VECTOR: &str = "AgLpfdUeDqo1xq6EV9tJVKFpHoXPsWWroSYKaf19HRFd";

fn slot(base: &NameId) -> NameId {
    tiered_id(base, DEFAULT_TIER)
}

fn slot_of(base: &NameId, price_tier: u8) -> NameId {
    tiered_id(base, price_tier)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AccountMeta {
    account_id: AccountId,
    is_authorized: bool,
}

impl AccountMeta {
    fn native_balance(account_id: AccountId, is_authorized: bool) -> Self {
        Self {
            account_id,
            is_authorized,
        }
    }
}

struct PlanInput {
    receive: ReceiveInput,
    treasury: Option<AccountId>,
}

struct Target {
    account_id: AccountId,
}

struct Sent {
    selector: Target,
    data: Vec<u8>,
}

struct Output {
    effects: Vec<Sent>,
    events: Vec<ProgramEvent>,
    chained_calls: Vec<SyncMessage>,
    timestamp_validity_window: TimestampValidityWindow,
}

struct Planned(Output);

impl Planned {
    fn output(&self) -> &Output {
        &self.0
    }
}

fn meta(account_id: AccountId, is_authorized: bool) -> AccountMeta {
    AccountMeta {
        account_id,
        is_authorized,
    }
}

fn native(account_id: AccountId) -> AccountMeta {
    AccountMeta::native_balance(account_id, true)
}

fn input(accounts: Vec<AccountMeta>, instruction: &Instruction) -> PlanInput {
    let signer = accounts.iter().find(|account| account.is_authorized).copied();
    let receiver = signer
        .or(accounts.last().copied())
        .expect("some account");
    let paid = accounts
        .last()
        .filter(|account| !account.is_authorized)
        .map(|account| account.account_id);
    let mut grants = BTreeSet::new();
    if let Some(s) = signer {
        grants.insert(Actor::new(s.account_id, PROGRAM));
        grants.insert(Actor::native_balance(s.account_id));
        // The signer's ATA and token actors: on the engine every declared actor on the
        // signer's account (and every actor of an authorized private account) is granted to the
        // root, so a token payment can borrow it.
        grants.insert(Actor::new(s.account_id, ATA_PROGRAM));
        grants.insert(Actor::new(s.account_id, TOKEN_PROGRAM));
    }
    PlanInput {
        receive: ReceiveInput {
            receiver: Actor::new(receiver.account_id, PROGRAM),
            from: None,
            grants,
            pre_state: Default::default(),
            message: borsh::to_vec(instruction).expect("the instruction serializes"),
        },
        treasury: paid,
    }
}

fn plan(input: &PlanInput, mut instruction: Instruction) -> Planned {
    match &mut instruction {
        Instruction::Register {
            treasury,
            deposit: false,
            ..
        }
        | Instruction::Renew { treasury, .. } => {
            *treasury = input.treasury;
        }
        _ => {}
    }
    let primary = match &instruction {
        Instruction::SetPrimary { name } => Some(name.clone()),
        _ => None,
    };
    let response = instruct(&input.receive, instruction);
    let (mine, chained_calls): (Vec<_>, Vec<_>) = response
        .sync_messages
        .into_iter()
        .partition(|message| message.to.program_account_id == PROGRAM);
    let mut effects: Vec<Sent> = mine
        .into_iter()
        .map(|message| {
            let Ok(Message::Effect(effect)) = borsh::from_slice(&message.message) else {
                panic!("this program only sends itself effects");
            };
            Sent {
                selector: Target {
                    account_id: message.to.account_id,
                },
                data: borsh::to_vec(&effect).expect("the effect serializes"),
            }
        })
        .collect();
    if let Some(name) = primary {
        effects.push(Sent {
            selector: Target {
                account_id: input.receive.receiver.account_id,
            },
            data: borsh::to_vec(&Effect::WritePrimary { name }).expect("the effect serializes"),
        });
    }
    Planned(Output {
        effects,
        events: response.events,
        chained_calls,
        timestamp_validity_window: response.validity.timestamps,
    })
}

fn run_plan_events(accounts: Vec<AccountMeta>, instruction: Instruction) -> Vec<ProgramEvent> {
    plan(&input(accounts, &instruction), instruction)
        .output()
        .events
        .clone()
}

fn only_call(accounts: Vec<AccountMeta>, instruction: Instruction) -> SyncMessage {
    let planned = plan(&input(accounts, &instruction), instruction);
    let [call] = planned.output().chained_calls.as_slice() else {
        panic!("expected one chained call");
    };
    call.clone()
}

fn committed_slot(slot_id: &NameId, holder: AccountId) -> AccountId {
    commitment_address(&PROGRAM, &commitment(slot_id, &owner_tag(slot_id, &holder), &SECRET))
}

fn committed(base_id: &NameId, holder: AccountId) -> AccountId {
    committed_slot(&slot(base_id), holder)
}

fn on_registration_tier(base_id: &NameId, price_tier: u8, payer: AccountId) -> Vec<AccountMeta> {
    let s = slot_of(base_id, price_tier);
    vec![
        meta(record_address(&PROGRAM, &s), false),
        meta(page_address(&PROGRAM, &s), false),
        meta(settings_address(&PROGRAM), false),
        meta(committed_slot(&s, payer), false),
        native(payer),
    ]
}

fn on_registration(base_id: &NameId, payer: AccountId) -> Vec<AccountMeta> {
    on_registration_tier(base_id, DEFAULT_TIER, payer)
}

fn on_renewal_slot(slot_id: &NameId, payer: AccountId) -> Vec<AccountMeta> {
    vec![
        meta(record_address(&PROGRAM, slot_id), false),
        meta(settings_address(&PROGRAM), false),
        native(payer),
    ]
}

fn on_renewal(base_id: &NameId, payer: AccountId) -> Vec<AccountMeta> {
    on_renewal_slot(&slot(base_id), payer)
}

fn paying(mut accounts: Vec<AccountMeta>, treasury: AccountId) -> Vec<AccountMeta> {
    accounts.push(AccountMeta::native_balance(treasury, false));
    accounts
}

fn register(id: NameId, sealed: Vec<u8>) -> Instruction {
    register_at(id, sealed, 1, 0, NOW)
}

fn register_at(id: NameId, sealed: Vec<u8>, term: u8, fee: u128, now: u64) -> Instruction {
    register_tier_at(id, sealed, term, fee, now, DEFAULT_TIER)
}

fn register_tier_at(
    id: NameId,
    sealed: Vec<u8>,
    term: u8,
    fee: u128,
    now: u64,
    price_tier: u8,
) -> Instruction {
    Instruction::Register {
        id,
        sealed,
        term,
        fee,
        treasury: None,
        now,
        secret: SECRET,
        deposit: false,
        length: length_of(&id),
        price_tier,
    }
}

fn deposit_registration(id: NameId, deposit: u128, now: u64) -> Instruction {
    Instruction::Register {
        id,
        sealed: Vec::new(),
        term: 0,
        fee: deposit,
        treasury: None,
        now,
        secret: SECRET,
        deposit: true,
        length: length_of(&id),
        price_tier: DEFAULT_TIER,
    }
}

fn deposit_registration_with(id: NameId, deposit: u128, length: LengthProof) -> Instruction {
    Instruction::Register {
        id,
        sealed: Vec::new(),
        term: 0,
        fee: deposit,
        treasury: None,
        now: NOW,
        secret: SECRET,
        deposit: true,
        length,
        price_tier: DEFAULT_TIER,
    }
}

fn on_record(base_id: &NameId, signer: AccountId) -> Vec<AccountMeta> {
    vec![
        meta(record_address(&PROGRAM, &slot(base_id)), false),
        meta(signer, true),
    ]
}

fn on_record_and_page(base_id: &NameId, signer: AccountId) -> Vec<AccountMeta> {
    let s = slot(base_id);
    vec![
        meta(record_address(&PROGRAM, &s), false),
        meta(page_address(&PROGRAM, &s), false),
        meta(signer, true),
    ]
}

fn on_release(base_id: &NameId, owner: AccountId, refund: u128) -> Vec<AccountMeta> {
    let s = slot(base_id);
    let mut accounts = vec![
        meta(record_address(&PROGRAM, &s), false),
        meta(page_address(&PROGRAM, &s), false),
        AccountMeta::native_balance(owner, true),
    ];
    if refund > 0 {
        accounts.push(AccountMeta::native_balance(
            deposit_address(&PROGRAM, &s),
            false,
        ));
    }
    accounts
}

fn with_deposit_account(id: &NameId, holder: AccountId) -> Vec<AccountMeta> {
    let mut accounts = on_registration(id, holder);
    accounts.push(AccountMeta::native_balance(
        deposit_address(&PROGRAM, &slot(id)),
        false,
    ));
    accounts
}

fn claims(holders: &[(NameId, AccountId)]) -> Vec<[u8; 32]> {
    holders
        .iter()
        .map(|(id, holder)| claim_leaf(&record_address(&OLD_PROGRAM, id), &owner_tag(id, holder)))
        .collect()
}

/// Mock `lez_nft` v3 token state for verifying two-program lockstep invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MockNftRecord {
    token_id: [u8; 32],
    owner: OwnerTag,
    linked: LinkedAuthority,
    content: Vec<u8>,
    shielded_deed: Option<AccountId>,
    expires: u64,
}

/// Mock private LP-0001 deed state in `lez_nft` v3.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MockPrivateDeed {
    token_id: [u8; 32],
    expires: u64,
}

/// In-memory multi-program LEZ 0.4 test harness simulating:
/// - `names_core` (`PROGRAM`) in exact LIFO work-stack order
/// - mock `lez_nft` v3 (`NFT_PROGRAM`) enforcing authority checks & lockstep
/// - native token transfers (`NATIVE_TOKEN_PROGRAM_ID`) tracking balances
#[derive(Clone, Default)]
struct Chain {
    actors: BTreeMap<AccountId, Vec<u8>>,
    nft_tokens: BTreeMap<AccountId, MockNftRecord>,
    nft_deeds: BTreeMap<AccountId, MockPrivateDeed>,
    transfers: Vec<(AccountId, AccountId, u128)>,
    /// Mock fungible-token holdings (`TOKEN_PROGRAM`), by holding address.
    holdings: BTreeMap<AccountId, MockHolding>,
    /// Token definitions that exist.
    definitions: BTreeSet<AccountId>,
    /// Token moves `(from holding, to holding, amount)`, in order.
    token_moves: Vec<(AccountId, AccountId, u128)>,
    /// Every actor the last transaction reached (root, effects, chained calls, holdings): what
    /// the engine needs declared.
    touched: BTreeSet<Actor>,
}

/// Mock token holding: which token, how much.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MockHolding {
    definition: AccountId,
    balance: u128,
}

impl Chain {
    fn run(&mut self, accounts: Vec<AccountMeta>, instruction: Instruction) {
        if let (Instruction::Register { now, .. }, Some(commit_slot)) =
            (&instruction, accounts.get(3))
        {
            // A spent commitment leaves an empty account behind; a later registration of the
            // same slot by the same holder needs a fresh one.
            let held = self.actors.entry(commit_slot.account_id).or_default();
            if held.is_empty() {
                *held = to_bytes(&Commitment {
                    version: VERSION,
                    made: now - MIN_COMMIT_AGE_MS,
                    public: false,
                });
            }
        }
        self.run_exactly(accounts, instruction);
    }

    fn run_exactly(&mut self, accounts: Vec<AccountMeta>, instruction: Instruction) {
        self.run_granted(accounts, instruction, &[]);
    }

    /// [`Chain::run_exactly`] with the root also holding `extra` grants (a second signer's
    /// declared actors).
    fn run_granted(&mut self, accounts: Vec<AccountMeta>, mut instruction: Instruction, extra: &[Actor]) {
        let mut plan_in = input(accounts, &instruction);
        plan_in.receive.grants.extend(extra.iter().copied());
        match &mut instruction {
            Instruction::Register {
                treasury,
                deposit: false,
                ..
            }
            | Instruction::Renew { treasury, .. } => {
                *treasury = plan_in.treasury;
            }
            _ => {}
        }
        let root_actor = plan_in.receive.receiver;
        let response = instruct(&plan_in.receive, instruction);
        let mut next = self.clone();
        next.touched = BTreeSet::from([root_actor]);
        if let Some(after) = response.post_state {
            next.actors.insert(root_actor.account_id, after.into_inner());
        }
        next.dispatch_messages(root_actor, response.sync_messages);
        *self = next;
    }

    /// Simulates Path B: a holder calling `lez_nft::Transfer` on `NFT_PROGRAM`,
    /// which updates `MockNftRecord.owner` and sends `Message::NftTransferHook`
    /// to `(linked.record_actor, PROGRAM)` atomically in the same transaction.
    fn nft_transfer(
        &mut self,
        token_id: [u8; 32],
        signer: AccountId,
        new_owner: OwnerTag,
        now: u64,
    ) {
        let mut next = self.clone();
        let token_pda = nft_token_address(&NFT_PROGRAM, &token_id);
        let nft = next
            .nft_tokens
            .get_mut(&token_pda)
            .expect("nft token does not exist");
        assert!(nft.shielded_deed.is_none(), "nft is shielded");
        let expected_old_owner = owner_tag(&nft.linked.target, &signer);
        assert_eq!(nft.owner, expected_old_owner, "signer does not own nft");
        nft.owner = new_owner;
        let hook_msg = SyncMessage::new(
            Actor::new(nft.linked.record_actor, nft.linked.program),
            &Message::NftTransferHook {
                id: nft.linked.target,
                token_id,
                expected_old_owner,
                new_owner,
                now,
            },
        );
        next.dispatch_messages(Actor::new(token_pda, NFT_PROGRAM), vec![hook_msg]);
        *self = next;
    }

    fn dispatch_messages(&mut self, initial_from: Actor, initial: Vec<SyncMessage>) {
        let mut stack: Vec<(Actor, SyncMessage)> = initial
            .into_iter()
            .rev()
            .map(|msg| (initial_from, msg))
            .collect();
        while let Some((from, msg)) = stack.pop() {
            let to = msg.to;
            self.touched.insert(to);
            if to.program_account_id == PROGRAM {
                let before = self.actors.get(&to.account_id).cloned().unwrap_or_default();
                let input = ReceiveInput {
                    receiver: to,
                    from: Some(from),
                    grants: msg.grants,
                    pre_state: before.into(),
                    message: msg.message,
                };
                let response = receive(&input);
                if let Some(after) = response.post_state {
                    self.actors.insert(to.account_id, after.into_inner());
                }
                stack.extend(
                    response
                        .sync_messages
                        .into_iter()
                        .rev()
                        .map(|child| (to, child)),
                );
            } else if to.program_account_id == NFT_PROGRAM {
                self.handle_mock_nft(from, to, &msg.message);
            } else if to.program_account_id == ATA_PROGRAM {
                self.handle_mock_ata(to, &msg);
            } else if to.program_account_id == TOKEN_PROGRAM {
                if let Some(reply) = self.handle_mock_token(from, to, &msg) {
                    stack.push((to, reply));
                }
            } else if to.program_account_id == native_token::NATIVE_TOKEN_PROGRAM_ID {
                let native_msg: native_token::Message =
                    borsh::from_slice(&msg.message).expect("native token message decodes");
                if let native_token::Message::Transfer {
                    to: recipient,
                    amount,
                } = native_msg
                {
                    self.transfers.push((to.account_id, recipient, amount));
                }
            } else {
                panic!("unexpected target program {:?}", to.program_account_id);
            }
        }
    }

    /// Mock of Logos's ATA program in front of the fungible token program, with the token
    /// program's checks: `Create` makes the owner's holding (a no-op if it exists, needs the
    /// definition otherwise); `Transfer` needs the owner's ATA actor granted, debits the owner's
    /// holding and credits only an existing holding of the same token.
    fn handle_mock_ata(&mut self, to: Actor, msg: &SyncMessage) {
        let decoded: AtaMessage = borsh::from_slice(&msg.message).expect("ATA message decodes");
        match decoded {
            AtaMessage::Create {
                token_program_id,
                owner,
                definition,
            } => {
                assert_eq!(token_program_id, TOKEN_PROGRAM, "mock: unknown token program");
                let holding =
                    ata_holding_address(&ATA_PROGRAM, &token_program_id, &owner, &definition);
                self.touched.insert(Actor::new(holding, TOKEN_PROGRAM));
                match self.holdings.get(&holding) {
                    Some(held) => assert_eq!(
                        held.definition, definition,
                        "account already holds another token state"
                    ),
                    None => {
                        self.touched.insert(Actor::new(definition, TOKEN_PROGRAM));
                        assert!(self.definitions.contains(&definition), "no such token definition");
                        self.holdings.insert(
                            holding,
                            MockHolding {
                                definition,
                                balance: 0,
                            },
                        );
                    }
                }
            }
            AtaMessage::Transfer {
                token_program_id,
                definition,
                to: recipient,
                amount,
            } => {
                assert!(msg.grants.contains(&to), "ATA owner must authorize spending");
                assert_eq!(token_program_id, TOKEN_PROGRAM, "mock: unknown token program");
                let sender =
                    ata_holding_address(&ATA_PROGRAM, &token_program_id, &to.account_id, &definition);
                self.touched.insert(Actor::new(sender, TOKEN_PROGRAM));
                self.touched.insert(Actor::new(recipient, TOKEN_PROGRAM));
                let held = self
                    .holdings
                    .get_mut(&sender)
                    .expect("the payer has no holding of this token");
                held.balance = held.balance.checked_sub(amount).expect("insufficient balance");
                let token = held.definition;
                let credit = self
                    .holdings
                    .get_mut(&recipient)
                    .expect("recipient has no token holding; initialize it first");
                assert!(credit.definition == token, "recipient holds another token");
                credit.balance += amount;
                self.token_moves.push((sender, recipient, amount));
            }
        }
    }

    /// Mock of the token program at an account's own token actor (a holding that is not an
    /// ATA: how a private account holds a token), keyed by the account itself: `ReadState`
    /// replies to the sender with the actor's state; `Transfer` needs the actor granted, debits
    /// it and credits only an existing holding of the same token.
    fn handle_mock_token(&mut self, from: Actor, to: Actor, msg: &SyncMessage) -> Option<SyncMessage> {
        let decoded: TokenMessage = borsh::from_slice(&msg.message).expect("token message decodes");
        match decoded {
            TokenMessage::ReadState => {
                let state = self.holdings.get(&to.account_id).map_or_else(Vec::new, |held| {
                    to_bytes(&TokenState::Holding {
                        definition_id: held.definition,
                        balance: held.balance,
                    })
                });
                Some(SyncMessage::new(from, &StateReply { state: state.into() }))
            }
            TokenMessage::Transfer {
                to: recipient,
                amount,
            } => {
                assert!(msg.grants.contains(&to), "sender holding must authorize the transfer");
                self.touched.insert(Actor::new(recipient, TOKEN_PROGRAM));
                let held = self
                    .holdings
                    .get_mut(&to.account_id)
                    .expect("the payer has no token holding");
                held.balance = held.balance.checked_sub(amount).expect("insufficient balance");
                let token = held.definition;
                let credit = self
                    .holdings
                    .get_mut(&recipient)
                    .expect("recipient has no token holding; initialize it first");
                assert!(credit.definition == token, "recipient holds another token");
                credit.balance += amount;
                self.token_moves.push((to.account_id, recipient, amount));
                None
            }
        }
    }

    fn handle_mock_nft(&mut self, from: Actor, to: Actor, bytes: &[u8]) {
        assert_eq!(
            from,
            Actor::new(settings_address(&PROGRAM), PROGRAM),
            "AuthoritySync must come from registry settings_address"
        );
        let NftAuthoritySyncMessage(op) =
            borsh::from_slice(bytes).expect("AuthoritySync message decodes");
        assert_eq!(
            to.account_id,
            nft_token_address(&NFT_PROGRAM, op.token_id()),
            "AuthoritySync must target the token PDA"
        );
        match op {
            NftAuthorityOp::Mint {
                token_id,
                owner,
                linked,
                content,
                expires,
            } => {
                assert!(
                    !self.nft_tokens.contains_key(&to.account_id),
                    "mock nft: token already minted"
                );
                self.nft_tokens.insert(
                    to.account_id,
                    MockNftRecord {
                        token_id,
                        owner,
                        linked,
                        content,
                        shielded_deed: None,
                        expires,
                    },
                );
            }
            NftAuthorityOp::Transfer { new_owner, .. } => {
                let nft = self
                    .nft_tokens
                    .get_mut(&to.account_id)
                    .expect("mock nft: token missing on transfer");
                assert!(nft.shielded_deed.is_none(), "mock nft: cannot transfer shielded");
                nft.owner = new_owner;
            }
            NftAuthorityOp::Burn { .. } => {
                let removed = self
                    .nft_tokens
                    .remove(&to.account_id)
                    .expect("mock nft: token missing on burn");
                // Note: if burned after lapse while shielded, the stale private deed
                // remains untouched (its embedded `expires` rejects LP-0001 proofs).
                let _ = removed;
            }
            NftAuthorityOp::SetExpiry { expires, .. } => {
                let nft = self
                    .nft_tokens
                    .get_mut(&to.account_id)
                    .expect("mock nft: token missing on set_expiry");
                nft.expires = expires;
            }
            NftAuthorityOp::Shield {
                token_id,
                deed_account,
                expires,
            } => {
                let nft = self
                    .nft_tokens
                    .get_mut(&to.account_id)
                    .expect("mock nft: token missing on shield");
                assert!(nft.shielded_deed.is_none(), "mock nft: already shielded");
                assert_ne!(
                    deed_account,
                    AccountId::for_public_pda(&NFT_PROGRAM, &nft_deed_seed(&token_id)),
                    "mock nft: deed_account must be a private PDA"
                );
                nft.shielded_deed = Some(deed_account);
                self.nft_deeds
                    .insert(deed_account, MockPrivateDeed { token_id, expires });
            }
            NftAuthorityOp::Unshield { .. } => {
                let nft = self
                    .nft_tokens
                    .get_mut(&to.account_id)
                    .expect("mock nft: token missing on unshield");
                let deed = nft
                    .shielded_deed
                    .take()
                    .expect("mock nft: not shielded");
                self.nft_deeds.remove(&deed);
            }
            NftAuthorityOp::RefreshShielded { expires, .. } => {
                let nft = self
                    .nft_tokens
                    .get_mut(&to.account_id)
                    .expect("mock nft: token missing on refresh");
                let deed_addr = nft
                    .shielded_deed
                    .expect("mock nft: not shielded");
                let deed = self
                    .nft_deeds
                    .get_mut(&deed_addr)
                    .expect("mock nft: private deed missing");
                deed.expires = expires;
            }
        }
    }

    /// Asserts that `NameRecord` and its `MockNftRecord` are in exact lockstep.
    fn assert_nft_lockstep(&self, slot_id: &NameId) {
        let rec = self
            .record_slot(slot_id)
            .expect("record exists for lockstep check");
        let nft = self
            .nft(&rec.nft_token_id)
            .expect("tied NFT must exist for live NameRecord");
        assert_eq!(nft.token_id, rec.nft_token_id);
        assert_eq!(nft.owner, rec.owner, "name and NFT owner must agree");
        assert_eq!(nft.expires, rec.expires, "name and NFT expiry must agree");
        assert_eq!(
            nft.shielded_deed.is_some(),
            rec.nft_shielded,
            "name and NFT shielded state must agree"
        );
        assert_eq!(nft.linked.program, PROGRAM);
        assert_eq!(nft.linked.authority_actor, settings_address(&PROGRAM));
        assert_eq!(nft.linked.target, *slot_id);
        assert_eq!(nft.linked.record_actor, record_address(&PROGRAM, slot_id));
    }

    fn data(&self, account: &AccountId) -> &[u8] {
        self.actors.get(account).map_or(&[], Vec::as_slice)
    }

    fn record_slot(&self, slot_id: &NameId) -> Option<NameRecord> {
        let data = self.data(&record_address(&PROGRAM, slot_id));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("a record"))
    }

    fn record(&self, base_id: &NameId) -> Option<NameRecord> {
        self.record_slot(&slot(base_id))
    }

    fn page_slot(&self, slot_id: &NameId) -> Option<Page> {
        let data = self.data(&page_address(&PROGRAM, slot_id));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("a page"))
    }

    fn page(&self, base_id: &NameId) -> Option<Page> {
        self.page_slot(&slot(base_id))
    }

    fn subname(&self, parent_slot: &NameId, sub_id: &NameId) -> Option<SubnameRecord> {
        let data = self.data(&subname_record_address(&PROGRAM, parent_slot, sub_id));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("a subname record"))
    }

    fn subname_page(&self, parent_slot: &NameId, sub_id: &NameId) -> Option<Page> {
        let data = self.data(&subname_page_address(&PROGRAM, parent_slot, sub_id));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("a subname page"))
    }

    fn settings(&self) -> Option<Settings> {
        let data = self.data(&settings_address(&PROGRAM));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("settings decode"))
    }

    fn nft(&self, token_id: &[u8; 32]) -> Option<&MockNftRecord> {
        self.nft_tokens.get(&nft_token_address(&NFT_PROGRAM, token_id))
    }

    fn market_bucket(&self, bucket: u8) -> Option<MarketBucket> {
        let data = self.data(&market_bucket_address(&PROGRAM, bucket));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("market bucket decode"))
    }

    fn site_bucket(&self, bucket: u8, page: u16) -> Option<SiteBucket> {
        let data = self.data(&site_bucket_address(&PROGRAM, bucket, page));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("site bucket decode"))
    }

    fn site_dir_header(&self) -> Option<SiteDirHeader> {
        let data = self.data(&site_dir_header_address(&PROGRAM));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("site dir header decode"))
    }

    fn commit(&mut self, base_id: &NameId, holder: AccountId, now: u64) {
        let s = slot(base_id);
        let promised = commitment(&s, &owner_tag(&s, &holder), &SECRET);
        self.run_exactly(
            vec![
                meta(commitment_address(&PROGRAM, &promised), false),
                meta(CAROL, true),
            ],
            Instruction::Commit {
                commitment: promised,
                now,
            },
        );
    }

    fn commit_public(&mut self, base_id: &NameId, holder: AccountId, now: u64) {
        let s = slot(base_id);
        let promised = commitment(&s, &owner_tag(&s, &holder), &SECRET);
        self.run_exactly(
            vec![
                meta(commitment_address(&PROGRAM, &promised), false),
                meta(CAROL, true),
            ],
            Instruction::CommitPublic {
                commitment: promised,
                now,
            },
        );
    }

    fn reveal(&mut self, base_id: &NameId, holder: AccountId, now: u64) {
        self.run_exactly(
            on_registration(base_id, holder),
            register_at(*base_id, Vec::new(), 1, 0, now),
        );
    }

    fn commit_subname(
        &mut self,
        parent_slot: &NameId,
        sub_id: &NameId,
        buyer: AccountId,
        now: u64,
        public: bool,
    ) {
        let promised =
            subname_commitment(parent_slot, sub_id, &owner_tag(sub_id, &buyer), &SECRET);
        let instruction = if public {
            Instruction::CommitPublic {
                commitment: promised,
                now,
            }
        } else {
            Instruction::Commit {
                commitment: promised,
                now,
            }
        };
        self.run_exactly(
            vec![
                meta(commitment_address(&PROGRAM, &promised), false),
                meta(buyer, true),
            ],
            instruction,
        );
    }

    /// A registry configured with every price at zero (what the tests that are not about
    /// fees run on; a registry with no settings registers nothing).
    fn free() -> Self {
        let mut chain = Self::default();
        chain.configure(PROGRAM, ALICE, [[0; TERMS]; PRICE_TIERS]);
        chain
    }

    fn configure(
        &mut self,
        signer: AccountId,
        admin: AccountId,
        prices: [[u128; TERMS]; PRICE_TIERS],
    ) {
        self.configure_with_premium(signer, admin, prices, 0);
    }

    fn configure_with_premium(
        &mut self,
        signer: AccountId,
        admin: AccountId,
        prices: [[u128; TERMS]; PRICE_TIERS],
        premium_start: u128,
    ) {
        let signer = if self.settings().is_none() {
            PROGRAM
        } else {
            signer
        };
        self.run(
            vec![meta(settings_address(&PROGRAM), false), meta(signer, true)],
            Instruction::Configure {
                admin,
                treasury: BOB,
                prices,
                mode: MODE_FEE,
                deposits: [0, 0],
                claims_root: [0; 32],
                claims_until: 0,
                claims_program: PROGRAM,
                premium_start,
                nft_program: NFT_PROGRAM,
            },
        );
    }

    fn configure_deposits(&mut self, admin: AccountId) {
        self.run(
            vec![meta(settings_address(&PROGRAM), false), meta(PROGRAM, true)],
            Instruction::Configure {
                admin,
                treasury: BOB,
                prices: PRICES,
                mode: MODE_DEPOSIT,
                deposits: DEPOSITS,
                claims_root: [0; 32],
                claims_until: 0,
                claims_program: PROGRAM,
                premium_start: 0,
                nft_program: NFT_PROGRAM,
            },
        );
    }

    fn open_claims(&mut self, leaves: &[[u8; 32]], until: u64) {
        self.run(
            vec![meta(settings_address(&PROGRAM), false), meta(PROGRAM, true)],
            Instruction::Configure {
                admin: CAROL,
                treasury: BOB,
                prices: [[0; TERMS]; PRICE_TIERS],
                mode: MODE_DEPOSIT,
                deposits: [DEPOSITS[0], DEPOSITS[1]],
                claims_root: claim_root(leaves),
                claims_until: until,
                claims_program: OLD_PROGRAM,
                premium_start: 0,
                nft_program: NFT_PROGRAM,
            },
        );
    }

    fn claim(
        &mut self,
        id: &NameId,
        holder: AccountId,
        leaves: &[[u8; 32]],
        index: usize,
        sealed: &[u8],
    ) {
        self.run(
            vec![meta(holder, true)],
            Instruction::Claim {
                id: *id,
                sealed: sealed.to_vec(),
                now: NOW,
                proof: claim_proof(leaves, index),
                price_tier: DEFAULT_TIER,
            },
        );
    }

    fn register_with_deposit(&mut self, id: &NameId, holder: AccountId, deposit: u128, now: u64) {
        let mut accounts = on_registration(id, holder);
        if deposit > 0 {
            accounts.push(AccountMeta::native_balance(
                deposit_address(&PROGRAM, &slot(id)),
                false,
            ));
        }
        self.run(accounts, deposit_registration(*id, deposit, now));
    }

    fn renew(&mut self, base_id: &NameId, payer: AccountId, now: u64) {
        self.run(
            on_renewal(base_id, payer),
            Instruction::Renew {
                id: slot(base_id),
                term: 0,
                fee: 0,
                treasury: None,
                now,
            },
        );
    }

    fn register(&mut self, base_id: &NameId, owner: AccountId, sealed: &[u8]) {
        self.run(
            on_registration(base_id, owner),
            register(*base_id, sealed.to_vec()),
        );
    }
}

// ── Core registration, profile, page, transfer, release, primary ────────

#[test]
fn anyone_can_ask_who_holds_a_name_and_only_the_holder_passes() {
    let held = to_bytes(&NameRecord {
        version: VERSION,
        owner: [1; 32],
        expires: u64::MAX,
        sealed: Vec::new(),
        claimed: false,
        price_tier: PRICE_TIER_8_PLUS,
        generation: [0; 32],
        subname_sale: None,
        nft_token_id: [0; 32],
        nft_shielded: false,
        listing: None,
        listing_nonce: 0,
        site_listed: None,
    });
    let asked = |pre_state: Vec<u8>, tag| {
        let input = ReceiveInput {
            receiver: Actor::new(ALICE, PROGRAM),
            from: Some(Actor::new(BOB, AccountId::new([9; 32]))),
            grants: Default::default(),
            pre_state: pre_state.into(),
            message: Vec::new(),
        };
        std::panic::catch_unwind(|| handle(&input, Message::RequireHolder { tag }).post_state)
    };
    assert_eq!(asked(held.clone(), [1; 32]).expect("the holder passes"), None);
    assert!(asked(held, [2; 32]).is_err(), "anyone else is refused");
    assert!(
        asked(Vec::new(), [1; 32]).is_err(),
        "an unregistered name is refused"
    );
}

#[test]
fn a_name_is_registered_with_its_first_profile() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"sealed profile");
    let s = slot(&JEF);
    let owner = owner_tag(&s, &ALICE);
    let generation = register_generation(&s, &owner, NOW, &SECRET);
    assert_eq!(
        chain.record(&JEF),
        Some(NameRecord {
            version: VERSION,
            owner,
            expires: NOW + TERM_LENGTHS_MS[1],
            sealed: b"sealed profile".to_vec(),
            claimed: false,
            price_tier: DEFAULT_TIER,
            generation,
            subname_sale: None,
            nft_token_id: nft_token_id(&s, &generation),
            nft_shielded: false,
            listing: None,
            listing_nonce: 0,
            site_listed: None,
        })
    );
}

#[test]
#[should_panic(expected = "name is already registered")]
fn a_registered_name_cannot_be_registered_again() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.register(&JEF, BOB, b"");
}

#[test]
#[should_panic(expected = "the signer's account must sign")]
fn registering_needs_the_owners_signature() {
    let mut chain = Chain::default();
    chain.run(
        on_registration(&JEF, ALICE)
            .into_iter()
            .map(|account| AccountMeta {
                is_authorized: false,
                ..account
            })
            .collect(),
        register(JEF, Vec::new()),
    );
}

#[test]
fn the_owner_replaces_the_profile() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"first");
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: slot(&JEF),
            sealed: b"second".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    let record = chain.record(&JEF).expect("registered");
    assert_eq!(record.sealed, b"second");
    assert_eq!(record.owner, owner_tag(&slot(&JEF), &ALICE));
}

#[test]
#[should_panic(expected = "signer does not own this name")]
fn someone_else_cannot_replace_the_profile() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"first");
    chain.run(
        on_record(&JEF, BOB),
        Instruction::SetRecord {
            id: slot(&JEF),
            sealed: b"hijacked".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
}

#[test]
#[should_panic(expected = "name is not registered")]
fn an_unregistered_name_has_no_profile_to_replace() {
    let mut chain = Chain::default();
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: slot(&JEF),
            sealed: b"x".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
}

#[test]
#[should_panic(expected = "sealed profile exceeds")]
fn an_oversized_profile_is_refused() {
    let mut chain = Chain::default();
    chain.register(&JEF, ALICE, &vec![0; MAX_SEALED_RECORD_LEN + 1]);
}

#[test]
fn the_owner_writes_and_removes_the_page() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: slot(&JEF),
            sealed: b"sealed page".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    assert_eq!(
        chain.page(&JEF),
        Some(Page {
            version: VERSION,
            sealed: b"sealed page".to_vec(),
        })
    );
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: slot(&JEF),
            sealed: Vec::new(),
            site_dir: SiteDirOp::Keep,
        },
    );
    assert_eq!(chain.page(&JEF), None);
}

#[test]
#[should_panic(expected = "signer does not own this name")]
fn someone_else_cannot_write_the_page() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.run(
        on_record_and_page(&JEF, BOB),
        Instruction::SetPage {
            id: slot(&JEF),
            sealed: b"defaced".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
}

#[test]
#[should_panic(expected = "sealed page exceeds")]
fn an_oversized_page_is_refused() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: slot(&JEF),
            sealed: vec![0; MAX_SEALED_PAGE_LEN + 1],
            site_dir: SiteDirOp::Keep,
        },
    );
}

#[test]
fn a_transfer_hands_over_the_name_and_empties_what_was_sealed() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"alice's profile");
    let s = slot(&JEF);
    let initial = chain.record(&JEF).expect("registered");
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: s,
            sealed: b"alice's page".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    let bob_tag = owner_tag(&s, &BOB);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: bob_tag,
            now: NOW,
        },
    );
    assert_eq!(
        chain.record(&JEF),
        Some(NameRecord {
            version: VERSION,
            owner: bob_tag,
            expires: NOW + TERM_LENGTHS_MS[1],
            sealed: Vec::new(),
            claimed: false,
            price_tier: DEFAULT_TIER,
            generation: transfer_generation(&initial.generation, &bob_tag),
            subname_sale: None,
            nft_token_id: initial.nft_token_id,
            nft_shielded: false,
            listing: None,
            listing_nonce: 0,
            site_listed: None,
        })
    );
    assert_eq!(chain.page(&JEF), None);

    chain.run(
        on_record(&JEF, BOB),
        Instruction::SetRecord {
            id: s,
            sealed: b"bob's profile".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    assert_eq!(
        chain.record(&JEF).expect("registered").sealed,
        b"bob's profile"
    );
}

#[test]
#[should_panic(expected = "signer does not own this name")]
fn someone_else_cannot_transfer_the_name() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    let s = slot(&JEF);
    chain.run(
        on_record_and_page(&JEF, BOB),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &BOB),
            now: NOW,
        },
    );
}

#[test]
#[should_panic(expected = "signer does not own this name")]
fn the_last_owner_cannot_change_a_transferred_name() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    let s = slot(&JEF);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &BOB),
            now: NOW,
        },
    );
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: s,
            sealed: b"still mine".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
}

#[test]
fn a_released_name_leaves_nothing_and_can_be_registered_again() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"alice's profile");
    let s = slot(&JEF);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: s,
            sealed: b"alice's page".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Release { id: s, refund: 0 },
    );
    assert_eq!(chain.record(&JEF), None);
    assert_eq!(chain.page(&JEF), None);
    assert!(chain.data(&record_address(&PROGRAM, &s)).is_empty());
    assert!(chain.data(&page_address(&PROGRAM, &s)).is_empty());

    chain.register(&JEF, BOB, b"bob's profile");
    assert_eq!(
        chain.record(&JEF).expect("registered").owner,
        owner_tag(&s, &BOB)
    );
}

#[test]
#[should_panic(expected = "signer does not own this name")]
fn someone_else_cannot_release_the_name() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.run(
        on_record_and_page(&JEF, BOB),
        Instruction::Release {
            id: slot(&JEF),
            refund: 0,
        },
    );
}

#[test]
#[should_panic(expected = "name is not registered")]
fn an_unregistered_name_cannot_be_released() {
    let mut chain = Chain::default();
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Release {
            id: slot(&JEF),
            refund: 0,
        },
    );
}

#[test]
fn one_names_changes_never_touch_another() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"jef");
    chain.register(&ADA, BOB, b"ada");
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Release {
            id: slot(&JEF),
            refund: 0,
        },
    );
    assert_eq!(chain.record(&ADA).expect("registered").sealed, b"ada");
    // ADA's record and the settings.
    assert_eq!(
        chain.actors.values().filter(|data| !data.is_empty()).count(),
        2
    );
}

#[test]
fn an_account_publishes_and_withdraws_the_name_it_is_shown_as() {
    let mut chain = Chain::default();
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetPrimary { name: "jef".into() },
    );
    let primary: PrimaryName = borsh::from_slice(chain.data(&ALICE)).expect("a reverse record");
    assert_eq!(primary.name, "jef");

    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetPrimary {
            name: "blog.alice".into(),
        },
    );
    let primary: PrimaryName = borsh::from_slice(chain.data(&ALICE)).expect("a reverse record");
    assert_eq!(primary.name, "blog.alice");

    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetPrimary {
            name: String::new(),
        },
    );
    assert!(chain.data(&ALICE).is_empty());
}

#[test]
#[should_panic(expected = "name must be 1-32 chars")]
fn a_published_name_must_be_a_valid_name() {
    let mut chain = Chain::default();
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetPrimary {
            name: "Not A Name".into(),
        },
    );
}

#[test]
#[should_panic(expected = "name must be 1-32 chars")]
fn double_hyphen_cannot_be_published_as_primary() {
    let mut chain = Chain::default();
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetPrimary {
            name: "a--b".into(),
        },
    );
}

#[test]
#[should_panic(expected = "the signer's account must sign")]
fn nobody_can_publish_a_name_for_someone_elses_account() {
    let mut chain = Chain::default();
    chain.run(
        vec![meta(ALICE, false)],
        Instruction::SetPrimary { name: "jef".into() },
    );
}

#[test]
fn names_are_normalised_and_checked() {
    for typed in [
        "jef",
        "jef.lez",
        "Jef.LEZ",
        "  jef.lez  ",
        "lns:jef",
        "lns://jef",
        "@Jef",
    ] {
        assert_eq!(normalize_name(typed), "jef", "{typed}");
    }
    for typed in [
        "blog.alice",
        "Blog.Alice",
        "lns://Blog.Alice",
        "lns:blog.alice",
        "@blog.alice",
        "blog.alice.lez",
    ] {
        assert_eq!(normalize_name(typed), "blog.alice", "{typed}");
    }
    for name in [
        "a",
        "jef",
        "my-name-2",
        &"a".repeat(32),
        "blog.alice",
        "a-b.c-d",
        &format!("{}.{}", "a".repeat(30), "b".repeat(31)),
    ] {
        assert!(validate_name(name).is_ok(), "{name}");
    }
    assert_eq!(split_subname("blog.alice"), Some(("blog", "alice")));
    assert_eq!(split_subname("alice"), None);
    assert_eq!(split_subname("a.b.c"), None);

    for name in [
        "",
        "-jef",
        "jef-",
        "a--b",
        "xn--abc",
        "Jef",
        "j f",
        &"a".repeat(33),
        ".alice",
        "blog.",
        "a..b",
        "a.b.c",
        "a--b.alice",
        "blog.a--b",
        "-blog.alice",
        "blog-.alice",
        "blog.-alice",
        "blog.alice-",
        &format!("{}.{}", "a".repeat(33), "b"),
        &format!("{}.{}", "a", "b".repeat(33)),
        &format!("{}.{}", "a".repeat(31), "b".repeat(31)),
    ] {
        assert!(validate_name(name).is_err(), "{name}");
    }
    assert_eq!(price_tier_for_len(1), PRICE_TIER_5);
    assert_eq!(price_tier_for_len(4), PRICE_TIER_5);
    assert_eq!(price_tier_for_len(5), PRICE_TIER_5);
    assert_eq!(price_tier_for_len(6), PRICE_TIER_6_7);
    assert_eq!(price_tier_for_len(7), PRICE_TIER_6_7);
    assert_eq!(price_tier_for_len(8), PRICE_TIER_8_PLUS);
    assert_eq!(price_tier_for_len(32), PRICE_TIER_8_PLUS);
}

#[test]
fn a_names_accounts_differ_from_each_other_and_from_other_names() {
    let all = [
        record_address(&PROGRAM, &JEF),
        page_address(&PROGRAM, &JEF),
        record_address(&PROGRAM, &ADA),
        page_address(&PROGRAM, &ADA),
        subname_record_address(&PROGRAM, &JEF, &BLOG_SUB),
        subname_page_address(&PROGRAM, &JEF, &BLOG_SUB),
        subname_record_address(&PROGRAM, &ADA, &BLOG_SUB),
        subname_record_address(&PROGRAM, &JEF, &SHOP_SUB),
        record_address(&PROGRAM, &BLOG_SUB),
        market_bucket_address(&PROGRAM, 0),
        market_bucket_address(&PROGRAM, 1),
        site_dir_header_address(&PROGRAM),
        site_bucket_address(&PROGRAM, 0, 0),
        site_bucket_address(&PROGRAM, 0, 1),
        site_bucket_address(&PROGRAM, 1, 0),
    ];
    for (index, account) in all.iter().enumerate() {
        assert!(!all[index + 1..].contains(account));
    }
    assert_ne!(record_address(&PROGRAM, &JEF), record_address(&ALICE, &JEF));
    assert_ne!(
        tiered_id(&JEF, PRICE_TIER_5),
        tiered_id(&JEF, PRICE_TIER_6_7)
    );
    assert_ne!(
        tiered_id(&JEF, PRICE_TIER_6_7),
        tiered_id(&JEF, PRICE_TIER_8_PLUS)
    );
    assert_ne!(tiered_id(&JEF, PRICE_TIER_5), JEF);
}

// ── Borsh specification vectors (v8) ────────────────────────────────────

#[test]
fn addresses_and_instructions_match_the_specification() {
    let id: NameId = core::array::from_fn(|index| index as u8);
    assert_eq!(record_address(&PROGRAM, &id).to_string(), RECORD_VECTOR);
    assert_eq!(page_address(&PROGRAM, &id).to_string(), PAGE_VECTOR);

    let hex = |bytes: Vec<u8>| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let inst_hex = |instruction: &Instruction| -> String {
        hex(borsh::to_vec(instruction).expect("the instruction serializes"))
    };
    let id_hex = hex(id.to_vec());
    let sub_id = [0x33; 32];
    let sub_hex = "33".repeat(32);

    // 0: Register
    assert_eq!(
        inst_hex(&Instruction::Register {
            id,
            sealed: vec![0xEE, 0xFF],
            term: 1,
            fee: 100_000,
            treasury: None,
            now: NOW,
            secret: [0x5A; 32],
            deposit: false,
            length: LengthProof::Membership(shortlist::Membership {
                index: 7,
                tier: TIER_THREE,
                path: Vec::new(),
            }),
            price_tier: PRICE_TIER_8_PLUS,
        }),
        format!(
            "00{id_hex}02000000eeff01a0860100000000000000000000000000000068e5cf8b010000{}00000700000003{}02",
            "5a".repeat(32),
            "00".repeat(4)
        )
    );
    // 1: Renew
    assert_eq!(
        inst_hex(&Instruction::Renew {
            id,
            term: 2,
            fee: 0,
            treasury: None,
            now: NOW,
        }),
        format!("01{id_hex}02{}0068e5cf8b010000", "00".repeat(17))
    );
    // 2: SetRecord (Keep & Upsert)
    assert_eq!(
        inst_hex(&Instruction::SetRecord {
            id,
            sealed: vec![0xEE],
            site_dir: SiteDirOp::Keep,
        }),
        format!("02{id_hex}01000000ee00")
    );
    assert_eq!(
        inst_hex(&Instruction::SetRecord {
            id,
            sealed: vec![0xEE],
            site_dir: SiteDirOp::Upsert {
                name: "alice".into(),
                title: "hi".into(),
                page: 0,
                now: NOW,
            },
        }),
        format!("02{id_hex}01000000ee0105000000616c69636502000000686900000068e5cf8b010000")
    );
    // 3: SetPage (Remove)
    assert_eq!(
        inst_hex(&Instruction::SetPage {
            id,
            sealed: Vec::new(),
            site_dir: SiteDirOp::Remove,
        }),
        format!("03{id_hex}0000000002")
    );
    // 4: Transfer (now includes `now: u64`)
    assert_eq!(
        inst_hex(&Instruction::Transfer {
            id,
            new_owner: [0x02; 32],
            now: NOW,
        }),
        format!("04{id_hex}{}0068e5cf8b010000", "02".repeat(32))
    );
    // 5: Release
    assert_eq!(
        inst_hex(&Instruction::Release { id, refund: 0 }),
        format!("05{id_hex}{}", "00".repeat(16))
    );
    // 6: SetPrimary
    assert_eq!(
        inst_hex(&Instruction::SetPrimary { name: "jef".into() }),
        "06030000006a6566"
    );
    // 7: Configure (added premium_start: u128, nft_program: AccountId)
    let table_hex: String = (1u8..=12)
        .map(|n| format!("{n:02x}{}", "00".repeat(15)))
        .collect();
    assert_eq!(
        inst_hex(&Instruction::Configure {
            admin: ALICE,
            treasury: BOB,
            prices: [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12]],
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: DEFAULT_PREMIUM_START,
            nft_program: NFT_PROGRAM,
        }),
        format!(
            "07{}{}{table_hex}00{}{}00286bee000000000000000000000000{}",
            "01".repeat(32),
            "02".repeat(32),
            "00".repeat(72),
            "07".repeat(32),
            "09".repeat(32),
        )
    );
    // 8: Commit
    assert_eq!(
        inst_hex(&Instruction::Commit {
            commitment: [0xC0; 32],
            now: NOW,
        }),
        format!("08{}0068e5cf8b010000", "c0".repeat(32))
    );
    // 9: Claim
    assert_eq!(
        inst_hex(&Instruction::Claim {
            id,
            sealed: vec![0xEE],
            now: NOW,
            proof: vec![[0x01; 32], [0x02; 32]],
            price_tier: PRICE_TIER_6_7,
        }),
        format!(
            "09{id_hex}01000000ee0068e5cf8b01000002000000{}{}01",
            "01".repeat(32),
            "02".repeat(32)
        )
    );
    // 10 (0x0a): CommitPublic
    assert_eq!(
        inst_hex(&Instruction::CommitPublic {
            commitment: [0xC0; 32],
            now: NOW,
        }),
        format!("0a{}0068e5cf8b010000", "c0".repeat(32))
    );
    // 11 (0x0b): SetPrice
    assert_eq!(
        inst_hex(&Instruction::SetPrice {
            price_tier: PRICE_TIER_5,
            term: TERM_PERMANENT,
            price: 400_000_000,
        }),
        "0b00030084d717000000000000000000000000"
    );
    // 12 (0x0c): SetSubnameSale
    assert_eq!(
        inst_hex(&Instruction::SetSubnameSale {
            id,
            sale: Some(SubnameSale {
                price: 100_000,
                payout: BOB
            }),
        }),
        format!(
            "0c{id_hex}01a0860100000000000000000000000000{}",
            "02".repeat(32)
        )
    );
    assert_eq!(
        inst_hex(&Instruction::SetSubnameSale { id, sale: None }),
        format!("0c{id_hex}00")
    );
    // 13..19 (0x0d..0x13): subnames (unchanged)
    assert_eq!(
        inst_hex(&Instruction::CreateSubname {
            parent_id: id,
            sub_id,
            owner: [0x02; 32],
            revocable: true,
            sealed: vec![0xEE],
            now: NOW,
        }),
        format!(
            "0d{id_hex}{sub_hex}{}0101000000ee0068e5cf8b010000",
            "02".repeat(32)
        )
    );
    assert_eq!(
        inst_hex(&Instruction::RevokeSubname {
            parent_id: id,
            sub_id,
            now: NOW,
        }),
        format!("0e{id_hex}{sub_hex}0068e5cf8b010000")
    );
    assert_eq!(
        inst_hex(&Instruction::BuySubname {
            parent_id: id,
            sub_id,
            sealed: vec![0xEE],
            price: 100_000,
            payout: Some(BOB),
            now: NOW,
            secret: [0x5A; 32],
        }),
        format!(
            "0f{id_hex}{sub_hex}01000000eea086010000000000000000000000000001{}0068e5cf8b010000{}",
            "02".repeat(32),
            "5a".repeat(32),
        )
    );
    assert_eq!(
        inst_hex(&Instruction::SetSubnameRecord {
            parent_id: id,
            sub_id,
            sealed: vec![0xEE],
            now: None,
        }),
        format!("10{id_hex}{sub_hex}01000000ee00")
    );
    assert_eq!(
        inst_hex(&Instruction::SetSubnamePage {
            parent_id: id,
            sub_id,
            sealed: Vec::new(),
            now: None,
        }),
        format!("11{id_hex}{sub_hex}0000000000")
    );
    assert_eq!(
        inst_hex(&Instruction::TransferSubname {
            parent_id: id,
            sub_id,
            new_owner: [0x02; 32],
            now: Some(NOW),
        }),
        format!("12{id_hex}{sub_hex}{}010068e5cf8b010000", "02".repeat(32))
    );
    assert_eq!(
        inst_hex(&Instruction::ReleaseSubname {
            parent_id: id,
            sub_id,
            now: None,
        }),
        format!("13{id_hex}{sub_hex}00")
    );
    // 20 (0x14): SetPremium
    assert_eq!(
        inst_hex(&Instruction::SetPremium {
            premium_start: DEFAULT_PREMIUM_START,
        }),
        "1400286bee000000000000000000000000"
    );
    // 21 (0x15): List (public with display_name, and unlisted OTC)
    assert_eq!(
        inst_hex(&Instruction::List {
            id,
            price: 10_000_000,
            pay_to: BOB,
            expires_at: Some(NOW),
            now: NOW,
            display_name: Some("alice".into()),
        }),
        format!(
            "15{id_hex}80969800000000000000000000000000{}010068e5cf8b0100000068e5cf8b0100000105000000616c696365",
            "02".repeat(32)
        )
    );
    assert_eq!(
        inst_hex(&Instruction::List {
            id,
            price: 10_000_000,
            pay_to: BOB,
            expires_at: None,
            now: NOW,
            display_name: None,
        }),
        format!(
            "15{id_hex}80969800000000000000000000000000{}000068e5cf8b01000000",
            "02".repeat(32)
        )
    );
    // 22 (0x16): Cancel
    assert_eq!(inst_hex(&Instruction::Cancel { id }), format!("16{id_hex}"));
    // 23 (0x17): Buy
    assert_eq!(
        inst_hex(&Instruction::Buy {
            id,
            price: 10_000_000,
            pay_to: BOB,
            treasury: CAROL,
            expected_nonce: 1,
            now: NOW,
        }),
        format!(
            "17{id_hex}80969800000000000000000000000000{}{}01000000000000000068e5cf8b010000",
            "02".repeat(32),
            "03".repeat(32),
        )
    );
    // 24 (0x18): ShieldDeed
    assert_eq!(
        inst_hex(&Instruction::ShieldDeed {
            id,
            deed_account: DEED_PDA,
            now: NOW,
        }),
        format!("18{id_hex}{}0068e5cf8b010000", "0a".repeat(32))
    );
    // 25 (0x19): UnshieldDeed
    assert_eq!(
        inst_hex(&Instruction::UnshieldDeed { id }),
        format!("19{id_hex}")
    );
    // 26 (0x1a): RefreshShieldedDeed
    assert_eq!(
        inst_hex(&Instruction::RefreshShieldedDeed { id }),
        format!("1a{id_hex}")
    );

    // Cross-program messages: Message::NftTransferHook (0x03) & NftAuthoritySyncMessage (0x02)
    assert_eq!(
        hex(to_bytes(&Message::NftTransferHook {
            id,
            token_id: [0x44; 32],
            expected_old_owner: [0x01; 32],
            new_owner: [0x02; 32],
            now: NOW,
        })),
        format!(
            "03{id_hex}{}{}{}0068e5cf8b010000",
            "44".repeat(32),
            "01".repeat(32),
            "02".repeat(32),
        )
    );
    // Mint, byte-for-byte what lez_nft v3 pins in `borsh_vector_authority_sync_and_read_messages`.
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(NftAuthorityOp::Mint {
            token_id: [0xAA; 32],
            owner: [0xBB; 32],
            linked: LinkedAuthority {
                program: AccountId::new([0x09; 32]),
                authority_actor: AccountId::new([0x40; 32]),
                target: [0x11; 32],
                record_actor: AccountId::new([0x41; 32]),
            },
            content: b"{}".to_vec(),
            expires: 1_000,
        }))),
        format!(
            "0200{}{}{}{}{}{}020000007b7de803000000000000",
            "aa".repeat(32),
            "bb".repeat(32),
            "09".repeat(32),
            "40".repeat(32),
            "11".repeat(32),
            "41".repeat(32),
        )
    );
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(NftAuthorityOp::Transfer {
            token_id: [0x44; 32],
            new_owner: [0x02; 32],
        }))),
        format!("0201{}{}", "44".repeat(32), "02".repeat(32))
    );
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(NftAuthorityOp::Burn {
            token_id: [0x44; 32],
        }))),
        format!("0202{}", "44".repeat(32))
    );
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(
            NftAuthorityOp::SetExpiry {
                token_id: [0x44; 32],
                expires: u64::MAX,
            }
        ))),
        format!("0203{}ffffffffffffffff", "44".repeat(32))
    );
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(NftAuthorityOp::Shield {
            token_id: [0x44; 32],
            deed_account: DEED_PDA,
            expires: u64::MAX,
        }))),
        format!(
            "0204{}{}ffffffffffffffff",
            "44".repeat(32),
            "0a".repeat(32)
        )
    );
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(
            NftAuthorityOp::Unshield {
                token_id: [0x44; 32],
            }
        ))),
        format!("0205{}", "44".repeat(32))
    );
    assert_eq!(
        hex(to_bytes(&NftAuthoritySyncMessage(
            NftAuthorityOp::RefreshShielded {
                token_id: [0x44; 32],
                expires: u64::MAX,
            }
        ))),
        format!("0206{}ffffffffffffffff", "44".repeat(32))
    );

    // Account layouts (v8): NameRecord, SubnameRecord, MarketBucket, SiteBucket, SiteDirHeader
    let rec = NameRecord {
        version: VERSION,
        owner: [0x01; 32],
        expires: u64::MAX,
        sealed: vec![0xEE],
        claimed: false,
        price_tier: PRICE_TIER_5,
        generation: [0x99; 32],
        subname_sale: Some(SubnameSale {
            price: 100_000,
            payout: BOB,
        }),
        nft_token_id: [0x44; 32],
        nft_shielded: false,
        listing: Some(Listing {
            price: 10_000_000,
            pay_to: CAROL,
            expires_at: None,
            nonce: 1,
            in_market: true,
        }),
        listing_nonce: 1,
        site_listed: Some(0),
    };
    assert_eq!(
        hex(to_bytes(&rec)),
        format!(
            "08{}ffffffffffffffff01000000ee0000{}01a0860100000000000000000000000000{}{}000180969800000000000000000000000000{}000100000000000000010100000000000000010000",
            "01".repeat(32),
            "99".repeat(32),
            "02".repeat(32),
            "44".repeat(32),
            "03".repeat(32),
        )
    );
    let sub_perm = SubnameRecord {
        version: VERSION,
        owner: [0x02; 32],
        kind: SubnameKind::Permanent,
        sealed: vec![0xEE],
    };
    assert_eq!(
        hex(to_bytes(&sub_perm)),
        format!("08{}0001000000ee", "02".repeat(32))
    );
    let sub_rev = SubnameRecord {
        version: VERSION,
        owner: [0x02; 32],
        kind: SubnameKind::Revocable {
            parent_generation: [0x99; 32],
        },
        sealed: Vec::new(),
    };
    assert_eq!(
        hex(to_bytes(&sub_rev)),
        format!("08{}01{}00000000", "02".repeat(32), "99".repeat(32))
    );
    let header = SiteDirHeader {
        version: VERSION,
        active_page: [0; 16],
        total_listed: 1,
    };
    assert_eq!(
        hex(to_bytes(&header)),
        format!("08{}01000000", "00".repeat(32))
    );
    let sb = SiteBucket {
        version: VERSION,
        entries: vec![SiteEntry {
            id,
            name: "alice".into(),
            title: "hi".into(),
            updated_at: NOW,
            name_expires: u64::MAX,
        }],
    };
    assert_eq!(
        hex(to_bytes(&sb)),
        format!(
            "0801000000{id_hex}05000000616c6963650200000068690068e5cf8b010000ffffffffffffffff"
        )
    );
    let mb = MarketBucket {
        version: VERSION,
        entries: vec![MarketEntry {
            id,
            price: 10_000_000,
            pay_to: BOB,
            expires_at: None,
            name_expires: u64::MAX,
            price_tier: PRICE_TIER_5,
            nonce: 1,
            nft_token_id: [0x44; 32],
            display_name: Some("alice".into()),
        }],
    };
    assert_eq!(
        hex(to_bytes(&mb)),
        format!(
            "0801000000{id_hex}80969800000000000000000000000000{}00ffffffffffffffff000100000000000000{}0105000000616c696365",
            "02".repeat(32),
            "44".repeat(32),
        )
    );
}

// ── Events & privacy invariants ─────────────────────────────────────────

#[test]
fn events_carry_the_identifier_and_never_a_name() {
    let s = slot(&JEF);
    let events = run_plan_events(on_registration(&JEF, ALICE), register(JEF, Vec::new()));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].selector, event_selector(Registered::SELECTOR_NAME));
    assert_eq!(
        borsh::from_slice::<Registered>(&events[0].data).expect("decodes"),
        Registered {
            id: s,
            expires: NOW + TERM_LENGTHS_MS[1],
        }
    );

    let events = run_plan_events(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &BOB),
            now: NOW,
        },
    );
    assert_eq!(
        events[0].selector,
        event_selector(Transferred::SELECTOR_NAME)
    );

    let events = run_plan_events(
        on_record_and_page(&JEF, ALICE),
        Instruction::Release { id: s, refund: 0 },
    );
    assert_eq!(events[0].selector, event_selector(Released::SELECTOR_NAME));

    assert!(run_plan_events(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: s,
            sealed: vec![1],
            site_dir: SiteDirOp::Keep,
        },
    )
    .is_empty());
}

#[test]
fn no_effect_or_event_names_a_holder() {
    let holder = ALICE.into_value();
    let carries_holder = |bytes: &[u8]| bytes.windows(32).any(|window| window == holder);
    let s = slot(&JEF);
    let instructions = [
        (on_registration(&JEF, ALICE), register(JEF, vec![9])),
        (
            on_record(&JEF, ALICE),
            Instruction::SetRecord {
                id: s,
                sealed: vec![9],
                site_dir: SiteDirOp::Upsert {
                    name: "alice".into(),
                    title: "site".into(),
                    page: 0,
                    now: NOW,
                },
            },
        ),
        (
            on_record_and_page(&JEF, ALICE),
            Instruction::SetPage {
                id: s,
                sealed: vec![9],
                site_dir: SiteDirOp::Remove,
            },
        ),
        (
            on_record_and_page(&JEF, ALICE),
            Instruction::Transfer {
                id: s,
                new_owner: owner_tag(&s, &BOB),
                now: NOW,
            },
        ),
        (
            on_record_and_page(&JEF, ALICE),
            Instruction::Release { id: s, refund: 0 },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::List {
                id: s,
                price: 10_000_000,
                pay_to: CAROL, // dedicated public receiving account, not holder
                expires_at: Some(NOW + DAY_MS),
                now: NOW,
                display_name: Some("alice".into()),
            },
        ),
        (vec![meta(ALICE, true)], Instruction::Cancel { id: s }),
        (
            vec![native(ALICE)],
            Instruction::Buy {
                id: s,
                price: 10_000_000,
                pay_to: CAROL,
                treasury: BOB,
                expected_nonce: 1,
                now: NOW,
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::ShieldDeed {
                id: s,
                deed_account: DEED_PDA,
                now: NOW,
            },
        ),
        (vec![meta(ALICE, true)], Instruction::UnshieldDeed { id: s }),
        (
            vec![meta(ALICE, true)],
            Instruction::RefreshShieldedDeed { id: s },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::SetSubnameSale {
                id: s,
                sale: Some(SubnameSale {
                    price: 10,
                    payout: BOB,
                }),
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::CreateSubname {
                parent_id: s,
                sub_id: BLOG_SUB,
                owner: owner_tag(&BLOG_SUB, &BOB),
                revocable: true,
                sealed: vec![9],
                now: NOW,
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::RevokeSubname {
                parent_id: s,
                sub_id: BLOG_SUB,
                now: NOW,
            },
        ),
        (
            vec![native(ALICE)],
            Instruction::BuySubname {
                parent_id: s,
                sub_id: BLOG_SUB,
                sealed: vec![9],
                price: 10,
                payout: Some(BOB),
                now: NOW,
                secret: SECRET,
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::SetSubnameRecord {
                parent_id: s,
                sub_id: BLOG_SUB,
                sealed: vec![9],
                now: Some(NOW),
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::SetSubnamePage {
                parent_id: s,
                sub_id: BLOG_SUB,
                sealed: vec![9],
                now: None,
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::TransferSubname {
                parent_id: s,
                sub_id: BLOG_SUB,
                new_owner: owner_tag(&BLOG_SUB, &BOB),
                now: Some(NOW),
            },
        ),
        (
            vec![meta(ALICE, true)],
            Instruction::ReleaseSubname {
                parent_id: s,
                sub_id: BLOG_SUB,
                now: Some(NOW),
            },
        ),
    ];
    for (accounts, instruction) in instructions {
        let output = plan(&input(accounts, &instruction), instruction);
        let output = output.output();
        for effect in &output.effects {
            assert!(!carries_holder(&effect.data), "an effect carries the holder");
        }
        for event in &output.events {
            assert!(!carries_holder(&event.data), "an event carries the holder");
        }
    }
    assert_ne!(owner_tag(&JEF, &ALICE), owner_tag(&ADA, &ALICE));
}

// ── Expiry, renewal, tiered pricing, commit-reveal, deposits, claims ────

#[test]
fn a_name_past_its_grace_period_can_be_registered_by_anyone() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"alice's profile");
    let s = slot(&JEF);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: s,
            sealed: b"alice's page".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    let later = NOW + YEAR + GRACE_MS;
    chain.run(
        on_registration(&JEF, BOB),
        register_at(JEF, b"bob's profile".to_vec(), 0, 0, later),
    );
    let bob_tag = owner_tag(&s, &BOB);
    let generation = register_generation(&s, &bob_tag, later, &SECRET);
    assert_eq!(
        chain.record(&JEF),
        Some(NameRecord {
            version: VERSION,
            owner: bob_tag,
            expires: later + MONTH,
            sealed: b"bob's profile".to_vec(),
            claimed: false,
            price_tier: DEFAULT_TIER,
            generation,
            subname_sale: None,
            nft_token_id: nft_token_id(&s, &generation),
            nft_shielded: false,
            listing: None,
            listing_nonce: 0,
            site_listed: None,
        })
    );
    assert_eq!(chain.page(&JEF), None);
}

#[test]
#[should_panic(expected = "name is already registered")]
fn a_name_in_its_grace_period_cannot_be_registered() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.run(
        on_registration(&JEF, BOB),
        register_at(JEF, Vec::new(), 1, 0, NOW + YEAR + GRACE_MS - 1),
    );
}

#[test]
fn a_renewal_extends_from_the_later_of_the_expiry_and_now() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"profile");
    chain.renew(&JEF, ALICE, NOW + 1);
    let record = chain.record(&JEF).expect("registered");
    assert_eq!(record.expires, NOW + YEAR + MONTH);
    assert_eq!(record.sealed, b"profile");

    let late = record.expires + GRACE_MS - 1;
    chain.renew(&JEF, BOB, late);
    let record = chain.record(&JEF).expect("registered");
    assert_eq!(
        (record.owner, record.expires),
        (owner_tag(&slot(&JEF), &ALICE), late + MONTH)
    );
}

#[test]
#[should_panic(expected = "name has lapsed")]
fn a_name_past_its_grace_period_cannot_be_renewed() {
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    chain.renew(&JEF, ALICE, NOW + YEAR + GRACE_MS);
}

#[test]
#[should_panic(expected = "name is not registered")]
fn an_unregistered_name_cannot_be_renewed() {
    Chain::default().renew(&JEF, ALICE, NOW);
}

#[test]
#[should_panic(expected = "term must be 0, 1, 2 or 3")]
fn an_unknown_term_is_refused() {
    Chain::default().run(
        on_registration(&JEF, ALICE),
        register_at(JEF, Vec::new(), 4, 0, NOW),
    );
}

#[test]
#[should_panic(expected = "the registry has no settings")]
fn an_unconfigured_registry_takes_no_registrations() {
    Chain::default().run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), 1, 5, NOW),
    );
}

#[test]
fn a_configured_registry_charges_the_price_of_the_term() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    chain.assert_nft_lockstep(&slot(&JEF));
    chain.run(
        paying(on_renewal(&JEF, CAROL), BOB),
        Instruction::Renew {
            id: slot(&JEF),
            term: TERM_5Y,
            fee: row[usize::from(TERM_5Y)],
            treasury: None,
            now: NOW,
        },
    );
    chain.assert_nft_lockstep(&slot(&JEF));
    let record = chain.record(&JEF).expect("registered");
    assert_eq!(
        (record.owner, record.expires),
        (owner_tag(&slot(&JEF), &ALICE), NOW + YEAR + 5 * YEAR)
    );
}

#[test]
fn length_tiers_and_permanent_term_are_priced_from_the_table() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    // Permanent is 20x the 1-year price across every tier.
    for row in PRICES {
        assert_eq!(row[usize::from(TERM_PERMANENT)], row[usize::from(TERM_1Y)] * 20);
    }

    let id5: NameId = [0x51; 32];
    chain.run(
        paying(on_registration_tier(&id5, PRICE_TIER_5, ALICE), BOB),
        register_tier_at(id5, b"5char".to_vec(), TERM_1Y, 20_000_000, NOW, PRICE_TIER_5),
    );
    chain.assert_nft_lockstep(&slot_of(&id5, PRICE_TIER_5));

    chain.run(
        paying(on_renewal_slot(&slot_of(&id5, PRICE_TIER_5), ALICE), BOB),
        Instruction::Renew {
            id: slot_of(&id5, PRICE_TIER_5),
            term: TERM_PERMANENT,
            fee: 400_000_000,
            treasury: None,
            now: NOW,
        },
    );
    assert_eq!(
        chain
            .record_slot(&slot_of(&id5, PRICE_TIER_5))
            .expect("perm")
            .expires,
        u64::MAX
    );
    chain.assert_nft_lockstep(&slot_of(&id5, PRICE_TIER_5));

    let id6: NameId = [0x61; 32];
    chain.run(
        paying(on_registration_tier(&id6, PRICE_TIER_6_7, ALICE), BOB),
        register_tier_at(
            id6,
            b"6char".to_vec(),
            TERM_PERMANENT,
            100_000_000,
            NOW,
            PRICE_TIER_6_7,
        ),
    );
    let rec6 = chain.record_slot(&slot_of(&id6, PRICE_TIER_6_7)).expect("6char");
    assert_eq!((rec6.expires, rec6.price_tier), (u64::MAX, PRICE_TIER_6_7));
    chain.assert_nft_lockstep(&slot_of(&id6, PRICE_TIER_6_7));

    let id8: NameId = [0x81; 32];
    chain.run(
        paying(on_registration_tier(&id8, PRICE_TIER_8_PLUS, ALICE), BOB),
        register_tier_at(
            id8,
            b"8char".to_vec(),
            TERM_30D,
            100_000,
            NOW,
            PRICE_TIER_8_PLUS,
        ),
    );
    assert_eq!(
        chain
            .record_slot(&slot_of(&id8, PRICE_TIER_8_PLUS))
            .expect("8char")
            .expires,
        NOW + MONTH
    );
    chain.assert_nft_lockstep(&slot_of(&id8, PRICE_TIER_8_PLUS));
}

#[test]
fn paying_a_cheaper_tier_cannot_occupy_a_shorter_names_slot() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let five_char_id: NameId = [0x55; 32];

    chain.run(
        paying(
            on_registration_tier(&five_char_id, PRICE_TIER_8_PLUS, CAROL),
            BOB,
        ),
        register_tier_at(
            five_char_id,
            b"spoof".to_vec(),
            TERM_1Y,
            1_000_000,
            NOW,
            PRICE_TIER_8_PLUS,
        ),
    );
    assert_eq!(chain.record_slot(&slot_of(&five_char_id, PRICE_TIER_5)), None);

    chain.run(
        paying(on_registration_tier(&five_char_id, PRICE_TIER_5, ALICE), BOB),
        register_tier_at(
            five_char_id,
            b"real".to_vec(),
            TERM_1Y,
            20_000_000,
            NOW,
            PRICE_TIER_5,
        ),
    );
    assert_eq!(
        chain
            .record_slot(&slot_of(&five_char_id, PRICE_TIER_5))
            .expect("real")
            .sealed,
        b"real"
    );
}

#[test]
fn admin_updates_one_price_cell_affecting_only_new_purchases_and_renewals() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let id5: NameId = [0x52; 32];
    chain.run(
        paying(on_registration_tier(&id5, PRICE_TIER_5, CAROL), BOB),
        register_tier_at(id5, b"old".to_vec(), TERM_1Y, 20_000_000, NOW, PRICE_TIER_5),
    );
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(ALICE, true)],
        Instruction::SetPrice {
            price_tier: PRICE_TIER_5,
            term: TERM_1Y,
            price: 25_000_000,
        },
    );
    assert_eq!(chain.settings().expect("settings").prices[0][1], 25_000_000);
    assert_eq!(chain.settings().expect("settings").prices[0][3], 400_000_000);

    chain.run(
        paying(on_renewal_slot(&slot_of(&id5, PRICE_TIER_5), CAROL), BOB),
        Instruction::Renew {
            id: slot_of(&id5, PRICE_TIER_5),
            term: TERM_1Y,
            fee: 25_000_000,
            treasury: None,
            now: NOW,
        },
    );
    assert_eq!(
        chain
            .record_slot(&slot_of(&id5, PRICE_TIER_5))
            .expect("renewed")
            .expires,
        NOW + 2 * YEAR
    );
}

#[test]
#[should_panic(expected = "signer is not the registry's admin")]
fn non_admin_cannot_set_price() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(CAROL, true)],
        Instruction::SetPrice {
            price_tier: PRICE_TIER_5,
            term: TERM_1Y,
            price: 1,
        },
    );
}

#[test]
#[should_panic(expected = "a permanent or deposit-held name does not lapse or renew")]
fn a_permanent_fee_name_cannot_be_renewed() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let perm_price = PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_PERMANENT)];
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_PERMANENT, perm_price, NOW),
    );
    chain.run(
        paying(on_renewal(&JEF, ALICE), BOB),
        Instruction::Renew {
            id: slot(&JEF),
            term: TERM_1Y,
            fee: PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_1Y)],
            treasury: None,
            now: NOW,
        },
    );
}

#[test]
#[should_panic(expected = "the fee is not the price of this term")]
fn a_wrong_fee_is_refused() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_30D)], NOW),
    );
}

#[test]
#[should_panic(expected = "the fee is not the price of this term")]
fn a_configured_registry_is_not_free() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    chain.register(&JEF, ALICE, b"");
}

#[test]
#[should_panic(expected = "the treasury account is not the registry's treasury")]
fn a_fee_paid_to_another_account_is_refused() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    chain.run(
        paying(on_registration(&JEF, ALICE), CAROL),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
}

#[test]
fn the_treasury_pays_nothing() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    chain.register(&JEF, BOB, b"");
    assert_eq!(
        chain.record(&JEF).expect("registered").owner,
        owner_tag(&slot(&JEF), &BOB)
    );
    chain.assert_nft_lockstep(&slot(&JEF));
}

#[test]
#[should_panic(expected = "the fee is not the price of this term")]
fn the_treasury_cannot_pay_itself_a_fee() {
    let mut chain = Chain::default();
    chain.configure(ALICE, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    chain.run(
        paying(on_registration(&JEF, BOB), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
}

#[test]
#[should_panic(expected = "the first settings must be signed by the program's own account")]
fn nobody_but_the_deployer_configures_a_fresh_registry() {
    Chain::default().run(
        vec![meta(settings_address(&PROGRAM), false), meta(CAROL, true)],
        Instruction::Configure {
            admin: CAROL,
            treasury: CAROL,
            prices: PRICES,
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: 0,
            nft_program: NFT_PROGRAM,
        },
    );
}

#[test]
#[should_panic(expected = "nft_program is immutable once configured")]
fn nft_program_cannot_be_changed_after_initial_configure() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(ALICE, true)],
        Instruction::Configure {
            admin: ALICE,
            treasury: BOB,
            prices: PRICES,
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: 0,
            nft_program: AccountId::new([0x55; 32]),
        },
    );
}

#[test]
#[should_panic(expected = "nft_program cannot be the native token program")]
fn nft_program_cannot_be_zero() {
    Chain::default().run(
        vec![meta(settings_address(&PROGRAM), false), meta(PROGRAM, true)],
        Instruction::Configure {
            admin: ALICE,
            treasury: BOB,
            prices: PRICES,
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: 0,
            nft_program: native_token::NATIVE_TOKEN_PROGRAM_ID,
        },
    );
}

#[test]
fn a_name_is_claimed_by_commit_then_reveal() {
    let mut chain = Chain::free();
    chain.commit(&JEF, ALICE, NOW - MIN_COMMIT_AGE_MS);
    chain.reveal(&JEF, ALICE, NOW);
    assert_eq!(
        chain.record(&JEF).map(|r| r.owner),
        Some(owner_tag(&slot(&JEF), &ALICE))
    );
    assert!(chain.data(&committed(&JEF, ALICE)).is_empty());
}

#[test]
#[should_panic(expected = "the commitment is too recent")]
fn a_reveal_waits_for_its_commitment_to_age() {
    let mut chain = Chain::default();
    chain.commit(&JEF, ALICE, NOW);
    chain.reveal(&JEF, ALICE, NOW + MIN_COMMIT_AGE_MS - 1);
}

#[test]
#[should_panic(expected = "the commitment has expired")]
fn an_old_commitment_cannot_be_revealed() {
    let mut chain = Chain::default();
    chain.commit(&JEF, ALICE, NOW);
    chain.reveal(&JEF, ALICE, NOW + MAX_COMMIT_AGE_MS);
}

#[test]
#[should_panic(expected = "no commitment to reveal")]
fn a_reveal_without_a_commitment_is_refused() {
    Chain::default().reveal(&JEF, ALICE, NOW);
}

#[test]
#[should_panic(expected = "no commitment to reveal")]
fn a_seen_reveal_cannot_be_replayed_for_another_account() {
    let mut chain = Chain::default();
    chain.commit(&JEF, ALICE, NOW - MIN_COMMIT_AGE_MS);
    chain.run_exactly(
        on_registration(&JEF, BOB),
        register_at(JEF, Vec::new(), 1, 0, NOW),
    );
}

#[test]
#[should_panic(expected = "this commitment was already made")]
fn a_live_commitment_cannot_be_reset() {
    let mut chain = Chain::default();
    chain.commit(&JEF, ALICE, NOW - MIN_COMMIT_AGE_MS);
    chain.commit(&JEF, ALICE, NOW);
}

#[test]
fn a_public_name_is_claimed_after_the_public_wait() {
    let mut chain = Chain::free();
    chain.commit_public(&JEF, ALICE, NOW - PUBLIC_MIN_COMMIT_AGE_MS);
    chain.reveal(&JEF, ALICE, NOW);
    assert_eq!(
        chain.record(&JEF).map(|r| r.owner),
        Some(owner_tag(&slot(&JEF), &ALICE))
    );
    assert!(chain.data(&committed(&JEF, ALICE)).is_empty());
}

#[test]
#[should_panic(expected = "the commitment is too recent")]
fn a_public_reveal_before_the_public_wait_is_refused() {
    let mut chain = Chain::default();
    chain.commit_public(&JEF, ALICE, NOW);
    chain.reveal(&JEF, ALICE, NOW + PUBLIC_MIN_COMMIT_AGE_MS - 1);
}

#[test]
fn a_public_commit_uses_the_short_window_and_its_reveal_the_long_one() {
    let s = slot(&JEF);
    let promised = commitment(&s, &owner_tag(&s, &ALICE), &SECRET);
    let commit_pub = Instruction::CommitPublic {
        commitment: promised,
        now: NOW,
    };
    let accounts = vec![
        meta(commitment_address(&PROGRAM, &promised), false),
        meta(CAROL, true),
    ];
    let window = plan(&input(accounts, &commit_pub), commit_pub)
        .output()
        .timestamp_validity_window;
    assert_eq!(
        (window.start(), window.end()),
        (Some(NOW), Some(NOW + PUBLIC_TIME_WINDOW_MS))
    );

    let reveal_window = |public: bool, made: u64, now: u64| {
        let receive = ReceiveInput {
            receiver: Actor::new(committed(&JEF, ALICE), PROGRAM),
            from: Some(Actor::new(ALICE, PROGRAM)),
            grants: Default::default(),
            pre_state: to_bytes(&Commitment {
                version: VERSION,
                made,
                public,
            })
            .into(),
            message: Vec::new(),
        };
        handle(&receive, Message::Effect(Effect::Reveal { now }))
            .validity
            .timestamps
    };

    let pub_reveal = NOW + PUBLIC_MIN_COMMIT_AGE_MS;
    let w = reveal_window(true, NOW, pub_reveal);
    assert_eq!(
        (w.start(), w.end()),
        (Some(pub_reveal), Some(pub_reveal + PUBLIC_REVEAL_WINDOW_MS))
    );

    let priv_reveal = NOW + MIN_COMMIT_AGE_MS;
    let w = reveal_window(false, NOW, priv_reveal);
    assert_eq!(
        (w.start(), w.end()),
        (Some(priv_reveal), Some(priv_reveal + TIME_WINDOW_MS))
    );
}

#[test]
#[should_panic(expected = "the commitment is too recent")]
fn a_private_commit_cannot_use_the_public_wait() {
    let mut chain = Chain::default();
    chain.commit(&JEF, BOB, NOW - TIME_WINDOW_MS + 1);
    chain.reveal(&JEF, BOB, NOW);
}

#[test]
fn a_public_attacker_racing_a_pending_private_reveal_still_waits_four_real_minutes() {
    let mut chain = Chain::free();
    chain.commit(&JEF, ALICE, NOW - MIN_COMMIT_AGE_MS);
    let bob_made = NOW - PUBLIC_TIME_WINDOW_MS + 1;
    chain.commit_public(&JEF, BOB, bob_made);

    const REAL_WAIT_MS: u64 = 4 * 60 * 1000;
    assert_eq!(PUBLIC_MIN_COMMIT_AGE_MS - PUBLIC_TIME_WINDOW_MS, REAL_WAIT_MS);
    assert_eq!(MIN_COMMIT_AGE_MS - TIME_WINDOW_MS, 5 * 60 * 1000);

    let mut bob_early = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bob_early.reveal(&JEF, BOB, NOW + REAL_WAIT_MS);
    }))
    .is_err());

    chain.reveal(&JEF, ALICE, NOW);
    assert_eq!(
        chain.record(&JEF).map(|r| r.owner),
        Some(owner_tag(&slot(&JEF), &ALICE))
    );
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        chain.reveal(&JEF, BOB, NOW + REAL_WAIT_MS + 1);
    }))
    .is_err());
}

#[test]
fn the_deployer_configures_a_fresh_registry_and_then_only_its_admin() {
    let mut chain = Chain::default();
    assert_eq!(chain.settings(), None);
    chain.configure(CAROL, ALICE, PRICES);
    let custom = [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12]];
    chain.configure_with_premium(ALICE, ALICE, custom, DEFAULT_PREMIUM_START);
    assert_eq!(
        chain.settings(),
        Some(Settings {
            version: VERSION,
            admin: ALICE,
            treasury: BOB,
            prices: custom,
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: DEFAULT_PREMIUM_START,
            nft_program: NFT_PROGRAM,
        })
    );
}

#[test]
#[should_panic(expected = "signer is not the registry's admin")]
fn someone_else_cannot_configure_a_configured_registry() {
    let mut chain = Chain::default();
    chain.configure(CAROL, ALICE, PRICES);
    chain.configure(CAROL, CAROL, PRICES);
}

#[test]
fn a_fee_is_one_native_transfer_from_the_payer_to_the_treasury() {
    let fee = PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_1Y)];
    let instruction = register_at(JEF, Vec::new(), TERM_1Y, fee, NOW);
    let planned = plan(
        &input(paying(on_registration(&JEF, ALICE), BOB), &instruction),
        instruction,
    );
    let output = planned.output();
    let [call] = output.chained_calls.as_slice() else {
        panic!("expected one transfer");
    };
    assert!(call.to == Actor::native_balance(ALICE));
    assert!(call.grants.contains(&Actor::native_balance(ALICE)));
    assert_eq!(
        call.message,
        borsh::to_vec(&native_token::Message::Transfer {
            to: BOB,
            amount: fee
        })
        .expect("the transfer serializes")
    );
    let window = output.timestamp_validity_window;
    assert!(window.is_valid_for(NOW) && !window.is_valid_for(NOW - 1));
}

#[test]
fn deposit_mode_and_shortlist_and_claims_keep_working_with_nft_lockstep() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.assert_nft_lockstep(&slot(&JEF));
    let t1 = chain.record(&JEF).expect("reg").nft_token_id;

    // Deposit transfer keeps deposit and syncs NFT.
    let s = slot(&JEF);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &BOB),
            now: NOW,
        },
    );
    chain.assert_nft_lockstep(&s);
    assert_eq!(chain.record(&JEF).expect("rec").nft_token_id, t1);

    // Release refunds deposit and burns NFT.
    let call = only_call(
        on_release(&JEF, BOB, DEPOSITS[0]),
        Instruction::Release {
            id: s,
            refund: DEPOSITS[0],
        },
    );
    assert_eq!(call.to, Actor::native_balance(deposit_address(&PROGRAM, &s)));
    assert!(call.pda_seeds.iter().eq([&seed(DEPOSIT_SEED_DOMAIN, &s)]));

    chain.run(
        on_release(&JEF, BOB, DEPOSITS[0]),
        Instruction::Release {
            id: s,
            refund: DEPOSITS[0],
        },
    );
    assert!(chain.record(&JEF).is_none());
    assert!(chain.nft(&t1).is_none(), "release must burn NFT");

    // Locked names remain admin-only.
    let mut non_admin = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        non_admin.register_with_deposit(&LOCKED_NAME, ALICE, DEPOSITS[0], NOW);
    }))
    .is_err());
    chain.register_with_deposit(&LOCKED_NAME, CAROL, 0, NOW);
    chain.assert_nft_lockstep(&slot(&LOCKED_NAME));

    // Legacy claim overwrites an unclaimed registration, burns old NFT, mints permanent NFT.
    let mut claim_chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE), (ADA, BOB)]);
    claim_chain.open_claims(&leaves, NOW + YEAR);
    claim_chain.register_with_deposit(&JEF, BOB, DEPOSITS[0], NOW);
    let bob_token = claim_chain.record(&JEF).expect("bob reg").nft_token_id;
    claim_chain.assert_nft_lockstep(&s);

    claim_chain.claim(&JEF, ALICE, &leaves, 0, b"claimed");
    let claimed_rec = claim_chain.record(&JEF).expect("claimed");
    assert_eq!(claimed_rec.owner, owner_tag(&s, &ALICE));
    assert_eq!(claimed_rec.expires, u64::MAX);
    assert!(claimed_rec.claimed);
    assert_ne!(claimed_rec.nft_token_id, bob_token);
    assert!(
        claim_chain.nft(&bob_token).is_none(),
        "claim overwrite must burn old NFT"
    );
    claim_chain.assert_nft_lockstep(&s);
}

#[test]
#[should_panic(expected = "the length proof does not hold")]
fn a_short_name_cannot_pass_as_a_normal_one() {
    let around_ada = length_of(&ADA);
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.run(
        with_deposit_account(&THREE_NAME, ALICE),
        deposit_registration_with(THREE_NAME, DEPOSITS[0], around_ada),
    );
}

#[test]
#[should_panic(expected = "only this program may send an effect")]
fn outsiders_cannot_send_effects() {
    let receiver = Actor::new(record_address(&PROGRAM, &JEF), PROGRAM);
    let receive = ReceiveInput {
        receiver,
        from: None,
        grants: BTreeSet::from([receiver]),
        pre_state: Default::default(),
        message: Vec::new(),
    };
    let _ = handle(
        &receive,
        Message::Effect(Effect::Remove {
            id: JEF,
            signer: owner_tag(&JEF, &ALICE),
        }),
    );
}

// ── NFT Lockstep (Path A & Path B, lapse, re-reg, ShieldDeed) ──────────

#[test]
fn nft_lockstep_holds_across_full_lifecycle_including_both_transfer_paths() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);

    // 1. Register -> mints T1
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, b"alice".to_vec(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    let t1 = chain.record(&JEF).expect("reg").nft_token_id;
    chain.assert_nft_lockstep(&s);
    assert_eq!(chain.nft(&t1).expect("nft").content, DEFAULT_DEED_CONTENT);

    // 2. Path A: Registry Transfer (ALICE -> CAROL), 0 protocol fee, keeps T1
    chain.transfers.clear();
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &CAROL),
            now: NOW + 1,
        },
    );
    assert!(chain.transfers.is_empty(), "plain transfer is free");
    assert_eq!(chain.record(&JEF).expect("rec").nft_token_id, t1);
    assert_eq!(chain.record(&JEF).expect("rec").owner, owner_tag(&s, &CAROL));
    chain.assert_nft_lockstep(&s);

    // 3. Carol sets profile, page, site directory, and listing; then Path B: NFT-initiated transfer (CAROL -> DAVE)
    chain.run(
        on_record(&JEF, CAROL),
        Instruction::SetRecord {
            id: s,
            sealed: b"carol site".to_vec(),
            site_dir: SiteDirOp::Upsert {
                name: "jefname".into(),
                title: "Carol".into(),
                page: 0,
                now: NOW + 2,
            },
        },
    );
    chain.run(
        on_record_and_page(&JEF, CAROL),
        Instruction::SetPage {
            id: s,
            sealed: b"carol page".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    chain.run(
        vec![meta(CAROL, true)],
        Instruction::List {
            id: s,
            price: 5_000_000,
            pay_to: CAROL,
            expires_at: None,
            now: NOW + 3,
            display_name: Some("jefname".into()),
        },
    );
    assert!(chain.market_bucket(bucket_of(&s)).is_some());
    assert!(chain.site_bucket(bucket_of(&s), 0).is_some());

    let gen_before_hook = chain.record(&JEF).expect("rec").generation;
    chain.transfers.clear();
    chain.nft_transfer(t1, CAROL, owner_tag(&s, &DAVE), NOW + 4);
    assert!(chain.transfers.is_empty(), "NFT-side plain transfer is free");
    let after_hook = chain.record(&JEF).expect("rec");
    assert_eq!(after_hook.owner, owner_tag(&s, &DAVE));
    assert_eq!(after_hook.nft_token_id, t1);
    assert!(after_hook.sealed.is_empty(), "profile cleared on NFT transfer");
    assert!(after_hook.listing.is_none(), "listing dies on NFT transfer");
    assert!(after_hook.site_listed.is_none(), "site listing dies on NFT transfer");
    assert_ne!(after_hook.generation, gen_before_hook, "generation advances");
    assert_eq!(chain.page(&JEF), None, "page cleared on NFT transfer");
    assert_eq!(chain.market_bucket(bucket_of(&s)), None, "market bucket cleared");
    assert_eq!(chain.site_bucket(bucket_of(&s), 0), None, "site bucket cleared");
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 0);
    chain.assert_nft_lockstep(&s);

    // 4. Lapsed in grace: neither Registry Transfer nor NFT Transfer succeeds
    let in_grace = NOW + YEAR;
    let mut reg_in_grace = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        reg_in_grace.run(
            on_record_and_page(&JEF, DAVE),
            Instruction::Transfer {
                id: s,
                new_owner: owner_tag(&s, &ALICE),
                now: in_grace,
            },
        );
    }))
    .is_err());
    let mut nft_in_grace = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        nft_in_grace.nft_transfer(t1, DAVE, owner_tag(&s, &ALICE), in_grace);
    }))
    .is_err());

    // 5. Past grace: someone else re-registers -> burns T1 and mints T2 atomically!
    let past_grace = NOW + YEAR + GRACE_MS + PREMIUM_DURATION_MS;
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(
            JEF,
            b"reborn".to_vec(),
            TERM_1Y,
            row[usize::from(TERM_1Y)],
            past_grace,
        ),
    );
    let t2 = chain.record(&JEF).expect("re-reg").nft_token_id;
    assert_ne!(t1, t2);
    assert!(chain.nft(&t1).is_none(), "old lapsed token must be burned");
    chain.assert_nft_lockstep(&s);
}

#[test]
#[should_panic(expected = "transfer hook must come from the configured nft program")]
fn spoofed_nft_transfer_hook_from_wrong_program_is_refused() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    let t1 = chain.record(&JEF).expect("reg").nft_token_id;
    let fake_program = AccountId::new([0x77; 32]);
    let hook = SyncMessage::new(
        Actor::new(record_address(&PROGRAM, &s), PROGRAM),
        &Message::NftTransferHook {
            id: s,
            token_id: t1,
            expected_old_owner: owner_tag(&s, &ALICE),
            new_owner: owner_tag(&s, &CAROL),
            now: NOW,
        },
    );
    chain.dispatch_messages(
        Actor::new(nft_token_address(&fake_program, &t1), fake_program),
        vec![hook],
    );
}

#[test]
#[should_panic(expected = "transfer hook must come from the token's pda")]
fn spoofed_nft_transfer_hook_from_wrong_token_pda_is_refused() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    let t1 = chain.record(&JEF).expect("reg").nft_token_id;
    let hook = SyncMessage::new(
        Actor::new(record_address(&PROGRAM, &s), PROGRAM),
        &Message::NftTransferHook {
            id: s,
            token_id: t1,
            expected_old_owner: owner_tag(&s, &ALICE),
            new_owner: owner_tag(&s, &CAROL),
            now: NOW,
        },
    );
    chain.dispatch_messages(
        Actor::new(nft_token_address(&NFT_PROGRAM, &[0xFF; 32]), NFT_PROGRAM),
        vec![hook],
    );
}

#[test]
fn shield_unshield_and_refresh_shielded_deed_enforce_lockstep_and_blocks() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    let t1 = chain.record(&JEF).expect("reg").nft_token_id;

    // Shield deed into private PDA
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::ShieldDeed {
            id: s,
            deed_account: DEED_PDA,
            now: NOW,
        },
    );
    assert!(chain.record(&JEF).expect("rec").nft_shielded);
    assert_eq!(
        chain.nft_deeds.get(&DEED_PDA),
        Some(&MockPrivateDeed {
            token_id: t1,
            expires: NOW + YEAR
        })
    );
    chain.assert_nft_lockstep(&s);

    // While shielded: Transfer, List, and Release are all refused!
    let mut try_transfer = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        try_transfer.run(
            on_record_and_page(&JEF, ALICE),
            Instruction::Transfer {
                id: s,
                new_owner: owner_tag(&s, &CAROL),
                now: NOW,
            },
        );
    }))
    .is_err());

    let mut try_list = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        try_list.run(
            vec![meta(ALICE, true)],
            Instruction::List {
                id: s,
                price: 1_000_000,
                pay_to: CAROL,
                expires_at: None,
                now: NOW,
                display_name: None,
            },
        );
    }))
    .is_err());

    let mut try_release = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        try_release.run(
            on_record_and_page(&JEF, ALICE),
            Instruction::Release { id: s, refund: 0 },
        );
    }))
    .is_err());

    // Renewing while shielded works publicly; RefreshShieldedDeed updates the private deed's expires.
    chain.run(
        paying(on_renewal(&JEF, CAROL), BOB),
        Instruction::Renew {
            id: s,
            term: TERM_1Y,
            fee: row[usize::from(TERM_1Y)],
            treasury: None,
            now: NOW + 1,
        },
    );
    chain.assert_nft_lockstep(&s);
    assert_eq!(chain.nft_deeds.get(&DEED_PDA).expect("deed").expires, NOW + YEAR);

    chain.run(
        vec![meta(ALICE, true)],
        Instruction::RefreshShieldedDeed { id: s },
    );
    assert_eq!(
        chain.nft_deeds.get(&DEED_PDA).expect("deed").expires,
        NOW + 2 * YEAR
    );

    // Unshield unlocks Transfer & Release
    chain.run(vec![meta(ALICE, true)], Instruction::UnshieldDeed { id: s });
    assert!(!chain.record(&JEF).expect("rec").nft_shielded);
    assert!(chain.nft_deeds.get(&DEED_PDA).is_none());
    chain.assert_nft_lockstep(&s);

    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &CAROL),
            now: NOW + 2,
        },
    );
    chain.assert_nft_lockstep(&s);
}

#[test]
#[should_panic(expected = "cannot shield an unclaimed name while claims are open")]
fn cannot_shield_unclaimed_name_while_claims_period_is_open() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE)]);
    chain.open_claims(&leaves, NOW + YEAR);
    chain.register_with_deposit(&JEF, BOB, DEPOSITS[0], NOW);
    chain.run(
        vec![meta(BOB, true)],
        Instruction::ShieldDeed {
            id: slot(&JEF),
            deed_account: DEED_PDA,
            now: NOW,
        },
    );
}

// ── Atomic Secondary Sale: List / Cancel / Buy / Fee Split ──────────────

#[test]
fn sale_split_is_exact_2_5_percent_ceil_and_overflow_free() {
    assert_eq!(sale_split(40), (39, 1));
    assert_eq!(sale_split(41), (39, 2));
    assert_eq!(sale_split(79), (77, 2));
    assert_eq!(sale_split(80), (78, 2));
    assert_eq!(sale_split(10_000_000), (9_750_000, 250_000));
    for price in [40u128, 41, 99, 100, 1_000, 12_345_678, u128::MAX - 1, u128::MAX] {
        let (seller, fee) = sale_split(price);
        assert_eq!(seller + fee, price, "exact sum for {price}");
        assert!(fee >= 1, "fee >= 1 for {price}");
        assert!(seller >= 39, "seller >= 39 for {price}");
    }
}

#[test]
fn atomic_list_and_buy_splits_fee_exactly_and_transfers_name_and_nft() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);

    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, b"alice".to_vec(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: s,
            sealed: b"alice page".to_vec(),
            site_dir: SiteDirOp::Upsert {
                name: "jefsite".into(),
                title: "Jef".into(),
                page: 0,
                now: NOW,
            },
        },
    );
    let t1 = chain.record(&JEF).expect("reg").nft_token_id;
    let gen1 = chain.record(&JEF).expect("reg").generation;

    // Alice lists for 10,000,000 paid to DAVE (a fresh public receiving account), with display_name
    let price = 10_000_000u128;
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price,
            pay_to: DAVE,
            expires_at: Some(NOW + DAY_MS),
            now: NOW,
            display_name: Some("jefsite".into()),
        },
    );
    let rec = chain.record(&JEF).expect("listed");
    assert_eq!(
        rec.listing,
        Some(Listing {
            price,
            pay_to: DAVE,
            expires_at: Some(NOW + DAY_MS),
            nonce: 1,
            in_market: true,
        })
    );
    let mb = chain.market_bucket(bucket_of(&s)).expect("market bucket");
    assert_eq!(mb.entries.len(), 1);
    assert_eq!(mb.entries[0].display_name.as_deref(), Some("jefsite"));

    // Carol buys atomically -> 9,750,000 to DAVE + 250,000 to BOB (treasury)
    chain.transfers.clear();
    chain.run(
        vec![native(CAROL)],
        Instruction::Buy {
            id: s,
            price,
            pay_to: DAVE,
            treasury: BOB,
            expected_nonce: 1,
            now: NOW + 100,
        },
    );
    assert_eq!(
        chain.transfers,
        vec![(CAROL, DAVE, 9_750_000), (CAROL, BOB, 250_000)]
    );
    let bought = chain.record(&JEF).expect("bought");
    assert_eq!(bought.owner, owner_tag(&s, &CAROL));
    assert_eq!(bought.nft_token_id, t1, "token_id stays fixed across Buy");
    assert!(bought.sealed.is_empty(), "profile cleared on Buy");
    assert!(bought.listing.is_none(), "listing cleared on Buy");
    assert!(bought.site_listed.is_none(), "site directory cleared on Buy");
    assert_ne!(bought.generation, gen1, "generation advances on Buy");
    assert_eq!(chain.page(&JEF), None, "page cleared on Buy");
    assert_eq!(chain.market_bucket(bucket_of(&s)), None, "market bucket cleared");
    assert_eq!(chain.site_bucket(bucket_of(&s), 0), None, "site bucket cleared");
    chain.assert_nft_lockstep(&s);
}

#[test]
fn buy_when_pay_to_equals_treasury_emits_single_transfer_of_full_price() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    // Seller sets pay_to = BOB (same as settings.treasury), OTC (display_name: None)
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price: 10_000_000,
            pay_to: BOB,
            expires_at: None,
            now: NOW,
            display_name: None,
        },
    );
    // OTC listing touches no market bucket
    assert_eq!(chain.market_bucket(bucket_of(&s)), None);

    chain.transfers.clear();
    chain.run(
        vec![native(CAROL)],
        Instruction::Buy {
            id: s,
            price: 10_000_000,
            pay_to: BOB,
            treasury: BOB,
            expected_nonce: 1,
            now: NOW + 1,
        },
    );
    assert_eq!(chain.transfers, vec![(CAROL, BOB, 10_000_000)]);
    chain.assert_nft_lockstep(&s);
}

#[test]
fn listing_front_running_expiry_transfer_release_and_grace_renewal_rules_hold() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );

    // List at 1M (nonce 1), then relist at 2M (nonce 2) -> stale Buy with nonce 1 or old price fails
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price: 1_000_000,
            pay_to: DAVE,
            expires_at: Some(NOW + DAY_MS),
            now: NOW,
            display_name: Some("jefname".into()),
        },
    );
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price: 2_000_000,
            pay_to: DAVE,
            expires_at: Some(NOW + DAY_MS),
            now: NOW + 1,
            display_name: Some("jefname".into()),
        },
    );
    assert_eq!(chain.record(&JEF).expect("rec").listing_nonce, 2);

    let mut stale_nonce = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        stale_nonce.run(
            vec![native(CAROL)],
            Instruction::Buy {
                id: s,
                price: 2_000_000,
                pay_to: DAVE,
                treasury: BOB,
                expected_nonce: 1,
                now: NOW + 2,
            },
        );
    }))
    .is_err());

    // Self-buy is refused
    let mut self_buy = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        self_buy.run(
            vec![native(ALICE)],
            Instruction::Buy {
                id: s,
                price: 2_000_000,
                pay_to: DAVE,
                treasury: BOB,
                expected_nonce: 2,
                now: NOW + 2,
            },
        );
    }))
    .is_err());

    // Wrong treasury is refused
    let mut bad_treasury = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bad_treasury.run(
            vec![native(CAROL)],
            Instruction::Buy {
                id: s,
                price: 2_000_000,
                pay_to: DAVE,
                treasury: CAROL,
                expected_nonce: 2,
                now: NOW + 2,
            },
        );
    }))
    .is_err());

    // Listing expiry blocks Buy at `now >= expires_at`
    let mut after_list_exp = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        after_list_exp.run(
            vec![native(CAROL)],
            Instruction::Buy {
                id: s,
                price: 2_000_000,
                pay_to: DAVE,
                treasury: BOB,
                expected_nonce: 2,
                now: NOW + DAY_MS,
            },
        );
    }))
    .is_err());

    // Re-listing as unlisted OTC removes previous MarketBucket entry
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price: 2_000_000,
            pay_to: DAVE,
            expires_at: None,
            now: NOW + 2,
            display_name: None,
        },
    );
    assert_eq!(chain.market_bucket(bucket_of(&s)), None);

    // Re-list publicly, then check Transfer kills listing
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price: 2_000_000,
            pay_to: DAVE,
            expires_at: None,
            now: NOW + 3,
            display_name: Some("jefname".into()),
        },
    );
    let mut after_transfer = chain.clone();
    after_transfer.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: s,
            new_owner: owner_tag(&s, &CAROL),
            now: NOW + 4,
        },
    );
    assert!(after_transfer.record(&JEF).expect("rec").listing.is_none());
    assert_eq!(after_transfer.market_bucket(bucket_of(&s)), None);
    // If Carol re-lists at the same price/pay_to, nonce increments past Alice's nonce (4 -> 5)
    after_transfer.run(
        vec![meta(CAROL, true)],
        Instruction::List {
            id: s,
            price: 2_000_000,
            pay_to: DAVE,
            expires_at: None,
            now: NOW + 5,
            display_name: None,
        },
    );
    assert_eq!(after_transfer.record(&JEF).expect("rec").listing_nonce, 5);

    // Release kills listing & removes from MarketBucket & burns NFT
    let mut after_release = chain.clone();
    let t1 = after_release.record(&JEF).expect("rec").nft_token_id;
    after_release.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Release { id: s, refund: 0 },
    );
    assert!(after_release.record(&JEF).is_none());
    assert_eq!(after_release.market_bucket(bucket_of(&s)), None);
    assert!(after_release.nft(&t1).is_none());

    // Name entering grace kills Buy; renewing during grace clears dead listing (never resurrects!)
    let mut in_grace_buy = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        in_grace_buy.run(
            vec![native(CAROL)],
            Instruction::Buy {
                id: s,
                price: 2_000_000,
                pay_to: DAVE,
                treasury: BOB,
                expected_nonce: 4,
                now: NOW + YEAR,
            },
        );
    }))
    .is_err());

    let mut grace_renew = chain.clone();
    grace_renew.run(
        paying(on_renewal(&JEF, ALICE), BOB),
        Instruction::Renew {
            id: s,
            term: TERM_1Y,
            fee: row[usize::from(TERM_1Y)],
            treasury: None,
            now: NOW + YEAR + 100,
        },
    );
    assert!(
        grace_renew.record(&JEF).expect("renewed").listing.is_none(),
        "dead listing must not resurrect on grace renewal"
    );
    assert_eq!(grace_renew.market_bucket(bucket_of(&s)), None);

    // Explicit Cancel works (even during grace) and removes from MarketBucket
    chain.run(vec![meta(ALICE, true)], Instruction::Cancel { id: s });
    assert!(chain.record(&JEF).expect("rec").listing.is_none());
    assert_eq!(chain.market_bucket(bucket_of(&s)), None);
}

// ── 21-Day Falling Re-Release Premium & SetPremium ──────────────────────

#[test]
fn rerelease_premium_halves_daily_over_21_days_and_reaches_zero_smoothly() {
    let start = DEFAULT_PREMIUM_START; // 4_000_000_000
    assert_eq!(rerelease_premium(0, 0), 0);
    assert_eq!(rerelease_premium(start, 0), 4_000_000_000);
    assert_eq!(rerelease_premium(start, DAY_MS / 2), 3_000_000_000);
    assert_eq!(rerelease_premium(start, DAY_MS), 2_000_000_000);
    assert_eq!(rerelease_premium(start, 2 * DAY_MS), 1_000_000_000);
    assert_eq!(rerelease_premium(start, 3 * DAY_MS), 500_000_000);
    assert_eq!(rerelease_premium(start, 7 * DAY_MS), 31_250_000);
    assert_eq!(rerelease_premium(start, 20 * DAY_MS), 3_814);
    assert_eq!(rerelease_premium(start, PREMIUM_DURATION_MS - 1), 1);
    assert_eq!(rerelease_premium(start, PREMIUM_DURATION_MS), 0);
    assert_eq!(rerelease_premium(start, PREMIUM_DURATION_MS + DAY_MS), 0);

    // Monotonically non-increasing across day boundaries and intra-day points
    let mut prev = u128::MAX;
    for step in 0..=(21 * 4) {
        let p = rerelease_premium(start, step * (DAY_MS / 4));
        assert!(p <= prev);
        prev = p;
    }
    // Overflow-free even at u128::MAX
    assert_eq!(rerelease_premium(u128::MAX, 0), u128::MAX);
    assert!(rerelease_premium(u128::MAX, DAY_MS / 2) < u128::MAX);
    assert_eq!(rerelease_premium(u128::MAX, PREMIUM_DURATION_MS), 0);
}

#[test]
fn rerelease_premium_applies_only_to_lapsed_names_and_is_admin_adjustable() {
    let mut chain = Chain::default();
    chain.configure_with_premium(PROGRAM, ALICE, PRICES, DEFAULT_PREMIUM_START);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let base_1y = row[usize::from(TERM_1Y)];

    // Fresh name pays base price only (no premium)
    chain.run(
        paying(on_registration(&JEF, CAROL), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, base_1y, NOW),
    );

    // Voluntarily released name pays base price only (no premium)
    chain.run(
        on_record_and_page(&JEF, CAROL),
        Instruction::Release {
            id: slot(&JEF),
            refund: 0,
        },
    );
    chain.run(
        paying(on_registration(&JEF, CAROL), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, base_1y, NOW + 100),
    );

    // Let it lapse past 30-day grace: day 0 of premium window requires base + 4,000,000,000
    let grace_end = NOW + 100 + YEAR + GRACE_MS;
    let mut underpay = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        underpay.run(
            paying(on_registration(&JEF, DAVE), BOB),
            register_at(JEF, Vec::new(), TERM_1Y, base_1y + DEFAULT_PREMIUM_START - 1, grace_end),
        );
    }))
    .is_err());

    // Day 1 (elapsed = 1 day): exact premium = 2,000,000,000 -> succeeds and pays 100% to treasury BOB
    let day1 = grace_end + DAY_MS;
    let owed_day1 = base_1y + rerelease_premium(DEFAULT_PREMIUM_START, DAY_MS);
    let mut buy_day1 = chain.clone();
    buy_day1.transfers.clear();
    buy_day1.run(
        paying(on_registration(&JEF, DAVE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, owed_day1, day1),
    );
    assert_eq!(buy_day1.transfers, vec![(DAVE, BOB, owed_day1)]);
    buy_day1.assert_nft_lockstep(&slot(&JEF));

    // Admin adjusts premium_start via SetPremium; non-admin is refused
    let mut non_admin = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        non_admin.run(
            vec![meta(settings_address(&PROGRAM), false), meta(CAROL, true)],
            Instruction::SetPremium { premium_start: 0 },
        );
    }))
    .is_err());

    // Admin lowers premium_start mid-proof -> a slightly higher pre-computed fee still succeeds (`fee >= owed`)
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(ALICE, true)],
        Instruction::SetPremium {
            premium_start: 1_000_000,
        },
    );
    assert_eq!(chain.settings().expect("settings").premium_start, 1_000_000);
    chain.run(
        paying(on_registration(&JEF, DAVE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, base_1y + 1_000_000, day1),
    );
    assert_eq!(
        chain.record(&JEF).expect("reg").owner,
        owner_tag(&slot(&JEF), &DAVE)
    );
}

// ── Sites Directory (`SiteBucket` & `SiteDirHeader`, Option A) ──────────

#[test]
fn site_directory_upsert_update_opt_out_renew_and_lifecycle_cleanup() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    let b = bucket_of(&s);

    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );

    // First publish with discovery ON (SetRecord + Upsert)
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: s,
            sealed: b"cid=abc".to_vec(),
            site_dir: SiteDirOp::Upsert {
                name: "jefname".into(),
                title: "Jef's Site".into(),
                page: 0,
                now: NOW + 10,
            },
        },
    );
    assert_eq!(chain.record(&JEF).expect("rec").site_listed, Some(0));
    let sb = chain.site_bucket(b, 0).expect("site bucket");
    assert_eq!(sb.entries.len(), 1);
    assert_eq!(sb.entries[0].name, "jefname");
    assert_eq!(sb.entries[0].title, "Jef's Site");
    assert_eq!(sb.entries[0].name_expires, NOW + YEAR);
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 1);

    // Routine content edit with SiteDirOp::Keep does NOT touch SiteBucket
    let planned_keep = plan(
        &input(
            on_record(&JEF, ALICE),
            &Instruction::SetRecord {
                id: s,
                sealed: b"cid=def".to_vec(),
                site_dir: SiteDirOp::Keep,
            },
        ),
        Instruction::SetRecord {
            id: s,
            sealed: b"cid=def".to_vec(),
            site_dir: SiteDirOp::Keep,
        },
    );
    assert_eq!(planned_keep.output().effects.len(), 1);

    // Updating title in place keeps total_listed == 1
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: s,
            sealed: b"cid=def".to_vec(),
            site_dir: SiteDirOp::Upsert {
                name: "jefname".into(),
                title: "New Title".into(),
                page: 0,
                now: NOW + 20,
            },
        },
    );
    assert_eq!(chain.site_bucket(b, 0).expect("sb").entries[0].title, "New Title");
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 1);

    // Renew refreshes SiteEntry.name_expires!
    chain.run(
        paying(on_renewal(&JEF, ALICE), BOB),
        Instruction::Renew {
            id: s,
            term: TERM_1Y,
            fee: row[usize::from(TERM_1Y)],
            treasury: None,
            now: NOW + 30,
        },
    );
    assert_eq!(
        chain.site_bucket(b, 0).expect("sb").entries[0].name_expires,
        NOW + 2 * YEAR
    );

    // Opt-out via SetRecord(Remove) removes from SiteBucket and decrements total_listed
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: s,
            sealed: b"discover=off".to_vec(),
            site_dir: SiteDirOp::Remove,
        },
    );
    assert_eq!(chain.record(&JEF).expect("rec").site_listed, None);
    assert_eq!(chain.site_bucket(b, 0), None);
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 0);

    // Removing again when already unlisted is a safe no-op
    chain.run(
        on_record(&JEF, ALICE),
        Instruction::SetRecord {
            id: s,
            sealed: b"discover=off".to_vec(),
            site_dir: SiteDirOp::Remove,
        },
    );
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 0);

    // Re-list via SetPage, then verify Release cleans up SiteBucket atomically
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::SetPage {
            id: s,
            sealed: b"<html>hi</html>".to_vec(),
            site_dir: SiteDirOp::Upsert {
                name: "jefname".into(),
                title: "".into(),
                page: 0,
                now: NOW + 40,
            },
        },
    );
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 1);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Release { id: s, refund: 0 },
    );
    assert_eq!(chain.site_bucket(b, 0), None);
    assert_eq!(chain.site_dir_header().expect("hdr").total_listed, 0);
}

#[test]
fn site_directory_paginates_at_32_entries_blocks_page_griefing_and_prunes_past_grace() {
    let mut chain = Chain::free();
    let target_bucket = 5u8;

    // Collect 33 distinct base IDs whose slot_id lands in `target_bucket`.
    let mut base_ids = Vec::new();
    let mut counter: u32 = 1;
    while base_ids.len() < MAX_SITE_BUCKET_ENTRIES + 1 {
        let mut raw = [0u8; 32];
        raw[..4].copy_from_slice(&counter.to_le_bytes());
        raw[31] = 0x77;
        let s = slot(&raw);
        if bucket_of(&s) == target_bucket {
            base_ids.push(raw);
        }
        counter += 1;
    }

    // Register first 32 names (one with 30-day term, others 1-year) and list all 32 on page 0.
    for (idx, base) in base_ids[..MAX_SITE_BUCKET_ENTRIES].iter().enumerate() {
        let term = if idx == 0 { TERM_30D } else { TERM_1Y };
        chain.run(
            on_registration(base, ALICE),
            register_at(*base, Vec::new(), term, 0, NOW),
        );
        chain.run(
            on_record(base, ALICE),
            Instruction::SetRecord {
                id: slot(base),
                sealed: Vec::new(),
                site_dir: SiteDirOp::Upsert {
                    name: format!("site{idx}name"),
                    title: format!("Site {idx}"),
                    page: 0,
                    now: NOW + idx as u64,
                },
            },
        );
    }

    let hdr = chain.site_dir_header().expect("header");
    assert_eq!(hdr.total_listed, MAX_SITE_BUCKET_ENTRIES as u32);
    assert_eq!(
        hdr.active_page[usize::from(target_bucket)],
        1,
        "page 0 full at 32 -> active_page advances to 1"
    );
    assert_eq!(
        chain
            .site_bucket(target_bucket, 0)
            .expect("page 0")
            .entries
            .len(),
        MAX_SITE_BUCKET_ENTRIES
    );

    // 33rd name: trying page 0 fails (full), trying page 2 fails (exceeds active_page=1),
    // page 1 succeeds!
    let extra = base_ids[MAX_SITE_BUCKET_ENTRIES];
    chain.run(
        on_registration(&extra, ALICE),
        register_at(extra, Vec::new(), TERM_1Y, 0, NOW),
    );
    let mut try_page0 = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        try_page0.run(
            on_record(&extra, ALICE),
            Instruction::SetRecord {
                id: slot(&extra),
                sealed: Vec::new(),
                site_dir: SiteDirOp::Upsert {
                    name: "extrasite".into(),
                    title: "".into(),
                    page: 0,
                    now: NOW + 100,
                },
            },
        );
    }))
    .is_err());

    let mut try_page2 = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        try_page2.run(
            on_record(&extra, ALICE),
            Instruction::SetRecord {
                id: slot(&extra),
                sealed: Vec::new(),
                site_dir: SiteDirOp::Upsert {
                    name: "extrasite".into(),
                    title: "".into(),
                    page: 2,
                    now: NOW + 100,
                },
            },
        );
    }))
    .is_err());

    // After site0's 30d term + 30d grace lapses, inserting `extra` onto page 0 lazily prunes site0!
    let after_site0_grace = NOW + MONTH + GRACE_MS;
    let mut pruned_page0 = chain.clone();
    pruned_page0.run(
        on_record(&extra, ALICE),
        Instruction::SetRecord {
            id: slot(&extra),
            sealed: Vec::new(),
            site_dir: SiteDirOp::Upsert {
                name: "extrasite".into(),
                title: "Reused slot".into(),
                page: 0,
                now: after_site0_grace,
            },
        },
    );
    assert_eq!(
        pruned_page0
            .site_bucket(target_bucket, 0)
            .expect("page 0")
            .entries
            .len(),
        MAX_SITE_BUCKET_ENTRIES
    );
    assert_eq!(
        pruned_page0.site_dir_header().expect("hdr").total_listed,
        MAX_SITE_BUCKET_ENTRIES as u32
    );

    // Or inserting `extra` onto page 1 succeeds immediately while all 32 on page 0 are live!
    chain.run(
        on_record(&extra, ALICE),
        Instruction::SetRecord {
            id: slot(&extra),
            sealed: Vec::new(),
            site_dir: SiteDirOp::Upsert {
                name: "extrasite".into(),
                title: "On page 1".into(),
                page: 1,
                now: NOW + 100,
            },
        },
    );
    assert_eq!(
        chain
            .site_bucket(target_bucket, 1)
            .expect("page 1")
            .entries
            .len(),
        1
    );
    assert_eq!(
        chain.site_dir_header().expect("hdr").total_listed,
        (MAX_SITE_BUCKET_ENTRIES + 1) as u32
    );
}

#[test]
fn site_title_and_name_validation_rejects_control_chars_and_subnames() {
    assert!(validate_site_title("").is_ok());
    assert!(validate_site_title(&"a".repeat(MAX_SITE_TITLE_BYTES)).is_ok());
    assert!(validate_site_title(&"a".repeat(MAX_SITE_TITLE_BYTES + 1)).is_err());
    assert!(validate_site_title("bad\ntitle").is_err());
    assert!(validate_site_title("bad\x00title").is_err());
    assert!(validate_site_title("bad\x7ftitle").is_err());

    // Top-level only: dotted subname is refused in SiteDirOp::Upsert
    let mut chain = Chain::free();
    chain.register(&JEF, ALICE, b"");
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        chain.run(
            on_record(&JEF, ALICE),
            Instruction::SetRecord {
                id: slot(&JEF),
                sealed: Vec::new(),
                site_dir: SiteDirOp::Upsert {
                    name: "blog.alice".into(),
                    title: "".into(),
                    page: 0,
                    now: NOW,
                },
            },
        );
    }))
    .is_err());
}

// ── Subname tests (no subname NFTs, parent sales, follow rules) ─────────

#[test]
fn subnames_create_revoke_follow_rules_and_parent_sales_emit_no_nft() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let parent = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, b"parent".to_vec(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    assert_eq!(chain.nft_tokens.len(), 1, "only top-level name gets an NFT");

    // Create revocable & permanent subnames -> still only 1 NFT (no subname NFTs!)
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::CreateSubname {
            parent_id: parent,
            sub_id: BLOG_SUB,
            owner: owner_tag(&BLOG_SUB, &BOB),
            revocable: true,
            sealed: b"bob's blog".to_vec(),
            now: NOW,
        },
    );
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::CreateSubname {
            parent_id: parent,
            sub_id: SHOP_SUB,
            owner: owner_tag(&SHOP_SUB, &CAROL),
            revocable: false,
            sealed: b"carol's shop".to_vec(),
            now: NOW,
        },
    );
    assert_eq!(chain.nft_tokens.len(), 1, "subnames never mint NFTs");

    // Parent transfer detaches revocable subname while permanent stays; clears subname_sale.
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetSubnameSale {
            id: parent,
            sale: Some(SubnameSale {
                price: 500_000,
                payout: ALICE,
            }),
        },
    );
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer {
            id: parent,
            new_owner: owner_tag(&parent, &DAVE),
            now: NOW + 1,
        },
    );
    assert_eq!(chain.record(&JEF).expect("parent").subname_sale, None);
    chain.assert_nft_lockstep(&parent);

    // Bob's revocable subname is detached
    let mut bob_try = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bob_try.run(
            vec![meta(BOB, true)],
            Instruction::SetSubnameRecord {
                parent_id: parent,
                sub_id: BLOG_SUB,
                sealed: b"still mine".to_vec(),
                now: Some(NOW + 2),
            },
        );
    }))
    .is_err());

    // Carol's permanent subname still works with now: None
    chain.run(
        vec![meta(CAROL, true)],
        Instruction::SetSubnameRecord {
            parent_id: parent,
            sub_id: SHOP_SUB,
            sealed: b"carol updated".to_vec(),
            now: None,
        },
    );
    assert_eq!(
        chain.subname(&parent, &SHOP_SUB).expect("perm").sealed,
        b"carol updated"
    );

    // Dave enables parent subname sales; Bob buys a permanent subname via commit-reveal (no NFT)
    chain.run(
        vec![meta(DAVE, true)],
        Instruction::SetSubnameSale {
            id: parent,
            sale: Some(SubnameSale {
                price: 500_000,
                payout: CAROL,
            }),
        },
    );
    chain.commit_subname(&parent, &BLOG_SUB, BOB, NOW + 3, true);
    chain.transfers.clear();
    chain.run_exactly(
        vec![native(BOB)],
        Instruction::BuySubname {
            parent_id: parent,
            sub_id: BLOG_SUB,
            sealed: b"bought".to_vec(),
            price: 500_000,
            payout: Some(CAROL),
            now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
            secret: SECRET,
        },
    );
    assert_eq!(chain.transfers, vec![(BOB, CAROL, 500_000)]);
    assert_eq!(
        chain.subname(&parent, &BLOG_SUB).expect("bought").kind,
        SubnameKind::Permanent
    );
    assert_eq!(chain.nft_tokens.len(), 1, "bought subnames do not mint NFTs");

    // Revoking permanent subname is refused
    let mut try_revoke = chain.clone();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        try_revoke.run(
            vec![meta(DAVE, true)],
            Instruction::RevokeSubname {
                parent_id: parent,
                sub_id: BLOG_SUB,
                now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
            },
        );
    }))
    .is_err());

    // Permanent subname page, transfer, and release work with now: None and touch no NFTs
    chain.run(
        vec![meta(CAROL, true)],
        Instruction::SetSubnamePage {
            parent_id: parent,
            sub_id: SHOP_SUB,
            sealed: b"shop page".to_vec(),
            now: None,
        },
    );
    assert!(chain.subname_page(&parent, &SHOP_SUB).is_some());
    chain.run(
        vec![meta(CAROL, true)],
        Instruction::TransferSubname {
            parent_id: parent,
            sub_id: SHOP_SUB,
            new_owner: owner_tag(&SHOP_SUB, &BOB),
            now: None,
        },
    );
    assert_eq!(chain.subname_page(&parent, &SHOP_SUB), None);
    chain.run(
        vec![meta(BOB, true)],
        Instruction::ReleaseSubname {
            parent_id: parent,
            sub_id: SHOP_SUB,
            now: None,
        },
    );
    assert_eq!(chain.subname(&parent, &SHOP_SUB), None);

    // Revocable subname can be created and explicitly revoked by the current parent holder
    let temp_sub: NameId = [0xC3; 32];
    chain.run(
        vec![meta(DAVE, true)],
        Instruction::CreateSubname {
            parent_id: parent,
            sub_id: temp_sub,
            owner: owner_tag(&temp_sub, &ALICE),
            revocable: true,
            sealed: b"temp".to_vec(),
            now: NOW + 10,
        },
    );
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetSubnamePage {
            parent_id: parent,
            sub_id: temp_sub,
            sealed: b"temp page".to_vec(),
            now: Some(NOW + 11),
        },
    );
    chain.run(
        vec![meta(DAVE, true)],
        Instruction::RevokeSubname {
            parent_id: parent,
            sub_id: temp_sub,
            now: NOW + 12,
        },
    );
    assert_eq!(chain.subname(&parent, &temp_sub), None);
    assert_eq!(chain.subname_page(&parent, &temp_sub), None);
    assert_eq!(chain.nft_tokens.len(), 1);
}

#[test]
fn renew_bounds_time_window_and_refreshes_active_listing_expiry() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    let row = PRICES[usize::from(DEFAULT_TIER)];
    let s = slot(&JEF);
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, row[usize::from(TERM_1Y)], NOW),
    );
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: s,
            price: 1_000_000,
            pay_to: DAVE,
            expires_at: None,
            now: NOW + 1,
            display_name: Some("jefname".into()),
        },
    );

    let renew_inst = Instruction::Renew {
        id: s,
        term: TERM_1Y,
        fee: row[usize::from(TERM_1Y)],
        treasury: None,
        now: NOW + 2,
    };
    let window = plan(
        &input(paying(on_renewal(&JEF, ALICE), BOB), &renew_inst),
        renew_inst.clone(),
    )
    .output()
    .timestamp_validity_window;
    assert_eq!(
        (window.start(), window.end()),
        (Some(NOW + 2), Some(NOW + 2 + TIME_WINDOW_MS))
    );

    chain.run(paying(on_renewal(&JEF, ALICE), BOB), renew_inst);
    assert_eq!(
        chain
            .market_bucket(bucket_of(&s))
            .expect("bucket")
            .entries[0]
            .name_expires,
        NOW + 2 * YEAR
    );
    chain.assert_nft_lockstep(&s);
}


// ── Restored from the tested v0.4.0 port (c05f167), adapted to v8 ──

#[test]
fn a_claim_moves_no_money() {
    let leaves = claims(&[(JEF, ALICE)]);
    let instruction = Instruction::Claim { id: JEF, sealed: Vec::new(), now: NOW, proof: claim_proof(&leaves, 0), price_tier: DEFAULT_TIER };
    let planned = plan(&input(vec![meta(ALICE, true)], &instruction), instruction);
    assert!(planned.output().chained_calls.is_empty());
}

#[test]
fn a_claim_outranks_a_registration_of_the_same_name() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE)]);
    chain.open_claims(&leaves, NOW + YEAR);
    chain.register_with_deposit(&JEF, BOB, DEPOSITS[0], NOW);
    chain.claim(&JEF, ALICE, &leaves, 0, b"");
    assert_eq!(chain.record(&JEF).expect("claimed").owner, owner_tag(&slot(&JEF), &ALICE));
}

#[test]
#[should_panic(expected = "name is already registered")]
fn a_claimed_name_cannot_be_registered_over() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE)]);
    chain.open_claims(&leaves, NOW + YEAR);
    chain.claim(&JEF, ALICE, &leaves, 0, b"");
    chain.register_with_deposit(&JEF, BOB, DEPOSITS[0], NOW);
}

#[test]
fn a_deposit_moves_from_the_payer_into_the_names_deposit_account() {
    let mut accounts = on_registration(&JEF, ALICE);
    accounts.push(AccountMeta::native_balance(deposit_address(&PROGRAM, &slot(&JEF)), false));
    let call = only_call(accounts, deposit_registration(JEF, DEPOSITS[0], NOW));
    assert!(call.to == Actor::native_balance(ALICE));
    let to = deposit_address(&PROGRAM, &slot(&JEF));
    assert_eq!(
        call.message,
        borsh::to_vec(&native_token::Message::Transfer { to, amount: DEPOSITS[0] }).expect("serializes")
    );
    assert!(call.pda_seeds.is_empty(), "the payer's own signature authorizes a deposit");
}

#[test]
#[should_panic(expected = "a permanent or deposit-held name does not lapse or renew")]
fn a_deposit_name_cannot_be_renewed_even_after_a_switch_to_fees() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.configure(CAROL, CAROL, PRICES);
    chain.run(
        paying(on_renewal(&JEF, ALICE), BOB),
        Instruction::Renew { id: slot(&JEF), term: 1, fee: PRICES[usize::from(DEFAULT_TIER)][1], treasury: None, now: NOW },
    );
}

#[test]
#[should_panic(expected = "the registry charges fees, not deposits")]
fn a_deposit_registration_is_refused_in_fee_mode() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, ALICE, PRICES);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
}

#[test]
#[should_panic(expected = "the registry takes deposits")]
fn a_fee_registration_is_refused_in_deposit_mode() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.run(paying(on_registration(&JEF, ALICE), BOB), register_at(JEF, Vec::new(), 1, PRICES[usize::from(DEFAULT_TIER)][1], NOW));
}

#[test]
fn a_holder_claims_their_name_for_free_and_for_good() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE), (ADA, BOB)]);
    chain.open_claims(&leaves, NOW + YEAR);
    chain.claim(&JEF, ALICE, &leaves, 0, b"sealed");
    let record = chain.record(&JEF).expect("claimed");
    assert_eq!(record.owner, owner_tag(&slot(&JEF), &ALICE));
    assert_eq!(record.expires, u64::MAX);
    assert_eq!(record.sealed, b"sealed");
    assert!(record.claimed);
}

#[test]
#[should_panic(expected = "this commitment was already made")]
fn a_live_private_commitment_cannot_be_overwritten_as_public() {
    let mut chain = Chain::default();
    chain.commit(&JEF, ALICE, NOW - MIN_COMMIT_AGE_MS);
    chain.commit_public(&JEF, ALICE, NOW);
}

#[test]
#[should_panic(expected = "only the registry's admin may register it")]
fn a_locked_name_is_refused_to_everyone_but_the_admin() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&LOCKED_NAME, ALICE, DEPOSITS[0], NOW);
}

#[test]
fn a_name_held_by_a_deposit_never_lapses() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    let record = chain.record(&JEF).expect("registered");
    assert_eq!(record.expires, u64::MAX);
    assert_eq!(record.owner, owner_tag(&slot(&JEF), &ALICE));
    assert_eq!(record.version, VERSION);
}

#[test]
#[should_panic(expected = "this name was already claimed")]
fn a_name_is_claimed_once_even_after_a_transfer() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE)]);
    chain.open_claims(&leaves, NOW + YEAR);
    chain.claim(&JEF, ALICE, &leaves, 0, b"");
    chain.run(on_record_and_page(&JEF, ALICE), Instruction::Transfer { id: slot(&JEF), new_owner: owner_tag(&slot(&JEF), &BOB), now: NOW });
    chain.claim(&JEF, ALICE, &leaves, 0, b"");
}

#[test]
fn a_names_two_accounts_differ_from_each_other_and_from_other_names() {
    let all = [
        record_address(&PROGRAM, &JEF),
        page_address(&PROGRAM, &JEF),
        record_address(&PROGRAM, &ADA),
        page_address(&PROGRAM, &ADA),
    ];
    for (index, account) in all.iter().enumerate() {
        assert!(!all[index + 1..].contains(account));
    }
    assert_ne!(record_address(&PROGRAM, &JEF), record_address(&ALICE, &JEF));
}

#[test]
#[should_panic(expected = "this registry takes no claims")]
fn a_registry_without_a_root_takes_no_claims() {
    let mut chain = Chain::default();
    chain.open_claims(&[], NOW + YEAR);
    chain.claim(&JEF, ALICE, &[[0; 32]], 0, b"");
}

#[test]
fn a_release_refunds_the_deposit_to_the_holder_from_the_names_account() {
    let call = only_call(
        on_release(&JEF, ALICE, DEPOSITS[0]),
        Instruction::Release { id: slot(&JEF), refund: DEPOSITS[0] },
    );
    assert!(call.to == Actor::native_balance(deposit_address(&PROGRAM, &slot(&JEF))));
    assert_eq!(
        call.message,
        borsh::to_vec(&native_token::Message::Transfer { to: ALICE, amount: DEPOSITS[0] }).expect("serializes")
    );
    // Only the registry can sign for the deposit account.
    assert!(call.pda_seeds.iter().eq([&seed(DEPOSIT_SEED_DOMAIN, &slot(&JEF))]));
}

#[test]
fn a_released_deposit_name_can_be_registered_again() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.run(on_release(&JEF, ALICE, DEPOSITS[0]), Instruction::Release { id: slot(&JEF), refund: DEPOSITS[0] });
    chain.register_with_deposit(&JEF, BOB, DEPOSITS[0], NOW + MONTH);
    assert_eq!(chain.record(&JEF).expect("registered").owner, owner_tag(&slot(&JEF), &BOB));
}

#[test]
#[should_panic(expected = "the deposit is not this name's deposit")]
fn a_short_deposit_is_refused() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0] - 1, NOW);
}

#[test]
#[should_panic(expected = "the length proof does not hold")]
fn a_short_name_cannot_borrow_another_short_names_proof() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.run(
        with_deposit_account(&LOCKED_NAME, ALICE),
        deposit_registration_with(LOCKED_NAME, DEPOSITS[1], length_of(&THREE_NAME)),
    );
}

#[test]
#[should_panic(expected = "the deposit is not this name's deposit")]
fn a_three_character_name_is_refused_at_the_normal_deposit() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&THREE_NAME, ALICE, DEPOSITS[0], NOW);
}

#[test]
fn a_three_character_name_takes_the_higher_deposit() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&THREE_NAME, ALICE, DEPOSITS[1], NOW);
    assert!(chain.record(&THREE_NAME).is_some());
}

#[test]
fn a_transferred_name_keeps_its_deposit_for_the_new_holder() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.run(
        on_record_and_page(&JEF, ALICE),
        Instruction::Transfer { id: slot(&JEF), new_owner: owner_tag(&slot(&JEF), &BOB), now: NOW },
    );
    // The new holder releases it and is refunded; the old one no longer can.
    chain.run(on_release(&JEF, BOB, DEPOSITS[0]), Instruction::Release { id: slot(&JEF), refund: DEPOSITS[0] });
    assert!(chain.record(&JEF).is_none());
}

#[test]
#[should_panic(expected = "only the registry's admin may register it")]
fn an_unconfigured_registry_locks_short_names() {
    let mut chain = Chain::default();
    chain.run(on_registration(&LOCKED_NAME, ALICE), register_at(LOCKED_NAME, Vec::new(), 1, 0, NOW));
}


#[test]
#[should_panic(expected = "mode must be fee (0) or deposit (1)")]
fn an_unknown_mode_is_refused() {
    let mut chain = Chain::default();
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(PROGRAM, true)],
        Instruction::Configure { admin: CAROL, treasury: BOB, prices: PRICES, mode: 2, deposits: DEPOSITS, claims_root: [0; 32], claims_until: 0, claims_program: PROGRAM, premium_start: 0, nft_program: NFT_PROGRAM },
    );
}

#[test]
fn another_programs_effect_is_refused_too() {
    let receive = ReceiveInput {
        receiver: Actor::new(record_address(&PROGRAM, &JEF), PROGRAM),
        from: Some(Actor::new(ALICE, BOB)),
        grants: Default::default(),
        pre_state: Default::default(),
        message: Vec::new(),
    };
    assert!(!receive.from_own_program());
}

#[test]
fn claim_proofs_hold_for_every_list_size() {
    for size in 1_u8..40 {
        let leaves: Vec<[u8; 32]> = (0..size).map(|i| [i; 32]).collect();
        let root = claim_root(&leaves);
        for (index, leaf) in leaves.iter().enumerate() {
            assert!(claim_holds(&root, *leaf, &claim_proof(&leaves, index)), "{size}/{index}");
            assert!(!claim_holds(&root, [0xEE; 32], &claim_proof(&leaves, index)));
        }
    }
}

#[test]
#[should_panic(expected = "the claim period has ended")]
fn claims_stop_at_the_end_of_the_period() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE)]);
    chain.open_claims(&leaves, NOW);
    chain.claim(&JEF, ALICE, &leaves, 0, b"");
}

#[test]
fn commit_and_reveal_are_valid_only_near_their_claimed_time() {
    let promised = commitment(&JEF, &owner_tag(&slot(&JEF), &ALICE), &SECRET);
    for instruction in [
        Instruction::Commit { commitment: promised, now: NOW },
        register_at(JEF, Vec::new(), 1, 0, NOW),
    ] {
        let accounts = match &instruction {
            Instruction::Commit { .. } => {
                vec![meta(commitment_address(&PROGRAM, &promised), false), meta(CAROL, true)]
            }
            _ => on_registration(&JEF, ALICE),
        };
        let window = plan(&input(accounts, &instruction), instruction).output().timestamp_validity_window;
        assert_eq!((window.start(), window.end()), (Some(NOW), Some(NOW + TIME_WINDOW_MS)));
    }
}

#[test]
#[should_panic(expected = "the signer's account must sign")]
fn configuring_needs_a_signature() {
    Chain::default().run(
        vec![meta(settings_address(&PROGRAM), false), meta(ALICE, false)],
        Instruction::Configure {
            admin: ALICE,
            treasury: BOB,
            prices: PRICES,
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: 0,
            nft_program: NFT_PROGRAM,
        },
    );
}

#[test]
#[should_panic(expected = "only the registry's admin may register it")]
fn locked_names_are_locked_in_fee_mode_too() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, CAROL, PRICES);
    chain.run(on_registration(&LOCKED_NAME_2, ALICE), register_at(LOCKED_NAME_2, Vec::new(), 1, 0, NOW));
}

#[test]
// A deposit-held name never expires, so its renewal is refused before the mode is read.
#[should_panic(expected = "a permanent or deposit-held name does not lapse or renew")]
fn names_do_not_renew_in_deposit_mode() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.run(
        paying(on_renewal(&JEF, ALICE), BOB),
        Instruction::Renew { id: slot(&JEF), term: 1, fee: PRICES[usize::from(DEFAULT_TIER)][1], treasury: None, now: NOW },
    );
}

#[test]
#[should_panic(expected = "the deposit is not this name's deposit")]
fn no_deposit_is_refused_in_deposit_mode() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, 0, NOW);
}

#[test]
#[should_panic(expected = "name is already registered")]
fn nobody_takes_a_deposit_held_name_even_decades_later() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.register_with_deposit(&JEF, BOB, DEPOSITS[0], NOW + 50 * YEAR);
}

#[test]
#[should_panic(expected = "the deposit is not this name's deposit")]
fn only_the_admin_skips_the_deposit() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&THREE_NAME, ALICE, 0, NOW);
}

#[test]
#[should_panic(expected = "signer does not own this name")]
fn only_the_holder_collects_the_deposit() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.run(on_release(&JEF, BOB, DEPOSITS[0]), Instruction::Release { id: slot(&JEF), refund: DEPOSITS[0] });
}

#[test]
#[should_panic(expected = "this account did not hold this name")]
fn someone_else_cannot_use_a_holders_proof() {
    let mut chain = Chain::default();
    let leaves = claims(&[(JEF, ALICE), (ADA, BOB)]);
    chain.open_claims(&leaves, NOW + YEAR);
    chain.claim(&JEF, BOB, &leaves, 0, b"");
}

#[test]
fn the_admin_places_a_name_without_a_deposit() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&THREE_NAME, CAROL, 0, NOW);
    chain.run(
        on_record_and_page(&THREE_NAME, CAROL),
        Instruction::Transfer { id: slot(&THREE_NAME), new_owner: owner_tag(&slot(&THREE_NAME), &ALICE), now: NOW },
    );
    assert_eq!(chain.record(&THREE_NAME).expect("held").owner, owner_tag(&slot(&THREE_NAME), &ALICE));
}

#[test]
fn the_admin_releases_a_locked_name_by_registering_and_transferring_it() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&LOCKED_NAME, CAROL, 0, NOW);
    chain.run(
        on_record_and_page(&LOCKED_NAME, CAROL),
        Instruction::Transfer { id: slot(&LOCKED_NAME), new_owner: owner_tag(&slot(&LOCKED_NAME), &ALICE), now: NOW },
    );
    assert_eq!(chain.record(&LOCKED_NAME).expect("held").owner, owner_tag(&slot(&LOCKED_NAME), &ALICE));
}

#[test]
fn the_admin_switches_modes_and_changes_deposits() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(CAROL, true)],
        Instruction::Configure {
            admin: CAROL,
            treasury: BOB,
            prices: PRICES,
            mode: MODE_DEPOSIT,
            deposits: [5, 50],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: 0,
            nft_program: NFT_PROGRAM,
        },
    );
    assert_eq!(chain.settings().expect("configured").deposits, [5, 50]);
    chain.register_with_deposit(&JEF, ALICE, 5, NOW);
}

// ── Byte-for-byte guard for the native (LEZ) payment paths ───────────────
//
// Pinned on the untouched v8 code (12c44637, the live registry's source) before token pay was
// added: the full borsh encoding of every `Response` the native payment paths produce, so the
// refactors behind `RegisterWithToken` / `RenewWithToken` cannot move a byte while token pay is
// off.

fn golden_input(signer: AccountId) -> ReceiveInput {
    ReceiveInput {
        receiver: Actor::new(signer, PROGRAM),
        from: None,
        grants: BTreeSet::from([Actor::new(signer, PROGRAM), Actor::native_balance(signer)]),
        pre_state: Default::default(),
        message: Vec::new(),
    }
}

fn golden_hash(response: &Response) -> String {
    sha256(&borsh::to_vec(response).expect("a response serializes"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn golden_settings(mode: u8) -> Vec<u8> {
    to_bytes(&Settings {
        version: VERSION,
        admin: CAROL,
        treasury: BOB,
        prices: PRICES,
        mode,
        deposits: DEPOSITS,
        claims_root: [0; 32],
        claims_until: 0,
        claims_program: OLD_PROGRAM,
        premium_start: DEFAULT_PREMIUM_START,
        nft_program: NFT_PROGRAM,
    })
}

fn golden_record(expires: u64, listed: bool) -> Vec<u8> {
    to_bytes(&NameRecord {
        version: VERSION,
        owner: owner_tag(&slot(&JEF), &ALICE),
        expires,
        sealed: b"sealed".to_vec(),
        claimed: false,
        price_tier: DEFAULT_TIER,
        generation: [0x47; 32],
        subname_sale: Some(SubnameSale { price: 777, payout: DAVE }),
        nft_token_id: [0x44; 32],
        nft_shielded: false,
        listing: listed.then_some(Listing {
            price: 10_000_000,
            pay_to: DAVE,
            expires_at: None,
            nonce: 3,
            in_market: true,
        }),
        listing_nonce: 3,
        site_listed: Some(1),
    })
}

fn native_path_goldens() -> Vec<(&'static str, String)> {
    let s = slot(&JEF);
    let mut out = Vec::new();
    let mut ins = |what: &'static str, signer: AccountId, instruction: Instruction| {
        out.push((what, golden_hash(&instruct(&golden_input(signer), instruction))));
    };
    ins("register-fee", ALICE, Instruction::Register {
        id: JEF, sealed: b"p".to_vec(), term: TERM_1Y, fee: 1_000_000, treasury: Some(BOB),
        now: NOW, secret: SECRET, deposit: false, length: length_of(&JEF), price_tier: DEFAULT_TIER,
    });
    ins("register-free", ALICE, register(JEF, b"p".to_vec()));
    ins("register-deposit", ALICE, deposit_registration(JEF, DEPOSITS[0], NOW));
    ins("renew-fee", ALICE, Instruction::Renew { id: s, term: TERM_5Y, fee: 4_000_000, treasury: Some(BOB), now: NOW });
    ins("renew-free", ALICE, Instruction::Renew { id: s, term: TERM_30D, fee: 0, treasury: None, now: NOW });
    ins("buy-split", CAROL, Instruction::Buy { id: s, price: 3_000_017, pay_to: DAVE, treasury: BOB, expected_nonce: 3, now: NOW });
    ins("buy-treasury", CAROL, Instruction::Buy { id: s, price: 3_000_017, pay_to: BOB, treasury: BOB, expected_nonce: 3, now: NOW });
    ins("buy-subname-paid", CAROL, Instruction::BuySubname {
        parent_id: s, sub_id: BLOG_SUB, sealed: b"sub".to_vec(), price: 777, payout: Some(DAVE), now: NOW, secret: SECRET,
    });
    ins("buy-subname-free", CAROL, Instruction::BuySubname {
        parent_id: s, sub_id: BLOG_SUB, sealed: Vec::new(), price: 0, payout: None, now: NOW, secret: SECRET,
    });
    ins("configure", CAROL, Instruction::Configure {
        admin: CAROL, treasury: BOB, prices: PRICES, mode: MODE_FEE, deposits: [0, 0], claims_root: [0; 32],
        claims_until: 0, claims_program: OLD_PROGRAM, premium_start: 5, nft_program: NFT_PROGRAM,
    });
    ins("set-price", CAROL, Instruction::SetPrice { price_tier: 1, term: 2, price: 9 });
    ins("set-premium", CAROL, Instruction::SetPremium { premium_start: 9 });

    let mut eff = |what: &'static str, effect: Effect, pre: Vec<u8>| {
        out.push((what, golden_hash(&apply(&PROGRAM, effect, &pre))));
    };
    let register_effect = |fee: u128, deposit: bool| Effect::Register {
        id: s, owner: owner_tag(&s, &CAROL), now: NOW, expires: NOW + YEAR, sealed: b"p".to_vec(),
        price_tier: DEFAULT_TIER, generation: [0x48; 32], token_id: [0x45; 32], fee,
        treasury: (!deposit).then_some(BOB), term: TERM_1Y, deposit, shortlist_tier: TIER_NORMAL,
    };
    eff("effect-register-fresh", register_effect(1_000_000, false), Vec::new());
    // Lapsed one day past grace: inside the re-release premium window, listed and in the directory.
    eff("effect-register-lapsed", register_effect(1_000_000, false), golden_record(NOW - GRACE_MS - DAY_MS, true));
    eff("effect-register-deposit", register_effect(DEPOSITS[0], true), Vec::new());
    eff("effect-renew-active", Effect::Renew {
        id: s, payer: owner_tag(&s, &ALICE), treasury: Some(BOB), term: TERM_1Y, fee: 1_000_000, now: NOW,
    }, golden_record(NOW + DAY_MS, true));
    eff("effect-renew-grace", Effect::Renew {
        id: s, payer: owner_tag(&s, &ALICE), treasury: Some(BOB), term: TERM_PERMANENT, fee: 20_000_000, now: NOW,
    }, golden_record(NOW - DAY_MS, true));
    eff("effect-require-price", Effect::RequirePrice {
        id: s, payer: owner_tag(&s, &ALICE), treasury: Some(BOB), term: TERM_1Y, fee: 2_001_000_000,
        deposit: false, shortlist_tier: TIER_NORMAL, price_tier: DEFAULT_TIER, premium_elapsed: Some(DAY_MS),
    }, golden_settings(MODE_FEE));
    eff("effect-require-treasury", Effect::RequireTreasury { treasury: BOB }, golden_settings(MODE_FEE));
    eff("effect-write-settings", Effect::WriteSettings {
        signer: CAROL, by_program: false, admin: CAROL, treasury: DAVE, prices: PRICES, mode: MODE_DEPOSIT,
        deposits: [1, 2], claims_root: [3; 32], claims_until: 4, claims_program: OLD_PROGRAM, premium_start: 5,
        nft_program: NFT_PROGRAM,
    }, golden_settings(MODE_FEE));
    eff("effect-buy", Effect::Buy {
        id: s, buyer: owner_tag(&s, &CAROL), price: 10_000_000, pay_to: DAVE, expected_nonce: 3, now: NOW,
    }, golden_record(NOW + YEAR, true));
    eff("effect-authorize-buy-subname", Effect::AuthorizeBuySubname {
        parent_id: s, sub_id: BLOG_SUB, owner: owner_tag(&BLOG_SUB, &CAROL), sealed: b"sub".to_vec(), price: 777,
        payout: Some(DAVE), now: NOW,
    }, golden_record(NOW + YEAR, false));
    out
}

#[test]
fn native_payment_paths_are_byte_for_byte_the_live_registry() {
    let got = native_path_goldens();
    let expected: &[(&str, &str)] = &[
        ("register-fee", "16bbc6af7d0ae33d7014696489f7decbc2bfe6ce289f9695daf01634a2cd0faa"),
        ("register-free", "a5abaa9933fc6c6860d89c92da880d0faa1c314f681fc4f365e7033f069a568b"),
        ("register-deposit", "a5c18fb1f920affc6fdf868c575076d3cc1286ed0eae056c17df7129ba90ff1a"),
        ("renew-fee", "25634dd88669d3431d497b047ccaba0fe3b5e415770202147c85ee3bab5476e8"),
        ("renew-free", "e2fb877c67b35c44cd5ac4f71bd7b48bb349624c92c4418dddc8d1d7fe36015c"),
        ("buy-split", "8782c630cd27f15f53620a0b41c91a090d33ffbf4fe976c671738a8ca675b4d6"),
        ("buy-treasury", "b1d9054accd0d81f65b532894915fc3805a7157c1a58e43182e29ad84bbb2ac4"),
        // Upgrade 2 (lns-names-pay-2) changes this one on purpose: a paid LEZ BuySubname now
        // asks settings (`Effect::RequireLezPay`) before paying. Live 12c44637 / upgrade 1:
        // cd53bcc0b555bd049cd390c85edfa4be93b4e6bd073608c4c5c86c678352fb11.
        ("buy-subname-paid", "29c1e31818007378f28663279c7645e066060de9518bb51b84a4e2ea3ea2ae46"),
        ("buy-subname-free", "dd09ae225d3c7c936e3ed5bc992b69c07719c2084892b9a57013e3eca76c0ced"),
        ("configure", "c5bab68ce9e1d7e8865d03fde8c81177eca0545d2d7ffbf4b4f400555fd872a6"),
        ("set-price", "8766be2380e244e56bae2f8dcf496ef3470c72f2ccc57d5954a93b3bf0c8c736"),
        ("set-premium", "90884c89b1d780e32717d6d43bd5bf796bbee2eab57dc2e935d26427e2226c36"),
        ("effect-register-fresh", "c41f0805375ff7555758d9fbd09484ad009ae5ff3aad1cfa216cc2de1d7da8d2"),
        ("effect-register-lapsed", "cc872ea37ab08e7c8d621592446d997b9b303cc3277374ee846d7feee7464e12"),
        ("effect-register-deposit", "80768c3abe09bc9baf1ad30c1f2d6354cad972351eb4dca2caaa7086e04920c6"),
        ("effect-renew-active", "2a38c17d8ad0cb2b4a4af8a2b56abdca86e7e268678a262af148be165b74b855"),
        ("effect-renew-grace", "9231ffe1d388bc341ddf3e9f9686cc121e695e3b3183446426642fcc61703204"),
        ("effect-require-price", "0a88111852095cae045340ea1f0b279944b2a756a213d9b50107d7489771e159"),
        ("effect-require-treasury", "0a88111852095cae045340ea1f0b279944b2a756a213d9b50107d7489771e159"),
        ("effect-write-settings", "cc980648444c3411c1db963d9fc9bd7611a96feaf4507c201753f8d09e6b157c"),
        ("effect-buy", "ab09718aba5e40994f5430334b3c35803c76606704738f6c291e7cc6a84735ee"),
        ("effect-authorize-buy-subname", "2ac578f2e38f509495a089f1f62deffae65fe94af8086704c6e4dd2f38c27a93"),
    ];
    assert_eq!(got.len(), expected.len());
    for ((what, hash), (want_what, want_hash)) in got.iter().zip(expected) {
        assert_eq!(what, want_what);
        assert_eq!(hash, want_hash, "{what} changed");
    }
}

// ── Token pay (the Names token, through the ATA program) ─────────────────

/// The registry's token route in these tests: the Names token, fees to BOB (the treasury).
fn route() -> TokenRoute {
    TokenRoute {
        ata_program: ATA_PROGRAM,
        token_program: TOKEN_PROGRAM,
        definition: NAMES_DEF,
        treasury: BOB,
    }
}

fn holding_of(owner: AccountId) -> AccountId {
    route().holding(&owner)
}

fn reg_actor(account: AccountId) -> Actor {
    Actor::new(account, PROGRAM)
}

fn token_actor(account: AccountId) -> Actor {
    Actor::new(account, TOKEN_PROGRAM)
}

const NAMES_FUNDS: u128 = 100_000_000_000;

impl Chain {
    /// Fee mode with the default prices (admin CAROL, treasury BOB), then token pay switched on
    /// with the Names route; ALICE, CAROL and DAVE hold Names, BOB (the treasury) holds a
    /// Names holding.
    fn with_token_pay() -> Self {
        let mut chain = Self::default();
        chain.configure(PROGRAM, CAROL, PRICES);
        chain.definitions.extend([NAMES_DEF, OTHER_DEF]);
        chain.set_token_pay(CAROL, route(), true);
        for owner in [ALICE, CAROL, DAVE] {
            chain.fund(owner, NAMES_FUNDS);
        }
        chain.fund(BOB, 0);
        chain
    }

    fn set_token_pay(&mut self, signer: AccountId, route: TokenRoute, enabled: bool) {
        self.run(
            vec![
                meta(settings_address(&PROGRAM), false),
                meta(names_pay_address(&PROGRAM), false),
                meta(signer, true),
            ],
            Instruction::SetTokenPay { route, enabled },
        );
    }

    fn fund(&mut self, owner: AccountId, amount: u128) {
        self.holdings.insert(
            holding_of(owner),
            MockHolding {
                definition: NAMES_DEF,
                balance: amount,
            },
        );
    }

    fn names(&self, owner: AccountId) -> u128 {
        self.holdings.get(&holding_of(owner)).map_or(0, |held| held.balance)
    }

    fn names_pay(&self) -> Option<NamesPay> {
        let data = self.data(&names_pay_address(&PROGRAM));
        (!data.is_empty()).then(|| borsh::from_slice(data).expect("NamesPay decodes"))
    }

    /// A commitment old enough to reveal at `now`, as `Chain::run` makes for `Register`.
    fn ready_commitment(&mut self, slot_id: &NameId, holder: AccountId, now: u64) {
        let held = self.actors.entry(committed_slot(slot_id, holder)).or_default();
        if held.is_empty() {
            *held = to_bytes(&Commitment {
                version: VERSION,
                made: now - MIN_COMMIT_AGE_MS,
                public: false,
            });
        }
    }

    fn register_in_names(
        &mut self,
        base_id: &NameId,
        price_tier: u8,
        payer: AccountId,
        term: u8,
        fee: u128,
        now: u64,
    ) {
        self.ready_commitment(&slot_of(base_id, price_tier), payer, now);
        self.run(
            vec![meta(payer, true)],
            register_in_names(*base_id, price_tier, term, fee, now, route()),
        );
    }
}

fn register_in_names(
    id: NameId,
    price_tier: u8,
    term: u8,
    fee: u128,
    now: u64,
    route: TokenRoute,
) -> Instruction {
    Instruction::RegisterWithToken {
        id,
        sealed: b"profile".to_vec(),
        term,
        fee,
        now,
        secret: SECRET,
        length: length_of(&id),
        price_tier,
        route,
    }
}

fn year_price() -> u128 {
    PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_1Y)]
}

#[test]
fn the_admin_switches_token_pay_on_with_the_lez_price_table_as_the_starting_token_prices() {
    let chain = Chain::with_token_pay();
    assert_eq!(chain.settings().expect("configured").mode, MODE_TOKEN);
    assert_eq!(
        chain.names_pay(),
        Some(NamesPay {
            version: VERSION,
            enabled: true,
            route: route(),
            prices: DEFAULT_PRICES,
            premium_start: DEFAULT_PREMIUM_START,
        })
    );
    assert_eq!(DEFAULT_TOKEN_PRICES, DEFAULT_PRICES);
    assert_eq!(DEFAULT_TOKEN_PREMIUM_START, DEFAULT_PREMIUM_START);
}

#[test]
fn token_prices_and_premium_are_admin_settings_that_survive_switching_off_and_on() {
    let mut chain = Chain::with_token_pay();
    let mut prices = DEFAULT_PRICES;
    prices[2][1] = 7;
    let both = vec![
        meta(settings_address(&PROGRAM), false),
        meta(names_pay_address(&PROGRAM), false),
        meta(CAROL, true),
    ];
    chain.run(both.clone(), Instruction::SetTokenPrices { prices });
    chain.run(both, Instruction::SetTokenPremium { premium_start: 64 });
    chain.set_token_pay(CAROL, route(), false);
    assert_eq!(chain.settings().expect("configured").mode, MODE_FEE);
    let off = chain.names_pay().expect("kept");
    assert!(!off.enabled);
    assert_eq!((off.prices, off.premium_start), (prices, 64));
    let moved = TokenRoute {
        treasury: DAVE,
        ..route()
    };
    chain.set_token_pay(CAROL, moved, true);
    let on = chain.names_pay().expect("kept");
    assert_eq!((on.enabled, on.route, on.prices, on.premium_start), (true, moved, prices, 64));
    assert_eq!(chain.settings().expect("configured").mode, MODE_TOKEN);
}

#[test]
#[should_panic(expected = "signer is not the registry's admin")]
fn only_the_admin_switches_token_pay() {
    let mut chain = Chain::with_token_pay();
    chain.set_token_pay(ALICE, route(), false);
}

#[test]
#[should_panic(expected = "signer is not the registry's admin")]
fn only_the_admin_sets_token_prices() {
    let mut chain = Chain::with_token_pay();
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetTokenPrices { prices: [[0; TERMS]; PRICE_TIERS] },
    );
}

#[test]
#[should_panic(expected = "signer is not the registry's admin")]
fn only_the_admin_sets_the_token_premium() {
    let mut chain = Chain::with_token_pay();
    chain.run(vec![meta(ALICE, true)], Instruction::SetTokenPremium { premium_start: 0 });
}

#[test]
#[should_panic(expected = "token payment is not set up: SetTokenPay first")]
fn token_prices_need_token_pay_set_up_first() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, CAROL, PRICES);
    chain.run(vec![meta(CAROL, true)], Instruction::SetTokenPrices { prices: PRICES });
}

#[test]
#[should_panic(expected = "the registry takes deposits: token pay needs fee mode")]
fn token_pay_is_refused_in_deposit_mode() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.set_token_pay(CAROL, route(), true);
}

#[test]
#[should_panic(expected = "a token route account cannot be the zero account")]
fn a_route_with_a_zero_account_is_refused() {
    let mut chain = Chain::default();
    chain.configure(PROGRAM, CAROL, PRICES);
    chain.set_token_pay(
        CAROL,
        TokenRoute {
            treasury: AccountId::new([0; 32]),
            ..route()
        },
        true,
    );
}

#[test]
fn configure_keeps_token_pay_on_and_cannot_switch_to_deposits_while_it_is() {
    let mut chain = Chain::with_token_pay();
    let configure = |mode| Instruction::Configure {
        admin: CAROL,
        treasury: BOB,
        prices: PRICES,
        mode,
        deposits: [0, 0],
        claims_root: [0; 32],
        claims_until: 0,
        claims_program: PROGRAM,
        premium_start: 5,
        nft_program: NFT_PROGRAM,
    };
    let accounts = vec![meta(settings_address(&PROGRAM), false), meta(CAROL, true)];
    chain.run(accounts.clone(), configure(MODE_FEE));
    let settings = chain.settings().expect("configured");
    assert_eq!((settings.mode, settings.premium_start), (MODE_TOKEN, 5));
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        chain.clone().run(accounts.clone(), configure(MODE_DEPOSIT));
    }));
    assert!(refused.is_err(), "deposit mode is refused while token pay is on");
}

#[test]
fn registering_in_names_pays_the_token_price_of_every_tier_and_term_to_the_treasury() {
    let mut chain = Chain::with_token_pay();
    for price_tier in 0..PRICE_TIERS as u8 {
        for term in 0..TERMS as u8 {
            let id = [0x60 + price_tier * 4 + term; 32];
            let price = PRICES[usize::from(price_tier)][usize::from(term)];
            let (payer0, treasury0) = (chain.names(ALICE), chain.names(BOB));
            chain.token_moves.clear();
            chain.register_in_names(&id, price_tier, ALICE, term, price, NOW);
            assert_eq!(chain.token_moves, vec![(holding_of(ALICE), holding_of(BOB), price)]);
            assert_eq!(chain.names(ALICE), payer0 - price);
            assert_eq!(chain.names(BOB), treasury0 + price);
            let record = chain.record_slot(&slot_of(&id, price_tier)).expect("registered");
            assert_eq!(record.owner, owner_tag(&slot_of(&id, price_tier), &ALICE));
            let expires = if term == TERM_PERMANENT {
                u64::MAX
            } else {
                NOW + TERM_LENGTHS_MS[usize::from(term)]
            };
            assert_eq!(record.expires, expires);
            chain.assert_nft_lockstep(&slot_of(&id, price_tier));
        }
    }
    assert!(chain.transfers.is_empty(), "no LEZ moved");
}

#[test]
fn the_token_price_table_is_the_one_charged() {
    let mut chain = Chain::with_token_pay();
    let mut prices = PRICES;
    prices[usize::from(DEFAULT_TIER)][usize::from(TERM_1Y)] = 42;
    chain.run(
        vec![meta(CAROL, true)],
        Instruction::SetTokenPrices { prices },
    );
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, 42, NOW);
    assert_eq!(chain.names(BOB), 42);
}

#[test]
#[should_panic(expected = "the fee is not the price of this term")]
fn underpaying_in_names_is_refused() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price() - 1, NOW);
}

#[test]
#[should_panic(expected = "insufficient balance")]
fn a_payer_without_enough_names_is_refused() {
    let mut chain = Chain::with_token_pay();
    chain.fund(ALICE, year_price() - 1);
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
}

#[test]
#[should_panic(expected = "the token route is not the registry's")]
fn paying_in_another_token_is_refused() {
    let mut chain = Chain::with_token_pay();
    chain.holdings.insert(
        TokenRoute { definition: OTHER_DEF, ..route() }.holding(&ALICE),
        MockHolding { definition: OTHER_DEF, balance: NAMES_FUNDS },
    );
    chain.ready_commitment(&slot(&JEF), ALICE, NOW);
    chain.run(
        vec![meta(ALICE, true)],
        register_in_names(
            JEF,
            DEFAULT_TIER,
            TERM_1Y,
            year_price(),
            NOW,
            TokenRoute { definition: OTHER_DEF, ..route() },
        ),
    );
}

fn panic_message(panic: &Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(ToString::to_string))
        .expect("a panic message")
}

#[test]
fn every_other_route_is_refused_too() {
    let wrong = [
        TokenRoute { treasury: DAVE, ..route() },
        TokenRoute { ata_program: AccountId::new([0xA8; 32]), ..route() },
        TokenRoute { token_program: AccountId::new([0x71; 32]), ..route() },
    ];
    for bad in wrong {
        let mut chain = Chain::with_token_pay();
        chain.ready_commitment(&slot(&JEF), ALICE, NOW);
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            chain.run(
                vec![meta(ALICE, true)],
                register_in_names(JEF, DEFAULT_TIER, TERM_1Y, year_price(), NOW, bad),
            );
        }))
        .expect_err("a wrong route is refused");
        let message = panic_message(&refused);
        assert!(message.contains("the token route is not the registry's"), "{bad:?}: {message}");
    }
}

#[test]
#[should_panic(expected = "this registry takes Names tokens: use RegisterWithToken or RenewWithToken")]
fn lez_registration_is_refused_while_token_pay_is_on() {
    let mut chain = Chain::with_token_pay();
    chain.run(
        paying(on_registration(&JEF, ALICE), BOB),
        register_at(JEF, Vec::new(), TERM_1Y, year_price(), NOW),
    );
}

#[test]
#[should_panic(expected = "this registry takes Names tokens: use RegisterWithToken or RenewWithToken")]
fn free_lez_registration_by_the_treasury_is_refused_too_while_token_pay_is_on() {
    let mut chain = Chain::with_token_pay();
    chain.run(on_registration(&JEF, BOB), register(JEF, Vec::new()));
}

#[test]
#[should_panic(expected = "this registry takes Names tokens: use RegisterWithToken or RenewWithToken")]
fn lez_renewal_is_refused_while_token_pay_is_on() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    chain.run(
        paying(on_renewal(&JEF, ALICE), BOB),
        Instruction::Renew { id: slot(&JEF), term: TERM_1Y, fee: year_price(), treasury: None, now: NOW },
    );
}

#[test]
#[should_panic(expected = "this registry takes Names tokens: use BuyWithToken")]
fn lez_buy_is_refused_while_token_pay_is_on() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List { id: slot(&JEF), price: 10_000_000, pay_to: DAVE, expires_at: None, now: NOW, display_name: None },
    );
    chain.run(
        vec![native(CAROL)],
        Instruction::Buy { id: slot(&JEF), price: 10_000_000, pay_to: DAVE, treasury: BOB, expected_nonce: 1, now: NOW + 1 },
    );
}

#[test]
fn token_instructions_are_refused_while_token_pay_is_off() {
    let mut never = Chain::default();
    never.configure(PROGRAM, CAROL, PRICES);
    never.definitions.insert(NAMES_DEF);
    never.fund(ALICE, NAMES_FUNDS);
    never.fund(BOB, 0);
    let mut switched_off = Chain::with_token_pay();
    switched_off.set_token_pay(CAROL, route(), false);
    for chain in [never, switched_off] {
        let mut chain = chain;
        chain.ready_commitment(&slot(&JEF), ALICE, NOW);
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            chain.run(
                vec![meta(ALICE, true)],
                register_in_names(JEF, DEFAULT_TIER, TERM_1Y, year_price(), NOW, route()),
            );
        }))
        .expect_err("refused");
        let message = panic_message(&refused);
        assert!(message.contains("token payment is off"), "{message}");
        // The LEZ path is today's again.
        chain.run(
            paying(on_registration(&JEF, ALICE), BOB),
            register_at(JEF, Vec::new(), TERM_1Y, year_price(), NOW),
        );
        assert_eq!(chain.transfers, vec![(ALICE, BOB, year_price())]);
        assert!(chain.token_moves.is_empty());
    }
}

#[test]
fn renewing_in_names_pays_the_token_price_and_extends_the_name() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    let five = PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_5Y)];
    let before = chain.names(BOB);
    chain.token_moves.clear();
    // Anyone may renew (as with LEZ): CAROL pays for ALICE's name.
    chain.run(
        vec![meta(CAROL, true)],
        Instruction::RenewWithToken { id: slot(&JEF), term: TERM_5Y, fee: five, now: NOW + 1, route: route() },
    );
    assert_eq!(chain.token_moves, vec![(holding_of(CAROL), holding_of(BOB), five)]);
    assert_eq!(chain.names(BOB), before + five);
    let record = chain.record(&JEF).expect("held");
    assert_eq!(record.expires, NOW + YEAR + TERM_LENGTHS_MS[usize::from(TERM_5Y)]);
    assert_eq!(record.owner, owner_tag(&slot(&JEF), &ALICE));
    chain.assert_nft_lockstep(&slot(&JEF));
}

#[test]
fn the_treasury_registers_free_in_names_and_cannot_pay_itself() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, BOB, TERM_1Y, 0, NOW);
    assert!(chain.token_moves.is_empty());
    assert!(chain.record(&JEF).is_some());
    let mut paying_itself = Chain::with_token_pay();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        paying_itself.register_in_names(&ADA, DEFAULT_TIER, BOB, TERM_1Y, year_price(), NOW);
    }));
    assert!(refused.is_err(), "the treasury pays no fee");
}

#[test]
#[should_panic(expected = "only the registry's admin may register it")]
fn locked_names_stay_locked_in_names() {
    let mut chain = Chain::with_token_pay();
    let price = PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_1Y)];
    chain.register_in_names(&LOCKED_NAME, DEFAULT_TIER, ALICE, TERM_1Y, price, NOW);
}

#[test]
fn the_admin_places_a_locked_name_in_names() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&LOCKED_NAME, DEFAULT_TIER, CAROL, TERM_1Y, year_price(), NOW);
    assert_eq!(chain.names(BOB), year_price());
}

#[test]
fn re_registering_a_lapsed_name_in_names_pays_the_token_premium() {
    let mut chain = Chain::with_token_pay();
    let start = 64_000_000;
    chain.run(vec![meta(CAROL, true)], Instruction::SetTokenPremium { premium_start: start });
    let month = PRICES[usize::from(DEFAULT_TIER)][usize::from(TERM_30D)];
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_30D, month, NOW);
    let grace_end = NOW + MONTH + GRACE_MS;
    let at = grace_end + DAY_MS + DAY_MS / 2;
    let premium = rerelease_premium(start, at - grace_end);
    assert!(premium > 0 && premium < start / 2);
    let owed = year_price() + premium;
    let mut short = chain.clone();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        short.register_in_names(&JEF, DEFAULT_TIER, DAVE, TERM_1Y, owed - 1, at);
    }));
    assert!(refused.is_err(), "the premium is owed");
    let before = chain.names(BOB);
    let old_token = chain.record(&JEF).expect("lapsed").nft_token_id;
    chain.register_in_names(&JEF, DEFAULT_TIER, DAVE, TERM_1Y, owed, at);
    assert_eq!(chain.names(BOB), before + owed);
    assert_eq!(chain.record(&JEF).expect("again").owner, owner_tag(&slot(&JEF), &DAVE));
    assert!(chain.nft(&old_token).is_none(), "the old NFT is burned");
    chain.assert_nft_lockstep(&slot(&JEF));
    // Past the 21 days: base price only.
    let mut late = chain.clone();
    late.register_in_names(&ADA, DEFAULT_TIER, ALICE, TERM_30D, month, NOW);
    let after = NOW + MONTH + GRACE_MS + PREMIUM_DURATION_MS;
    late.register_in_names(&ADA, DEFAULT_TIER, DAVE, TERM_1Y, year_price(), after);
}

fn listed_in_names(pay_to: AccountId, price: u128) -> Chain {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List {
            id: slot(&JEF),
            price,
            pay_to,
            expires_at: None,
            now: NOW,
            display_name: Some("jef".into()),
        },
    );
    chain.token_moves.clear();
    chain
}

fn buy_in_names(price: u128, pay_to: AccountId) -> Instruction {
    Instruction::BuyWithToken {
        id: slot(&JEF),
        price,
        pay_to,
        expected_nonce: 1,
        now: NOW + 1,
        route: route(),
    }
}

#[test]
fn buying_in_names_pays_the_seller_and_the_2_5_percent_cut_to_the_treasury() {
    let price = 3_000_017;
    let mut chain = listed_in_names(DAVE, price);
    let (seller, cut) = sale_split(price);
    assert_eq!((seller, cut), (price - price.div_ceil(40), price.div_ceil(40)));
    let (dave0, bob0) = (chain.names(DAVE), chain.names(BOB));
    chain.run(vec![meta(CAROL, true)], buy_in_names(price, DAVE));
    assert_eq!(
        chain.token_moves,
        vec![
            (holding_of(CAROL), holding_of(DAVE), seller),
            (holding_of(CAROL), holding_of(BOB), cut),
        ]
    );
    assert_eq!(chain.names(DAVE), dave0 + seller);
    assert_eq!(chain.names(BOB), bob0 + cut);
    let bought = chain.record(&JEF).expect("bought");
    assert_eq!(bought.owner, owner_tag(&slot(&JEF), &CAROL));
    assert!(bought.listing.is_none());
    assert_eq!(chain.market_bucket(bucket_of(&slot(&JEF))), None);
    chain.assert_nft_lockstep(&slot(&JEF));
    assert!(chain.transfers.is_empty(), "no LEZ moved");
}

#[test]
fn buying_in_names_from_the_treasury_is_one_payment_of_the_full_price() {
    let mut chain = listed_in_names(BOB, 10_000_000);
    chain.run(vec![meta(CAROL, true)], buy_in_names(10_000_000, BOB));
    assert_eq!(chain.token_moves, vec![(holding_of(CAROL), holding_of(BOB), 10_000_000)]);
}

#[test]
fn buying_in_names_creates_the_sellers_holding_when_it_has_none() {
    let mut chain = listed_in_names(DAVE, 10_000_000);
    chain.holdings.remove(&holding_of(DAVE));
    chain.run(vec![meta(CAROL, true)], buy_in_names(10_000_000, DAVE));
    assert_eq!(chain.names(DAVE), 9_750_000);
    assert!(chain.touched.contains(&token_actor(NAMES_DEF)), "creating a holding reads the definition");
}

#[test]
#[should_panic(expected = "sale price does not match listing")]
fn buying_in_names_below_the_listing_is_refused() {
    let mut chain = listed_in_names(DAVE, 10_000_000);
    chain.run(vec![meta(CAROL, true)], buy_in_names(9_999_999, DAVE));
}

#[test]
fn buying_a_subname_in_names_pays_the_parents_payout() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    let parent = slot(&JEF);
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetSubnameSale { id: parent, sale: Some(SubnameSale { price: 500_000, payout: DAVE }) },
    );
    chain.commit_subname(&parent, &BLOG_SUB, CAROL, NOW + 3, true);
    let now = NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS;
    let buy = |price| Instruction::BuySubnameWithToken {
        parent_id: parent,
        sub_id: BLOG_SUB,
        sealed: b"bought".to_vec(),
        price,
        payout: Some(DAVE),
        now,
        secret: SECRET,
        route: route(),
    };
    let mut cheap = chain.clone();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cheap.run_exactly(vec![meta(CAROL, true)], buy(499_999));
        }))
        .is_err(),
        "the sale price is the parent's"
    );
    chain.token_moves.clear();
    let dave0 = chain.names(DAVE);
    chain.run_exactly(vec![meta(CAROL, true)], buy(500_000));
    assert_eq!(chain.token_moves, vec![(holding_of(CAROL), holding_of(DAVE), 500_000)]);
    assert_eq!(chain.names(DAVE), dave0 + 500_000);
    assert_eq!(
        chain.subname(&parent, &BLOG_SUB).expect("bought").owner,
        owner_tag(&BLOG_SUB, &CAROL)
    );
    assert!(chain.transfers.is_empty(), "no LEZ moved");
}

/// What a token instruction makes the engine reach, minus the NFT program's actors (as for
/// the LEZ instructions: the token PDA, plus the NFT config on a mint).
fn reached(chain: &Chain) -> BTreeSet<Actor> {
    chain
        .touched
        .iter()
        .copied()
        .filter(|actor| actor.program_account_id != NFT_PROGRAM)
        .collect()
}

#[test]
fn token_instructions_reach_exactly_the_documented_accounts() {
    let s = slot(&JEF);
    let mut chain = Chain::with_token_pay();
    assert_eq!(
        reached(&chain),
        BTreeSet::from([
            reg_actor(CAROL),
            reg_actor(settings_address(&PROGRAM)),
            reg_actor(names_pay_address(&PROGRAM)),
        ]),
        "SetTokenPay"
    );
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    let payment = |payer: AccountId, to: &[AccountId]| {
        let mut actors = BTreeSet::from([
            reg_actor(names_pay_address(&PROGRAM)),
            Actor::new(payer, ATA_PROGRAM),
            token_actor(holding_of(payer)),
        ]);
        actors.extend(to.iter().map(|owner| token_actor(holding_of(*owner))));
        actors
    };
    let mut want = BTreeSet::from([
        reg_actor(ALICE),
        reg_actor(record_address(&PROGRAM, &s)),
        reg_actor(page_address(&PROGRAM, &s)),
        reg_actor(settings_address(&PROGRAM)),
        reg_actor(committed(&JEF, ALICE)),
    ]);
    want.extend(payment(ALICE, &[BOB]));
    assert_eq!(reached(&chain), want, "RegisterWithToken");

    chain.run(
        vec![meta(DAVE, true)],
        Instruction::RenewWithToken { id: s, term: TERM_1Y, fee: year_price(), now: NOW, route: route() },
    );
    let mut want = BTreeSet::from([
        reg_actor(DAVE),
        reg_actor(record_address(&PROGRAM, &s)),
        reg_actor(settings_address(&PROGRAM)),
    ]);
    want.extend(payment(DAVE, &[BOB]));
    assert_eq!(reached(&chain), want, "RenewWithToken");

    chain.run(
        vec![meta(ALICE, true)],
        Instruction::List { id: s, price: 10_000_000, pay_to: DAVE, expires_at: None, now: NOW, display_name: Some("jef".into()) },
    );
    chain.run(vec![meta(CAROL, true)], buy_in_names(10_000_000, DAVE));
    let mut want = BTreeSet::from([
        reg_actor(CAROL),
        reg_actor(record_address(&PROGRAM, &s)),
        reg_actor(page_address(&PROGRAM, &s)),
        reg_actor(settings_address(&PROGRAM)),
        reg_actor(market_bucket_address(&PROGRAM, bucket_of(&s))),
    ]);
    want.extend(payment(CAROL, &[DAVE, BOB]));
    assert_eq!(reached(&chain), want, "BuyWithToken");

    chain.run(
        vec![meta(CAROL, true)],
        Instruction::SetSubnameSale { id: s, sale: Some(SubnameSale { price: 500_000, payout: DAVE }) },
    );
    chain.commit_subname(&s, &BLOG_SUB, ALICE, NOW + 3, true);
    let promised = subname_commitment(&s, &BLOG_SUB, &owner_tag(&BLOG_SUB, &ALICE), &SECRET);
    chain.run_exactly(
        vec![meta(ALICE, true)],
        Instruction::BuySubnameWithToken {
            parent_id: s,
            sub_id: BLOG_SUB,
            sealed: Vec::new(),
            price: 500_000,
            payout: Some(DAVE),
            now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
            secret: SECRET,
            route: route(),
        },
    );
    let mut want = BTreeSet::from([
        reg_actor(ALICE),
        reg_actor(commitment_address(&PROGRAM, &promised)),
        reg_actor(record_address(&PROGRAM, &s)),
        reg_actor(subname_record_address(&PROGRAM, &s, &BLOG_SUB)),
        reg_actor(subname_page_address(&PROGRAM, &s, &BLOG_SUB)),
        reg_actor(settings_address(&PROGRAM)),
    ]);
    want.extend(payment(ALICE, &[DAVE]));
    assert_eq!(reached(&chain), want, "BuySubnameWithToken");
}

#[test]
fn token_pay_encodings_match_the_specification() {
    let id: NameId = core::array::from_fn(|index| index as u8);
    let hex = |bytes: Vec<u8>| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let inst_hex = |instruction: &Instruction| hex(borsh::to_vec(instruction).expect("serializes"));
    let id_hex = hex(id.to_vec());
    let r = TokenRoute {
        ata_program: AccountId::new([0xa7; 32]),
        token_program: AccountId::new([0x70; 32]),
        definition: AccountId::new([0x4e; 32]),
        treasury: AccountId::new([0x02; 32]),
    };
    let r_hex = format!("{}{}{}{}", "a7".repeat(32), "70".repeat(32), "4e".repeat(32), "02".repeat(32));
    let now = "0068e5cf8b010000";
    let secret = "5a".repeat(32);

    assert_eq!(names_pay_address(&PROGRAM).to_string(), NAMES_PAY_VECTOR);
    assert_eq!(
        inst_hex(&Instruction::SetTokenPay { route: r, enabled: true }),
        format!("1b{r_hex}01")
    );
    let twelve: String = (1u128..=12).map(|n| hex(n.to_le_bytes().to_vec())).collect();
    assert_eq!(
        inst_hex(&Instruction::SetTokenPrices { prices: [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12]] }),
        format!("1c{twelve}")
    );
    assert_eq!(
        inst_hex(&Instruction::SetTokenPremium { premium_start: 4_000_000_000 }),
        "1d00286bee000000000000000000000000"
    );
    assert_eq!(
        inst_hex(&Instruction::RegisterWithToken {
            id,
            sealed: vec![0xEE, 0xFF],
            term: 1,
            fee: 100_000,
            now: NOW,
            secret: [0x5A; 32],
            length: LengthProof::Membership(shortlist::Membership { index: 7, tier: TIER_THREE, path: Vec::new() }),
            price_tier: PRICE_TIER_8_PLUS,
            route: r,
        }),
        format!("1e{id_hex}02000000eeff01a0860100000000000000000000000000{now}{secret}00070000000300000000 02{r_hex}")
            .replace(' ', "")
    );
    assert_eq!(
        inst_hex(&Instruction::RenewWithToken { id, term: 2, fee: 0, now: NOW, route: r }),
        format!("1f{id_hex}02{}{now}{r_hex}", "00".repeat(16))
    );
    assert_eq!(
        inst_hex(&Instruction::BuyWithToken {
            id,
            price: 10_000_000,
            pay_to: AccountId::new([0x02; 32]),
            expected_nonce: 1,
            now: NOW,
            route: r,
        }),
        format!("20{id_hex}80969800000000000000000000000000{}0100000000000000{now}{r_hex}", "02".repeat(32))
    );
    assert_eq!(
        inst_hex(&Instruction::BuySubnameWithToken {
            parent_id: id,
            sub_id: [0x33; 32],
            sealed: vec![0xEE],
            price: 100_000,
            payout: Some(AccountId::new([0x02; 32])),
            now: NOW,
            secret: [0x5A; 32],
            route: r,
        }),
        format!(
            "21{id_hex}{}01000000eea086010000000000000000000000000001{}{now}{secret}{r_hex}",
            "33".repeat(32),
            "02".repeat(32)
        )
    );
    // The NamesPay account and the two ATA messages the registry sends.
    assert_eq!(
        hex(to_bytes(&NamesPay {
            version: VERSION,
            enabled: true,
            route: r,
            prices: [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12]],
            premium_start: 4_000_000_000,
        })),
        format!("0801{r_hex}{twelve}00286bee000000000000000000000000")
    );
    assert_eq!(
        hex(borsh::to_vec(&AtaMessage::Create {
            token_program_id: r.token_program,
            owner: AccountId::new([0x01; 32]),
            definition: r.definition,
        })
        .expect("serializes")),
        format!("00{}{}{}", "70".repeat(32), "01".repeat(32), "4e".repeat(32))
    );
    assert_eq!(
        hex(borsh::to_vec(&AtaMessage::Transfer {
            token_program_id: r.token_program,
            definition: r.definition,
            to: AccountId::new([0x03; 32]),
            amount: 100_000,
        })
        .expect("serializes")),
        format!("01{}{}{}a0860100000000000000000000000000", "70".repeat(32), "4e".repeat(32), "03".repeat(32))
    );
}

/// A fee-mode registry (token pay never set up, or set up and switched off) where ALICE holds
/// `JEF` (paid in LEZ), listed for 10,000,000 to DAVE, with subnames on sale for 500,000 to DAVE,
/// and CAROL committed to `blog`.
fn off_chains() -> [Chain; 2] {
    let setup = |chain: &mut Chain| {
        chain.run(
            paying(on_registration(&JEF, ALICE), BOB),
            register_at(JEF, Vec::new(), TERM_1Y, year_price(), NOW),
        );
        chain.run(
            vec![meta(ALICE, true)],
            Instruction::List { id: slot(&JEF), price: 10_000_000, pay_to: DAVE, expires_at: None, now: NOW, display_name: None },
        );
        chain.run(
            vec![meta(ALICE, true)],
            Instruction::SetSubnameSale { id: slot(&JEF), sale: Some(SubnameSale { price: 500_000, payout: DAVE }) },
        );
        chain.commit_subname(&slot(&JEF), &BLOG_SUB, CAROL, NOW + 3, true);
    };
    let mut never = Chain::default();
    never.configure(PROGRAM, CAROL, PRICES);
    never.definitions.insert(NAMES_DEF);
    for owner in [ALICE, CAROL, DAVE] {
        never.fund(owner, NAMES_FUNDS);
    }
    never.fund(BOB, 0);
    setup(&mut never);
    let mut switched_off = Chain::with_token_pay();
    switched_off.set_token_pay(CAROL, route(), false);
    setup(&mut switched_off);
    [never, switched_off]
}

#[test]
fn every_token_payment_is_refused_while_token_pay_is_off() {
    let s = slot(&JEF);
    let attempts = [
        (vec![meta(ALICE, true)], register_in_names(ADA, DEFAULT_TIER, TERM_1Y, year_price(), NOW, route())),
        (vec![meta(DAVE, true)], Instruction::RenewWithToken { id: s, term: TERM_1Y, fee: year_price(), now: NOW, route: route() }),
        (vec![meta(CAROL, true)], Instruction::BuyWithToken { id: s, price: 10_000_000, pay_to: DAVE, expected_nonce: 1, now: NOW + 1, route: route() }),
        (
            vec![meta(CAROL, true)],
            Instruction::BuySubnameWithToken {
                parent_id: s,
                sub_id: BLOG_SUB,
                sealed: Vec::new(),
                price: 500_000,
                payout: Some(DAVE),
                now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
                secret: SECRET,
                route: route(),
            },
        ),
    ];
    for mut chain in off_chains() {
        chain.ready_commitment(&slot(&ADA), ALICE, NOW);
        for (accounts, instruction) in attempts.clone() {
            let variants = [
                instruction.clone(),
                paid_from(TokenSource::Own, instruction.clone()),
                paid_from(TokenSource::Ata { payer: CAROL }, instruction),
            ];
            for variant in variants {
                let mut attempt = chain.clone();
                let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    attempt.run_exactly(accounts.clone(), variant.clone());
                }))
                .expect_err("refused while off");
                let message = panic_message(&refused);
                assert!(message.contains("token payment is off"), "{variant:?}: {message}");
            }
        }
    }
}

#[test]
fn a_free_subname_needs_no_token_pay() {
    // Price 0: no payment, so neither the switch nor the route is read (as LEZ BuySubname).
    for mut chain in off_chains() {
        chain.run(
            vec![meta(ALICE, true)],
            Instruction::SetSubnameSale { id: slot(&JEF), sale: Some(SubnameSale { price: 0, payout: DAVE }) },
        );
        chain.run_exactly(
            vec![meta(CAROL, true)],
            Instruction::BuySubnameWithToken {
                parent_id: slot(&JEF),
                sub_id: BLOG_SUB,
                sealed: Vec::new(),
                price: 0,
                payout: None,
                now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
                secret: SECRET,
                route: route(),
            },
        );
        assert!(chain.token_moves.is_empty());
        assert!(chain.subname(&slot(&JEF), &BLOG_SUB).is_some());
    }
}

/// Upgrade 2: a paid LEZ `BuySubname` asks settings, so it is refused while token pay is on.
#[test]
#[should_panic(expected = "this registry takes Names tokens: use BuySubnameWithToken")]
fn a_paid_lez_subname_purchase_is_refused_while_token_pay_is_on() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    let parent = slot(&JEF);
    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetSubnameSale { id: parent, sale: Some(SubnameSale { price: 500_000, payout: DAVE }) },
    );
    chain.commit_subname(&parent, &BLOG_SUB, CAROL, NOW + 3, true);
    chain.token_moves.clear();
    chain.run_exactly(
        vec![native(CAROL)],
        Instruction::BuySubname {
            parent_id: parent,
            sub_id: BLOG_SUB,
            sealed: Vec::new(),
            price: 500_000,
            payout: Some(DAVE),
            now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
            secret: SECRET,
        },
    );
}

#[test]
fn a_paid_lez_subname_purchase_still_pays_in_lez_while_token_pay_is_off_and_asks_settings() {
    for mut chain in off_chains() {
        chain.run_exactly(
            vec![native(CAROL)],
            Instruction::BuySubname {
                parent_id: slot(&JEF),
                sub_id: BLOG_SUB,
                sealed: Vec::new(),
                price: 500_000,
                payout: Some(DAVE),
                now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
                secret: SECRET,
            },
        );
        assert!(chain.transfers.ends_with(&[(CAROL, DAVE, 500_000)]), "paid in LEZ");
        assert!(chain.token_moves.is_empty());
        let promised = subname_commitment(&slot(&JEF), &BLOG_SUB, &owner_tag(&BLOG_SUB, &CAROL), &SECRET);
        assert_eq!(
            chain.touched.iter().copied().filter(|actor| actor.program_account_id == PROGRAM).collect::<BTreeSet<_>>(),
            BTreeSet::from([
                reg_actor(CAROL),
                reg_actor(commitment_address(&PROGRAM, &promised)),
                reg_actor(record_address(&PROGRAM, &slot(&JEF))),
                reg_actor(subname_record_address(&PROGRAM, &slot(&JEF), &BLOG_SUB)),
                reg_actor(subname_page_address(&PROGRAM, &slot(&JEF), &BLOG_SUB)),
                reg_actor(settings_address(&PROGRAM)),
            ]),
            "upgrade 2: settings joins the paid LEZ BuySubname's actors (NamesPay does not)"
        );
    }
}

/// Deposits from the deposit era come back in LEZ on `Release` while token pay is on: the
/// refund reads neither settings nor NamesPay.
#[test]
fn deposit_era_refunds_still_pay_out_in_lez_while_token_pay_is_on() {
    let mut chain = Chain::default();
    chain.configure_deposits(CAROL);
    chain.register_with_deposit(&JEF, ALICE, DEPOSITS[0], NOW);
    chain.run(
        vec![meta(settings_address(&PROGRAM), false), meta(CAROL, true)],
        Instruction::Configure {
            admin: CAROL,
            treasury: BOB,
            prices: PRICES,
            mode: MODE_FEE,
            deposits: DEPOSITS,
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: PROGRAM,
            premium_start: 0,
            nft_program: NFT_PROGRAM,
        },
    );
    chain.definitions.insert(NAMES_DEF);
    chain.set_token_pay(CAROL, route(), true);
    assert_eq!(chain.settings().expect("configured").mode, MODE_TOKEN);
    chain.transfers.clear();
    chain.run(on_release(&JEF, ALICE, DEPOSITS[0]), Instruction::Release { id: slot(&JEF), refund: DEPOSITS[0] });
    assert_eq!(chain.transfers, vec![(deposit_address(&PROGRAM, &slot(&JEF)), ALICE, DEPOSITS[0])]);
    assert!(chain.token_moves.is_empty());
    assert!(chain.record(&JEF).is_none());
    assert!(!chain.touched.contains(&reg_actor(names_pay_address(&PROGRAM))));
}


// ── Token pay: private payers (`PayFrom`) ───────────────────────────────

/// `owner` holds `amount` of `definition` in its own token actor (as a private account does).
fn own_holding(chain: &mut Chain, owner: AccountId, definition: AccountId, amount: u128) {
    chain.holdings.insert(owner, MockHolding { definition, balance: amount });
}

fn paid_from(source: TokenSource, instruction: Instruction) -> Instruction {
    Instruction::PayFrom { source, instruction: Paid(Box::new(instruction)) }
}

impl Chain {
    /// `signer` registers `JEF` for a year, paying from `source`, the root also holding `extra`.
    fn register_paid_from(&mut self, signer: AccountId, source: TokenSource, fee: u128, extra: &[Actor]) {
        self.ready_commitment(&slot(&JEF), signer, NOW);
        self.run_granted(
            vec![meta(signer, true)],
            paid_from(source, register_in_names(JEF, DEFAULT_TIER, TERM_1Y, fee, NOW, route())),
            extra,
        );
    }
}

#[test]
fn a_payer_pays_from_its_own_holding_after_the_registry_reads_it() {
    let mut chain = Chain::with_token_pay();
    own_holding(&mut chain, ALICE, NAMES_DEF, NAMES_FUNDS);
    let atas = chain.names(ALICE);
    chain.token_moves.clear();
    chain.register_paid_from(ALICE, TokenSource::Own, year_price(), &[]);
    assert_eq!(chain.token_moves, vec![(ALICE, holding_of(BOB), year_price())]);
    assert_eq!(chain.holdings[&ALICE].balance, NAMES_FUNDS - year_price());
    assert_eq!(chain.names(ALICE), atas, "the ATA holding is not touched");
    assert_eq!(chain.names(BOB), year_price());
    let record = chain.record(&JEF).expect("registered");
    assert_eq!(record.owner, owner_tag(&slot(&JEF), &ALICE), "the signer owns it, as without PayFrom");
    chain.assert_nft_lockstep(&slot(&JEF));
    let want = BTreeSet::from([
        reg_actor(ALICE),
        reg_actor(record_address(&PROGRAM, &slot(&JEF))),
        reg_actor(page_address(&PROGRAM, &slot(&JEF))),
        reg_actor(settings_address(&PROGRAM)),
        reg_actor(committed(&JEF, ALICE)),
        reg_actor(names_pay_address(&PROGRAM)),
        // `Create` of the treasury's holding goes through the signer's ATA actor; the debit
        // and the read through its own token actor.
        Actor::new(ALICE, ATA_PROGRAM),
        token_actor(ALICE),
        token_actor(holding_of(BOB)),
    ]);
    assert_eq!(reached(&chain), want, "PayFrom Own RegisterWithToken");
    assert!(chain.transfers.is_empty(), "no LEZ moved");
}

#[test]
fn an_own_payment_sends_one_read_then_create_and_transfer_per_recipient() {
    let mut chain = listed_in_names(DAVE, 10_000_000);
    own_holding(&mut chain, CAROL, NAMES_DEF, NAMES_FUNDS);
    let planned = instruct(
        &input(vec![meta(CAROL, true)], &buy_in_names(10_000_000, DAVE)).receive,
        paid_from(TokenSource::Own, buy_in_names(10_000_000, DAVE)),
    );
    let token_calls: Vec<(Actor, Vec<u8>, bool)> = planned
        .sync_messages
        .iter()
        .filter(|msg| msg.to.program_account_id != PROGRAM)
        .map(|msg| (msg.to, msg.message.to_vec(), msg.grants.contains(&msg.to)))
        .collect();
    let create = |owner| {
        to_bytes(&AtaMessage::Create { token_program_id: TOKEN_PROGRAM, owner, definition: NAMES_DEF })
    };
    let transfer = |owner, amount| to_bytes(&TokenMessage::Transfer { to: holding_of(owner), amount });
    let (seller, cut) = sale_split(10_000_000);
    assert_eq!(
        token_calls,
        vec![
            (token_actor(CAROL), to_bytes(&TokenMessage::ReadState), false),
            (Actor::new(CAROL, ATA_PROGRAM), create(DAVE), false),
            (token_actor(CAROL), transfer(DAVE, seller), true),
            (Actor::new(CAROL, ATA_PROGRAM), create(BOB), false),
            (token_actor(CAROL), transfer(BOB, cut), true),
        ]
    );
    chain.run(vec![meta(CAROL, true)], paid_from(TokenSource::Own, buy_in_names(10_000_000, DAVE)));
    assert_eq!(chain.token_moves, vec![(CAROL, holding_of(DAVE), seller), (CAROL, holding_of(BOB), cut)]);
    assert_eq!(chain.record(&JEF).expect("bought").owner, owner_tag(&slot(&JEF), &CAROL));
}

#[test]
fn the_default_source_is_the_signers_ata_byte_for_byte() {
    let plain = input(vec![meta(CAROL, true)], &buy_in_names(10_000_000, DAVE)).receive;
    let without = instruct(&plain, buy_in_names(10_000_000, DAVE));
    let with = instruct(&plain, paid_from(TokenSource::Ata { payer: CAROL }, buy_in_names(10_000_000, DAVE)));
    assert_eq!(without.sync_messages, with.sync_messages);
    assert_eq!(to_bytes(&without.events), to_bytes(&with.events));
    assert_eq!(without.post_state, with.post_state);
}

#[test]
#[should_panic(expected = "the paying holding holds another token: pay from a holding of the registry's token")]
fn paying_from_an_own_holding_of_another_token_is_refused() {
    let mut chain = Chain::with_token_pay();
    own_holding(&mut chain, ALICE, OTHER_DEF, NAMES_FUNDS);
    chain.fund(BOB, 0);
    // The treasury's holding would refuse the credit too; the registry refuses first.
    chain.register_paid_from(ALICE, TokenSource::Own, year_price(), &[]);
}

#[test]
#[should_panic(expected = "the payer holds no token")]
fn paying_from_an_own_holding_that_does_not_exist_is_refused() {
    let mut chain = Chain::with_token_pay();
    chain.register_paid_from(ALICE, TokenSource::Own, year_price(), &[]);
}

#[test]
#[should_panic(expected = "sender holding must authorize the transfer")]
fn an_own_payment_needs_the_grant_over_the_payers_token_actor() {
    let mut chain = Chain::with_token_pay();
    own_holding(&mut chain, ALICE, NAMES_DEF, NAMES_FUNDS);
    chain.ready_commitment(&slot(&JEF), ALICE, NOW);
    let mut plan_in = input(vec![meta(ALICE, true)], &Instruction::SetPrimary { name: String::new() });
    plan_in.receive.grants.remove(&token_actor(ALICE));
    let response = instruct(
        &plan_in.receive,
        paid_from(TokenSource::Own, register_in_names(JEF, DEFAULT_TIER, TERM_1Y, year_price(), NOW, route())),
    );
    chain.dispatch_messages(reg_actor(ALICE), response.sync_messages);
}

#[test]
fn a_free_registration_from_an_own_holding_reads_and_moves_nothing() {
    let mut chain = Chain::with_token_pay();
    chain.token_moves.clear();
    // The treasury registers for itself: owed nothing, so no holding is needed.
    chain.register_paid_from(BOB, TokenSource::Own, 0, &[]);
    assert!(chain.token_moves.is_empty());
    assert!(!chain.touched.contains(&token_actor(BOB)));
    assert_eq!(chain.record(&JEF).expect("registered").owner, owner_tag(&slot(&JEF), &BOB));
}

#[test]
fn renewing_buying_and_buying_a_subname_pay_from_an_own_holding_too() {
    let mut chain = Chain::with_token_pay();
    chain.register_in_names(&JEF, DEFAULT_TIER, ALICE, TERM_1Y, year_price(), NOW);
    let s = slot(&JEF);
    own_holding(&mut chain, DAVE, NAMES_DEF, NAMES_FUNDS);
    chain.token_moves.clear();
    chain.run(
        vec![meta(DAVE, true)],
        paid_from(
            TokenSource::Own,
            Instruction::RenewWithToken { id: s, term: TERM_1Y, fee: year_price(), now: NOW, route: route() },
        ),
    );
    assert_eq!(chain.token_moves, vec![(DAVE, holding_of(BOB), year_price())]);

    chain.run(
        vec![meta(ALICE, true)],
        Instruction::SetSubnameSale { id: s, sale: Some(SubnameSale { price: 500_000, payout: CAROL }) },
    );
    chain.commit_subname(&s, &BLOG_SUB, DAVE, NOW + 3, true);
    chain.token_moves.clear();
    chain.run_exactly(
        vec![meta(DAVE, true)],
        paid_from(
            TokenSource::Own,
            Instruction::BuySubnameWithToken {
                parent_id: s,
                sub_id: BLOG_SUB,
                sealed: Vec::new(),
                price: 500_000,
                payout: Some(CAROL),
                now: NOW + 3 + PUBLIC_MIN_COMMIT_AGE_MS,
                secret: SECRET,
                route: route(),
            },
        ),
    );
    assert_eq!(chain.token_moves, vec![(DAVE, holding_of(CAROL), 500_000)]);
    assert_eq!(chain.subname(&s, &BLOG_SUB).expect("bought").owner, owner_tag(&BLOG_SUB, &DAVE));
}

#[test]
fn a_payer_signing_too_pays_from_its_ata_for_the_signer_who_owns_the_name() {
    let mut chain = Chain::with_token_pay();
    let (alice0, dave0) = (chain.names(ALICE), chain.names(DAVE));
    chain.token_moves.clear();
    let dave_pays = TokenSource::Ata { payer: DAVE };
    // Without DAVE's signature the root holds no grant over DAVE's ATA actor.
    let mut unsigned = chain.clone();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unsigned.register_paid_from(ALICE, dave_pays, year_price(), &[]);
    }));
    assert!(
        refused.as_ref().is_err_and(|panic| panic_message(panic).contains("ATA owner must authorize spending")),
        "{:?}",
        refused.map_err(|panic| panic_message(&panic))
    );
    chain.register_paid_from(ALICE, dave_pays, year_price(), &[Actor::new(DAVE, ATA_PROGRAM)]);
    assert_eq!(chain.token_moves, vec![(holding_of(DAVE), holding_of(BOB), year_price())]);
    assert_eq!((chain.names(ALICE), chain.names(DAVE)), (alice0, dave0 - year_price()));
    assert_eq!(chain.record(&JEF).expect("registered").owner, owner_tag(&slot(&JEF), &ALICE));
    assert!(chain.touched.contains(&Actor::new(DAVE, ATA_PROGRAM)));
}

#[test]
fn pay_from_carries_only_the_four_token_instructions_once() {
    let chain = Chain::with_token_pay();
    let refusal = |instruction: Instruction| {
        let mut attempt = chain.clone();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            attempt.run_exactly(vec![meta(ALICE, true)], paid_from(TokenSource::Own, instruction));
        }))
        .expect_err("refused");
        panic_message(&panic)
    };
    let carries = "PayFrom carries RegisterWithToken, RenewWithToken, BuyWithToken or BuySubnameWithToken";
    assert_eq!(refusal(Instruction::SetPrimary { name: "jef".into() }), carries);
    assert_eq!(
        refusal(paid_from(TokenSource::Own, register_in_names(JEF, DEFAULT_TIER, TERM_1Y, 1, NOW, route()))),
        carries
    );
}

#[test]
fn a_holding_reply_only_ever_checks_the_payers_own_token_actor() {
    let state = to_bytes(&TokenState::Holding { definition_id: NAMES_DEF, balance: 5 });
    let reply = to_bytes(&StateReply { state: state.clone().into() });
    assert_eq!(state.len(), 49);
    assert_eq!(reply[0], 49, "a reply starts with its state's length");
    assert!(borsh::from_slice::<Message>(&reply).is_err(), "a holding reply is no registry message");
    let reply_from = |from: Actor| ReceiveInput {
        receiver: reg_actor(ALICE),
        from: Some(from),
        grants: BTreeSet::new(),
        pre_state: Default::default(),
        message: reply.clone().into(),
    };
    let checked = receive(&reply_from(token_actor(ALICE)));
    assert_eq!(
        checked.sync_messages,
        vec![effect(
            names_pay_address(&PROGRAM),
            &PROGRAM,
            Effect::RequireTokenHolding { token_program: TOKEN_PROGRAM, definition: NAMES_DEF },
        )]
    );
    assert_eq!(checked.post_state, None, "the reply keeps the signer's actor as it is");
    for stranger in [token_actor(BOB), reg_actor(ALICE)] {
        let panic = std::panic::catch_unwind(|| receive(&reply_from(stranger)).sync_messages.len())
            .expect_err("refused");
        assert_eq!(panic_message(&panic), "a token holding reply comes from the payer's own token actor");
    }
    // NamesPay refuses another token program as well as another token.
    let mut chain = Chain::with_token_pay();
    own_holding(&mut chain, ALICE, NAMES_DEF, 1);
    let names_pay = chain.data(&names_pay_address(&PROGRAM)).to_vec();
    names_pay::require_holding(&names_pay, &TOKEN_PROGRAM, &NAMES_DEF);
    let wrong_program = std::panic::catch_unwind(|| {
        names_pay::require_holding(&names_pay, &ATA_PROGRAM, &NAMES_DEF);
    })
    .expect_err("refused");
    assert_eq!(panic_message(&wrong_program), "the paying holding is not the route's token program's");
}

#[test]
fn pay_from_encodings_match_the_specification() {
    let hex = |bytes: Vec<u8>| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let renew = Instruction::RenewWithToken { id: [0x11; 32], term: 1, fee: 7, now: NOW, route: route() };
    let inner = hex(to_bytes(&renew));
    assert_eq!(hex(to_bytes(&paid_from(TokenSource::Own, renew.clone()))), format!("2200{inner}"));
    assert_eq!(
        hex(to_bytes(&paid_from(TokenSource::Ata { payer: AccountId::new([0x02; 32]) }, renew))),
        format!("2201{}{inner}", "02".repeat(32))
    );
    assert_eq!(
        hex(to_bytes(&TokenMessage::Transfer { to: AccountId::new([0x03; 32]), amount: 100_000 })),
        format!("02{}a0860100000000000000000000000000", "03".repeat(32))
    );
    assert_eq!(hex(to_bytes(&TokenMessage::ReadState)), "06");
    assert_eq!(
        hex(to_bytes(&TokenState::Holding { definition_id: AccountId::new([0x4e; 32]), balance: 9 })),
        format!("01{}09000000000000000000000000000000", "4e".repeat(32))
    );
}

#[test]
fn holding_reply_refuses_a_definition_an_empty_actor_or_invalid_state() {
    let reply_for = |state: Vec<u8>| ReceiveInput {
        receiver: reg_actor(ALICE),
        from: Some(token_actor(ALICE)),
        grants: BTreeSet::new(),
        pre_state: Default::default(),
        message: to_bytes(&StateReply { state: state.into() }).into(),
    };
    let definition = to_bytes(&TokenState::Definition {
        name: "Names".into(),
        total_supply: 1_000_000,
        authority: None,
    });
    for (state, expected) in [
        (definition, "is a token definition, not a holding"),
        (Vec::new(), "the payer holds no token"),
        (vec![0xff; 8], "the payer's token actor's state did not decode"),
    ] {
        let panic = std::panic::catch_unwind(|| receive(&reply_for(state)).sync_messages.len())
            .expect_err("refused");
        let message = panic_message(&panic);
        assert!(message.contains(expected), "got: {message}");
    }
}

#[test]
fn paying_from_another_accounts_ata_without_its_grant_is_refused_and_registers_nothing() {
    let mut chain = Chain::with_token_pay();
    let dave0 = chain.names(DAVE);
    chain.token_moves.clear();
    chain.ready_commitment(&slot(&JEF), ALICE, NOW);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        chain.run_exactly(
            vec![meta(ALICE, true)],
            paid_from(
                TokenSource::Ata { payer: DAVE },
                register_in_names(JEF, DEFAULT_TIER, TERM_1Y, year_price(), NOW, route()),
            ),
        );
    }))
    .expect_err("refused without DAVE's ATA grant");
    let message = panic_message(&refused);
    assert!(message.contains("ATA owner must authorize spending"), "{message}");
    assert!(chain.record(&JEF).is_none(), "the name must not be registered");
    assert_eq!(chain.names(DAVE), dave0, "DAVE's balance must not change");
    assert!(chain.token_moves.is_empty(), "no tokens moved");
}

#[test]
fn pay_from_refuses_nesting_and_non_token_instructions_at_decode() {
    let s = slot(&JEF);
    let valid_inner = [
        register_in_names(JEF, DEFAULT_TIER, TERM_1Y, year_price(), NOW, route()),
        Instruction::RenewWithToken { id: s, term: TERM_1Y, fee: year_price(), now: NOW, route: route() },
        Instruction::BuyWithToken { id: s, price: 10_000_000, pay_to: DAVE, expected_nonce: 1, now: NOW, route: route() },
        Instruction::BuySubnameWithToken {
            parent_id: s,
            sub_id: BLOG_SUB,
            sealed: vec![0xaa, 0xbb],
            price: 500_000,
            payout: Some(DAVE),
            now: NOW,
            secret: SECRET,
            route: route(),
        },
    ];
    for source in [TokenSource::Own, TokenSource::Ata { payer: DAVE }] {
        for inner in valid_inner.clone() {
            let msg = Message::Instruction(paid_from(source, inner));
            let decoded: Message = borsh::from_slice(&to_bytes(&msg)).expect("valid PayFrom decodes");
            assert_eq!(decoded, msg);
        }
    }

    let renew = Instruction::RenewWithToken { id: [0x11; 32], term: 1, fee: 7, now: NOW, route: route() };
    let nested = to_bytes(&Message::Instruction(paid_from(
        TokenSource::Own,
        paid_from(TokenSource::Own, renew),
    )));
    assert_eq!(&nested[..6], &[0x00, 0x22, 0x00, 0x22, 0x00, 0x1f]);
    let err = borsh::from_slice::<Message>(&nested).expect_err("nested PayFrom must fail to decode");
    assert_eq!(err.kind(), borsh::io::ErrorKind::InvalidData);
    assert_eq!(
        borsh::from_slice::<Instruction>(&nested[1..])
            .expect_err("nested PayFrom instruction must fail to decode")
            .kind(),
        borsh::io::ErrorKind::InvalidData
    );

    let mut deep = Vec::with_capacity(1 + 2 * 100_000);
    deep.push(0x00);
    for _ in 0..100_000 {
        deep.extend_from_slice(&[0x22, 0x00]);
    }
    let err = borsh::from_slice::<Message>(&deep)
        .expect_err("100,000x 22 00 must fail to decode without crashing");
    assert_eq!(err.kind(), borsh::io::ErrorKind::InvalidData);
    assert!(borsh::from_slice::<Message>(&deep[1..]).is_err());
    assert_eq!(
        borsh::from_slice::<Instruction>(&deep[1..])
            .expect_err("100,000x 22 00 instruction must fail to decode")
            .kind(),
        borsh::io::ErrorKind::InvalidData
    );

    for source in [TokenSource::Own, TokenSource::Ata { payer: DAVE }] {
        let non_token = to_bytes(&Message::Instruction(paid_from(
            source,
            Instruction::SetPrimary { name: "jef".into() },
        )));
        let err = borsh::from_slice::<Message>(&non_token)
            .expect_err("wrapped SetPrimary must fail to decode");
        assert_eq!(err.kind(), borsh::io::ErrorKind::InvalidData);
    }
}
