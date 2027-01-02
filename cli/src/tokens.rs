//! Fungible tokens: `names token …` and the module's `names module token …` requests.
//!
//! No official token program runs on LEZ 0.4 yet (`docs/wallet/TOKENS.md`). Everything
//! program-specific sits behind [`TokenCodec`]: how a transfer, a mint and a new token are
//! encoded and which accounts each one reaches, and how holdings, definitions and pending
//! credits decode. [`PrototypeCodec`] speaks the prototype in `wallet-tokens/`; the official
//! program, when it lands, is one more implementation and a `--token-codec` value. The
//! program's account ID is never built in: it comes from `--token-program`
//! (`NAMES_TOKEN_PROGRAM`) or `token_program` in `names.json`.
//!
//! The wallet plumbing is the native token's: the sender's actor of the token program sends
//! the message, a recipient this wallet can witness is declared and credited in the same
//! transaction, and someone else's private account (a name's receiving keys) gets a pending
//! credit that its wallet takes with `names token receive`. The LEZ wallet's sweep only
//! takes native credits, so token credits need that explicit step.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, anyhow, bail};
use clap::Subcommand;
use common::HashType;
use lee::{privacy_preserving_transaction::circuit::ProgramCatalog, program::Program};
use lee_core::{
    NullifierPublicKey, PrivateAccountKind,
    account::AccountId,
    encryption::ViewingPublicKey,
    program::PdaSeed,
};
use wallet::{AccountIdentity, AccountMention, AsyncDelivery, WalletSequencerClient as _};

use crate::{Client, gas_limit_for, load_defaults, parse_account, parse_name};
use crate::Unapplied as _;

/// Balance per token definition.
pub type Holdings = BTreeMap<AccountId, u128>;

/// What a token definition says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub supply: u128,
    /// Who may mint more; `None` is a fixed supply.
    pub authority: Option<AccountId>,
}

/// How a call reaches an account, in the order the transaction declares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The root: the message goes to this account's actor, which must authorize it.
    Signer(AccountId),
    /// Declared so the call can reach it; it does not authorize anything.
    Reached(AccountId),
    /// Credited by the call: in the same transaction when this wallet can witness it,
    /// otherwise later, as a pending credit.
    Credited(AccountId),
}

/// A token program call: the message and the accounts it reaches, the root first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub message: Vec<u8>,
    pub roles: Vec<Role>,
}

/// Everything about a token program that differs between programs. The wallet side
/// (accounts, proving, pending credits) stays the same as long as the program keeps the
/// native token's shape: holdings in the holder's own actor, credits as async messages.
pub trait TokenCodec {
    /// Move `amount` of `definition` from `from`, which signs, to `to`.
    fn transfer(&self, definition: AccountId, from: AccountId, to: AccountId, amount: u128)
    -> Call;
    /// Mint `amount` of `definition` to `to`, signed by `authority`.
    fn mint(
        &self,
        definition: AccountId,
        authority: AccountId,
        to: AccountId,
        amount: u128,
    ) -> Call;
    /// Create a token at the new account `definition`, which signs, with `supply` credited
    /// to `supply_to`; `authority` may mint more.
    fn create(
        &self,
        definition: AccountId,
        name: &str,
        supply: u128,
        authority: Option<AccountId>,
        supply_to: AccountId,
    ) -> Call;
    /// What an account holds, from its state under the program. Empty state holds nothing;
    /// so does a definition.
    fn holdings(&self, state: &[u8]) -> Result<Holdings>;
    /// The definition an account's state holds, if it is one.
    fn definition(&self, state: &[u8]) -> Option<Definition>;
    /// The definition and amount a pending message credits, if it is a credit.
    fn credit(&self, message: &[u8]) -> Option<(AccountId, u128)>;
    /// Longest token name, in bytes.
    fn max_name_len(&self) -> usize;
    /// Most token kinds one account may hold, if the program caps it.
    fn max_holdings(&self) -> Option<usize>;
    /// Whether a credit to an account the wallet can't read first (someone else's private
    /// receiving keys, a name's) is taken in whatever that account holds. The canonical program
    /// credits only an existing holding of the same token, so a send there could leave tokens no
    /// one can take in: refused (Names 0.21 round 6).
    fn credits_unread_recipients(&self) -> bool {
        true
    }
}

/// The prototype program in `wallet-tokens/` (wire format in `docs/wallet/TOKENS.md`).
pub struct PrototypeCodec;

impl TokenCodec for PrototypeCodec {
    fn transfer(
        &self,
        definition: AccountId,
        from: AccountId,
        to: AccountId,
        amount: u128,
    ) -> Call {
        Call {
            message: encode(&token_core::Message::Transfer {
                definition,
                to,
                amount,
            }),
            roles: vec![Role::Signer(from), Role::Credited(to)],
        }
    }

    fn mint(
        &self,
        definition: AccountId,
        authority: AccountId,
        to: AccountId,
        amount: u128,
    ) -> Call {
        // Sent to the authority's own actor, which forwards it to the definition; a
        // definition that is its own authority takes it directly.
        let mut roles = vec![Role::Signer(authority)];
        if definition != authority {
            roles.push(Role::Reached(definition));
        }
        roles.push(Role::Credited(to));
        Call {
            message: encode(&token_core::Message::Mint {
                definition,
                to,
                amount,
            }),
            roles,
        }
    }

    fn create(
        &self,
        definition: AccountId,
        name: &str,
        supply: u128,
        authority: Option<AccountId>,
        supply_to: AccountId,
    ) -> Call {
        Call {
            message: encode(&token_core::Message::NewFungibleDefinition {
                name: name.to_owned(),
                total_supply: supply,
                mint_authority: authority,
                supply_to,
            }),
            roles: vec![Role::Signer(definition), Role::Credited(supply_to)],
        }
    }

    fn holdings(&self, state: &[u8]) -> Result<Holdings> {
        match token_core::TokenState::decode(state) {
            Some(token_core::TokenState::Holdings(holdings)) => Ok(holdings),
            Some(token_core::TokenState::Definition(_)) => Ok(Holdings::new()),
            None => bail!("the account holds state the token program does not write"),
        }
    }

    fn definition(&self, state: &[u8]) -> Option<Definition> {
        match token_core::TokenState::decode(state)? {
            token_core::TokenState::Definition(token_core::TokenDefinition::Fungible {
                name,
                total_supply,
                authority,
                ..
            }) => Some(Definition {
                name,
                supply: total_supply,
                authority,
            }),
            token_core::TokenState::Holdings(_) => None,
        }
    }

    fn credit(&self, message: &[u8]) -> Option<(AccountId, u128)> {
        match borsh::from_slice(message).ok()? {
            token_core::Message::Credit { definition, amount } => Some((definition, amount)),
            _ => None,
        }
    }

    fn max_name_len(&self) -> usize {
        token_core::MAX_NAME_LEN
    }

    fn max_holdings(&self) -> Option<usize> {
        Some(token_core::MAX_HOLDINGS)
    }
}

fn encode(message: &token_core::Message) -> Vec<u8> {
    borsh::to_vec(message).expect("a token message serializes")
}

/// The RFP-022 bridge's token program (rfp-022 `lez-bridge/token/src/lib.rs`), which holds the
/// wrapped tokens on the bridge test network. Its messages, holdings and credits are the
/// prototype's byte for byte (Transfer is tag 0, Credit tag 5, the same fields), but since the
/// bridge's 2026-11-14 fixes a definition's authority is typed, `Option<Authority>` with
/// `Authority::Account(id)` or `Authority::Program(id)`, one byte longer than the prototype's
/// `Option<AccountId>`: read with the prototype's types, a wrapped token's definition has a byte
/// left over and is no token at all. So this codec reads definitions in the bridge's layout and
/// writes a new token's authority as `Authority::Account`.
pub struct BridgeCodec;

/// The bridge token program's own layouts, where they differ from the prototype's.
mod bridge_wire {
    use borsh::{BorshDeserialize, BorshSerialize};
    use lee_core::account::AccountId;
    use std::collections::BTreeMap;

    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum Authority {
        Account(AccountId),
        Program(AccountId),
    }

    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum Definition {
        Fungible { name: String, total_supply: u128, metadata_id: Option<AccountId>, authority: Option<Authority> },
    }

    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum State {
        Holdings(BTreeMap<AccountId, u128>),
        Definition(Definition),
    }

    /// The first two messages, in the program's order (the tag byte is the variant index).
    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum Message {
        Transfer { definition: AccountId, to: AccountId, amount: u128 },
        NewFungibleDefinition { name: String, total_supply: u128, mint_authority: Option<Authority>, supply_to: AccountId },
    }

    /// An actor state; empty is no holdings, anything else must be read whole.
    pub fn decode(data: &[u8]) -> Option<State> {
        if data.is_empty() {
            return Some(State::Holdings(BTreeMap::new()));
        }
        borsh::from_slice(data).ok()
    }
}

impl TokenCodec for BridgeCodec {
    fn transfer(&self, definition: AccountId, from: AccountId, to: AccountId, amount: u128) -> Call {
        PrototypeCodec.transfer(definition, from, to, amount)
    }

    fn mint(&self, definition: AccountId, authority: AccountId, to: AccountId, amount: u128) -> Call {
        // An account authority mints as in the prototype; a program's mint is the program's.
        PrototypeCodec.mint(definition, authority, to, amount)
    }

    fn create(&self, definition: AccountId, name: &str, supply: u128, authority: Option<AccountId>, supply_to: AccountId) -> Call {
        let message = bridge_wire::Message::NewFungibleDefinition {
            name: name.to_owned(),
            total_supply: supply,
            mint_authority: authority.map(bridge_wire::Authority::Account),
            supply_to,
        };
        Call {
            message: borsh::to_vec(&message).expect("a token message serializes"),
            roles: vec![Role::Signer(definition), Role::Credited(supply_to)],
        }
    }

    fn holdings(&self, state: &[u8]) -> Result<Holdings> {
        match bridge_wire::decode(state) {
            Some(bridge_wire::State::Holdings(holdings)) => Ok(holdings),
            Some(bridge_wire::State::Definition(_)) => Ok(Holdings::new()),
            None => bail!("the account holds state the token program does not write"),
        }
    }

    fn definition(&self, state: &[u8]) -> Option<Definition> {
        match bridge_wire::decode(state)? {
            bridge_wire::State::Definition(bridge_wire::Definition::Fungible { name, total_supply, authority, .. }) => Some(Definition {
                name,
                supply: total_supply,
                // Only an account authority is one this wallet could sign for; a program's
                // (the bridge's, for every wrapped token) mints through that program alone.
                authority: match authority {
                    Some(bridge_wire::Authority::Account(id)) => Some(id),
                    _ => None,
                },
            }),
            bridge_wire::State::Holdings(_) => None,
        }
    }

    fn credit(&self, message: &[u8]) -> Option<(AccountId, u128)> {
        PrototypeCodec.credit(message)
    }

    fn max_name_len(&self) -> usize {
        token_core::MAX_NAME_LEN
    }

    fn max_holdings(&self) -> Option<usize> {
        Some(token_core::MAX_HOLDINGS)
    }
}

/// The network's canonical token program (logos-blockchain/lez-programs `token`, the copy Vest
/// vendors), which the network profile names as `programs.token` (Names 0.21 round 6, R6-3):
/// chosen for that program by [`Tokens::select_on`]. Its layouts are not the prototype's: an
/// account's actor under it holds ONE holding, `TokenState::Holding { definition_id, balance }`
/// (tag 1), or a definition (tag 0), read with [`crate::public_effects::canonical_holding`] and
/// [`crate::public_effects::canonical_definition`]; a credit is `Internal::IncreaseBalance
/// { definition, amount }`.
///
/// Its messages follow the canonical `Message` order (`canonical_wire`). Transfer is
/// `{to, amount}`: the sender's holding knows its token, and `Client::token_send` has checked the
/// sender holds the chosen one. Create and mint are written as the enum says but are untried
/// against the program (a new token's supply holding must authorize too, which this create
/// doesn't arrange): a public one fails in its trial run before anything is sent.
pub struct CanonicalCodec;

/// The canonical token program's messages, in its order (the tag byte is the variant index).
mod canonical_wire {
    use borsh::{BorshDeserialize, BorshSerialize};
    use lee_core::account::AccountId;

    // Every variant up to the last one written stays, so each tag is its index.
    #[allow(dead_code)]
    #[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub enum Message {
        NewDefinition { name: String, total_supply: u128, mint_authority: Option<AccountId>, holding: AccountId },
        InitializeHolding { definition: AccountId },
        Transfer { to: AccountId, amount: u128 },
        Burn { amount: u128 },
        Mint { definition: AccountId, to: AccountId, amount: u128 },
    }
}

/// Longest token name the canonical program takes (`token_core::MAX_NAME_LEN` there).
const CANONICAL_MAX_NAME_LEN: usize = 64;

/// A canonical definition's mint authority: the `Option<AccountId>` after its name and supply
/// (`canonical_definition` has checked the layout).
fn canonical_authority(state: &[u8]) -> Option<AccountId> {
    let len = usize::try_from(u32::from_le_bytes(<[u8; 4]>::try_from(state.get(1..5)?).ok()?)).ok()?;
    let rest = state.get(5_usize.checked_add(len)?..)?;
    if rest.len() == 49 && rest[16] == 1 {
        return Some(AccountId::new(<[u8; 32]>::try_from(&rest[17..49]).ok()?));
    }
    None
}

impl TokenCodec for CanonicalCodec {
    fn transfer(&self, _definition: AccountId, from: AccountId, to: AccountId, amount: u128) -> Call {
        Call {
            message: borsh::to_vec(&canonical_wire::Message::Transfer { to, amount }).expect("a token message serializes"),
            roles: vec![Role::Signer(from), Role::Credited(to)],
        }
    }

    fn mint(&self, definition: AccountId, authority: AccountId, to: AccountId, amount: u128) -> Call {
        // Routed as the prototype's: to the definition when it is its own authority, else to the
        // authority's actor, which forwards it.
        let mut roles = vec![Role::Signer(authority)];
        if definition != authority {
            roles.push(Role::Reached(definition));
        }
        roles.push(Role::Credited(to));
        Call {
            message: borsh::to_vec(&canonical_wire::Message::Mint { definition, to, amount }).expect("a token message serializes"),
            roles,
        }
    }

    fn create(&self, definition: AccountId, name: &str, supply: u128, authority: Option<AccountId>, supply_to: AccountId) -> Call {
        let message = canonical_wire::Message::NewDefinition {
            name: name.to_owned(),
            total_supply: supply,
            mint_authority: authority,
            holding: supply_to,
        };
        Call {
            message: borsh::to_vec(&message).expect("a token message serializes"),
            roles: vec![Role::Signer(definition), Role::Credited(supply_to)],
        }
    }

    fn holdings(&self, state: &[u8]) -> Result<Holdings> {
        if state.is_empty() {
            return Ok(Holdings::new());
        }
        if let Some((definition, balance)) = crate::public_effects::canonical_holding(state) {
            return Ok(Holdings::from([(definition, balance)]));
        }
        if crate::public_effects::canonical_definition(state).is_some() {
            return Ok(Holdings::new());
        }
        bail!("the account holds state the token program does not write")
    }

    fn definition(&self, state: &[u8]) -> Option<Definition> {
        let (name, supply) = crate::public_effects::canonical_definition(state)?;
        Some(Definition { name, supply, authority: canonical_authority(state) })
    }

    fn credit(&self, message: &[u8]) -> Option<(AccountId, u128)> {
        crate::public_effects::increase_balance(message)
    }

    fn max_name_len(&self) -> usize {
        CANONICAL_MAX_NAME_LEN
    }

    fn max_holdings(&self) -> Option<usize> {
        // One holding per account's actor: a recipient holding another token can't take this one.
        Some(1)
    }

    fn credits_unread_recipients(&self) -> bool {
        false
    }
}

/// Logos's official LEZ v0.4.1 fungible token program (`official_token_core`, pinned to the
/// deployed `lez-programs` commit `1a549ea9ef0044ca08f8b4926b85b28bdaf93010`).
///
/// Uses `official_token_core`'s own `Message`, `TokenState`, and `Internal` Borsh types
/// directly rather than hand-written wire mirrors.
pub struct OfficialCodec;

impl TokenCodec for OfficialCodec {
    fn transfer(
        &self,
        _definition: AccountId,
        from: AccountId,
        to: AccountId,
        amount: u128,
    ) -> Call {
        Call {
            message: borsh::to_vec(&official_token_core::Message::Transfer { to, amount })
                .expect("a token message serializes"),
            roles: vec![Role::Signer(from), Role::Credited(to)],
        }
    }

    fn mint(
        &self,
        definition: AccountId,
        authority: AccountId,
        to: AccountId,
        amount: u128,
    ) -> Call {
        let mut roles = vec![Role::Signer(authority)];
        if definition != authority {
            roles.push(Role::Reached(definition));
        }
        roles.push(Role::Credited(to));
        Call {
            message: borsh::to_vec(&official_token_core::Message::Mint {
                definition,
                to,
                amount,
            })
            .expect("a token message serializes"),
            roles,
        }
    }

    fn create(
        &self,
        definition: AccountId,
        name: &str,
        supply: u128,
        authority: Option<AccountId>,
        supply_to: AccountId,
    ) -> Call {
        let message = official_token_core::Message::NewDefinition {
            name: name.to_owned(),
            total_supply: supply,
            mint_authority: authority,
            holding: supply_to,
        };
        Call {
            message: borsh::to_vec(&message).expect("a token message serializes"),
            roles: vec![Role::Signer(definition), Role::Credited(supply_to)],
        }
    }

    fn holdings(&self, state: &[u8]) -> Result<Holdings> {
        if state.is_empty() {
            return Ok(Holdings::new());
        }
        match borsh::from_slice::<official_token_core::TokenState>(state) {
            Ok(official_token_core::TokenState::Holding(holding)) => {
                Ok(Holdings::from([(holding.definition_id, holding.balance)]))
            }
            Ok(official_token_core::TokenState::Definition(_)) => Ok(Holdings::new()),
            Err(_) => bail!("the account holds state the token program does not write"),
        }
    }

    fn definition(&self, state: &[u8]) -> Option<Definition> {
        if state.is_empty() {
            return None;
        }
        match borsh::from_slice::<official_token_core::TokenState>(state).ok()? {
            official_token_core::TokenState::Definition(def) => Some(Definition {
                name: def.name,
                supply: def.total_supply,
                authority: def.authority,
            }),
            official_token_core::TokenState::Holding(_) => None,
        }
    }

    fn credit(&self, message: &[u8]) -> Option<(AccountId, u128)> {
        match borsh::from_slice::<official_token_core::Internal>(message).ok()? {
            official_token_core::Internal::IncreaseBalance { definition, amount } => {
                Some((definition, amount))
            }
            _ => None,
        }
    }

    fn max_name_len(&self) -> usize {
        official_token_core::MAX_NAME_LEN
    }

    fn max_holdings(&self) -> Option<usize> {
        Some(1)
    }

    fn credits_unread_recipients(&self) -> bool {
        false
    }
}

/// The cycles a public token transfer is sent with when it can't be tried here first (a bare
/// build). NOT MEASURED for the bridge's token program: a generous guess (registry calls measure
/// 20k-180k); `unchecked_limit` triples it. Measure with a dry run of a tool that can run programs
/// (`fee: … (gas: N cycles …)`) and set it to about that.
pub const UNCHECKED_TOKEN_CYCLES: u64 = 200_000;

/// How long, in all, one send waits for its preparing steps (the token account's set-up, the
/// top-up from the receive address, the recipient's receive address) after their first wait
/// ended. They move nothing out of the wallet, so waiting is safe; the transfer is sent only
/// once they are in a block. 20 minutes: a wait begun just under it can run 10 more, the
/// transfer's own wait is at most 10, and the module stops a wallet job after 45
/// (`cli::JOB_PATIENCE`).
pub(crate) const PREP_WAIT_S: u64 = 20 * 60;
/// The most a token step ran on the testnet, with room (a receive address's creation: 58,052
/// cycles, 12 Dec 2026). What an earlier step is taken to pay when a send's fees are checked.
pub(crate) const TOKEN_STEP_PAID_CYCLES: u64 = 60_000;
/// A token step's message, in bytes (the top-up's; the transfer's is 49).
pub(crate) const TOKEN_STEP_BYTES: usize = 113;

/// Fallback cycle estimate for multi-program faucet claims on bare builds without r0vm.
pub const UNCHECKED_FAUCET_CYCLES: u64 = 400_000;

/// The codecs `--token-codec` may name.
pub const CODECS: [&str; 4] = ["prototype", "bridge", "canonical", "official"];

/// `--token-codec`'s default.
pub const DEFAULT_CODEC: &str = "prototype";

fn codec(name: &str) -> Result<Box<dyn TokenCodec>> {
    match name {
        "prototype" => Ok(Box::new(PrototypeCodec)),
        "bridge" => Ok(Box::new(BridgeCodec)),
        "canonical" => Ok(Box::new(CanonicalCodec)),
        "official" => Ok(Box::new(OfficialCodec)),
        other => bail!(
            "no token codec called {other}; known: {}",
            CODECS.join(", ")
        ),
    }
}

/// Network programs companion to the official token program (ATA, faucet, legacy tokens).
#[derive(Debug, Clone, Default)]
pub struct TokenEnv {
    pub ata_program: Option<AccountId>,
    pub faucet_program: Option<AccountId>,
    pub legacy_tokens: Vec<AccountId>,
    /// Tokens whose scale the network profile lists, to show whole amounts.
    pub amounts: crate::amounts::Amounts,
}

/// The token program in use and how to speak to it.
pub struct Tokens {
    pub program: AccountId,
    pub codec: Box<dyn TokenCodec>,
    /// True when speaking Logos's official token program (`OfficialCodec`), enabling
    /// per-token accounts, ATA receive addresses, and automatic ATA-first funding plans.
    pub is_official: bool,
}

impl Tokens {
    /// The program from `--token-program` (or `NAMES_TOKEN_PROGRAM`), else `names.json`'s
    /// `token_program`.
    pub fn select(program: Option<AccountId>, codec_name: &str) -> Result<Self> {
        let program = match program {
            Some(program) => program,
            None => load_defaults()
                .token_program
                .as_deref()
                .map(parse_account)
                .transpose()
                .map_err(|error| anyhow!("names.json's token_program: {error}"))?
                .ok_or_else(|| {
                    anyhow!(
                        "no token program given: pass --token-program <account ID> or set NAMES_TOKEN_PROGRAM"
                    )
                })?,
        };
        Ok(Self {
            program,
            codec: codec(codec_name)?,
            is_official: codec_name == "official",
        })
    }

    /// [`Tokens::select`] on a network whose profile names `official` as its token program
    /// (`programs.token`): falls back to `official` when neither `--token-program` nor
    /// `names.json`'s `token_program` is set, and speaks `official` with [`OfficialCodec`]
    /// unless a codec other than the default was asked for.
    pub fn select_on(
        program: Option<AccountId>,
        codec_name: &str,
        official: Option<AccountId>,
    ) -> Result<Self> {
        let chosen = match program {
            Some(program) => Some(program),
            None => load_defaults()
                .token_program
                .as_deref()
                .map(parse_account)
                .transpose()
                .map_err(|error| anyhow!("names.json's token_program: {error}"))?
                .or(official),
        };
        let mut tokens = Self::select(chosen, codec_name)?;
        if codec_name == DEFAULT_CODEC && official == Some(tokens.program) {
            tokens.codec = Box::new(OfficialCodec);
            tokens.is_official = true;
        }
        Ok(tokens)
    }

    /// Like [`Tokens::select_on`], also selecting [`CanonicalCodec`] when the chosen program
    /// is one of the profile's `legacy_tokens` (e.g. `DtFUN7…`) and no explicit codec was asked.
    pub fn select_for_network(
        program: Option<AccountId>,
        codec_name: &str,
        official: Option<AccountId>,
        legacy: &[AccountId],
    ) -> Result<Self> {
        let mut tokens = Self::select_on(program, codec_name, official)?;
        if codec_name == DEFAULT_CODEC && !tokens.is_official && legacy.contains(&tokens.program) {
            tokens.codec = Box::new(CanonicalCodec);
        }
        Ok(tokens)
    }
}

/// The label for a wallet's per-token public holding account: `token:<first 8 of definition>`.
pub(crate) fn token_account_label(definition: AccountId) -> String {
    let text = definition.to_string();
    let prefix: String = text.chars().take(8).collect();
    format!("token:{prefix}")
}

/// Derive `owner`'s Associated Token Account (ATA) PDA and seed for `definition` under
/// `token_program` via `ata_core`.
pub(crate) fn derive_ata(
    ata_program: AccountId,
    token_program: AccountId,
    owner: AccountId,
    definition: AccountId,
) -> (AccountId, PdaSeed) {
    let seed = ata_core::compute_ata_seed(token_program, owner, definition);
    let account = ata_core::get_associated_token_account_id(&ata_program, &seed);
    (account, seed)
}

/// Borsh bytes of `official_token_core::Message::InitializeHolding`.
pub(crate) fn initialize_holding_message(definition: AccountId) -> Vec<u8> {
    borsh::to_vec(&official_token_core::Message::InitializeHolding { definition })
        .expect("InitializeHolding serializes")
}

/// Borsh bytes of `ata_core::Message::Create`.
pub(crate) fn ata_create_message(
    token_program_id: AccountId,
    owner: AccountId,
    definition: AccountId,
) -> Vec<u8> {
    borsh::to_vec(&ata_core::Message::Create {
        token_program_id,
        owner,
        definition,
    })
    .expect("ATA Create serializes")
}

/// Borsh bytes of `ata_core::Message::Transfer`.
pub(crate) fn ata_transfer_message(
    token_program_id: AccountId,
    definition: AccountId,
    to: AccountId,
    amount: u128,
) -> Vec<u8> {
    borsh::to_vec(&ata_core::Message::Transfer {
        token_program_id,
        definition,
        to,
        amount,
    })
    .expect("ATA Transfer serializes")
}

/// Borsh bytes of `token_mint_authority_core::Message::FaucetMint`.
pub(crate) fn faucet_mint_message(
    token_program_id: AccountId,
    definition: AccountId,
    to: AccountId,
) -> Vec<u8> {
    borsh::to_vec(&token_mint_authority_core::Message::FaucetMint {
        token_program_id,
        definition,
        to,
    })
    .expect("FaucetMint serializes")
}

/// Declared actors for `token_mint_authority_core::Message::FaucetMint` (runbook §14 / v0.4
/// faucet instructions): root `claimant@faucet` (signs), `allowance@faucet`, `clock`,
/// `token_account@faucet` (when distinct from `claimant`), `token_account@token` (signs when
/// `fresh` so it can self-initialize its holding), `authority@token`, `definition@token`.
pub(crate) fn faucet_claim_mentions(
    faucet_program: AccountId,
    token_program: AccountId,
    claimant: AccountId,
    definition: AccountId,
    token_account: AccountId,
    fresh: bool,
) -> Vec<AccountMention> {
    let authority_seed = token_mint_authority_core::compute_mint_authority_pda_seed(token_program);
    let allowance_seed = token_mint_authority_core::compute_mint_allowance_pda_seed(
        token_program,
        claimant,
        definition,
    );
    let clock = clock_core::clock_actor();
    let token_holding_id = if fresh {
        AccountIdentity::Public(token_account)
    } else {
        AccountIdentity::PublicNoSign(token_account)
    };
    let mut mentions = vec![
        AccountIdentity::Public(claimant).select_program_actor_state(faucet_program),
        AccountIdentity::PublicPda {
            program: faucet_program,
            seed: allowance_seed,
        }
        .select_program_actor_state(faucet_program),
        AccountIdentity::PublicNoSign(clock.account_id)
            .select_program_actor_state(clock.program_account_id),
    ];
    if token_account != claimant {
        mentions.push(
            AccountIdentity::PublicNoSign(token_account).select_program_actor_state(faucet_program),
        );
    }
    mentions.push(token_holding_id.select_program_actor_state(token_program));
    mentions.push(
        AccountIdentity::PublicPda {
            program: faucet_program,
            seed: authority_seed,
        }
        .select_program_actor_state(token_program),
    );
    mentions.push(AccountIdentity::PublicNoSign(definition).select_program_actor_state(token_program));
    mentions
}

fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

/// One transaction step in an official-token send plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SendStep {
    /// Initialize this wallet's token account holding (`initialize-holding`, account signs).
    InitializeTokenAccount { definition: AccountId },
    /// Move `amount` from this wallet's ATA into its token account (`ata_core::Message::Transfer`).
    MoveAtaToTokenAccount { definition: AccountId, amount: u128 },
    /// Create the recipient's missing ATA (`ata_core::Message::Create`) in its own first
    /// transaction: LEZ has one root call per transaction and `Token::Transfer` requires an
    /// already-initialized holding.
    CreateRecipientAta {
        owner: AccountId,
        ata: AccountId,
        definition: AccountId,
    },
    /// Transfer `amount` from this wallet's token account to `to` (`official_token_core::Message::Transfer`).
    Transfer {
        to: AccountId,
        amount: u128,
    },
}

/// Plans an official-token send: spend from the wallet's token account first; if short, top it
/// up from the wallet's ATA first (initializing the token account if needed); create the
/// recipient's ATA in a prior transaction when missing; then transfer.
pub(crate) fn plan_official_send(
    definition: AccountId,
    amount: u128,
    token_account_initialized: bool,
    token_account_balance: u128,
    ata_balance: u128,
    recipient_holding: AccountId,
    recipient_ata_to_create: Option<AccountId>,
) -> Result<Vec<SendStep>> {
    if amount == 0 {
        bail!("the amount must be more than 0");
    }
    let total = token_account_balance.saturating_add(ata_balance);
    if total < amount {
        bail!(
            "insufficient balance: token account holds {token_account_balance}, ATA holds {ata_balance}, need {amount}"
        );
    }
    let mut steps = Vec::new();
    let shortfall = amount.saturating_sub(token_account_balance);
    if shortfall > 0 {
        if !token_account_initialized {
            steps.push(SendStep::InitializeTokenAccount { definition });
        }
        steps.push(SendStep::MoveAtaToTokenAccount {
            definition,
            amount: shortfall,
        });
    }
    if let Some(recipient_owner) = recipient_ata_to_create {
        steps.push(SendStep::CreateRecipientAta {
            owner: recipient_owner,
            ata: recipient_holding,
            definition,
        });
    }
    steps.push(SendStep::Transfer {
        to: recipient_holding,
        amount,
    });
    Ok(steps)
}

/// What the fee payer must hold before a send of `steps` transactions starts: the reserve one
/// step holds while it runs, plus what each earlier step pays.
pub(crate) fn send_fee_need(step_reserve: u128, step_paid: u128, steps: usize) -> u128 {
    let earlier = u128::try_from(steps.saturating_sub(1)).unwrap_or(u128::MAX);
    step_reserve.saturating_add(step_paid.saturating_mul(earlier))
}

/// Whether a preparing step in no block is waited for again, `waited` seconds after the send's
/// first step began (wall clock: steps that landed slowly count too).
pub(crate) fn prep_waits_on(waited: u64) -> bool {
    waited < PREP_WAIT_S
}

/// What a send says when a preparing step is still in no block and the wait is over. None of
/// the module's "not seen yet" marks may be in it: the transfer was not sent.
pub(crate) fn send_not_finished(step: usize, of: usize, what: &str, hash: HashType, waited: u64) -> String {
    format!("send not finished: step {step} of {of} ({what}) is still waiting for a block after {waited} s, so the transfer was not sent and nothing went to the recipient. Your tokens are still in this wallet. Send again once `names receipt {hash}` says applied.")
}

/// What a send says when the token account doesn't cover the transfer just before it is sent.
pub(crate) fn transfer_not_covered(step: usize, of: usize, held: u128, amount: u128, token_account: AccountId) -> String {
    format!("send not finished: at step {step} of {of} the token account Public/{token_account} holds {held}, less than the {amount} to send (the network may have dropped a block), so the transfer was not sent and nothing went to the recipient. Send again in a few minutes.")
}

/// Where a token send goes, as given on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    /// A name, resolved like `names pay` does.
    Name(String),
    /// A public account (`Public/<id>`, or a bare account ID).
    Public(AccountId),
    /// One of this wallet's private accounts (`Private/<id>`).
    Private(AccountId),
    /// Someone's private account by its receiving keys, `<npk hex>:<vpk hex>`; the credit
    /// stays pending until their wallet receives it.
    Keys { npk: [u8; 32], vpk: Vec<u8> },
}

pub fn parse_to(input: &str) -> Result<To, String> {
    let input = input.trim();
    if let Some(id) = input.strip_prefix("Public/") {
        return parse_account(id).map(To::Public);
    }
    if let Some(id) = input.strip_prefix("Private/") {
        return parse_account(id).map(To::Private);
    }
    if let Some((npk, vpk)) = input.split_once(':') {
        let npk = hex::decode(npk)
            .ok()
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
        if let (Some(npk), Ok(vpk)) = (npk, hex::decode(vpk)) {
            if vpk.is_empty() {
                return Err("the viewing key after the colon is empty".to_owned());
            }
            return Ok(To::Keys { npk, vpk });
        }
    }
    if let Ok(account) = input.parse::<AccountId>() {
        return Ok(To::Public(account));
    }
    parse_name(input).map(To::Name).map_err(|error| {
        format!("{input} is not a name, Public/<id>, Private/<id> or <npk hex>:<vpk hex> ({error})")
    })
}

/// The account a token leaves from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The public account from `names setup`.
    SetupPublic,
    /// The private account from `names setup`.
    SetupPrivate,
    Account(AccountId),
}

pub fn parse_from(input: &str) -> Result<Origin, String> {
    match input.trim().to_ascii_lowercase().as_str() {
        "public" => Ok(Origin::SetupPublic),
        "private" => Ok(Origin::SetupPrivate),
        _ => parse_account(input.trim()).map(Origin::Account),
    }
}

/// Every amount a person types, read one way: a whole number above 0 that fits in 128
/// bits, `,` or `_` only between groups of three digits (`1,000`), so `1,5` is refused,
/// never read as 15 (SC-2). The words are the Basecamp app's (logic.mjs `amountRead`)
/// and the module's (`cli::amount`); all three are tested against the same table
/// (basecamp-module/rust-lib/src/amounts.json).
pub fn parse_amount(input: &str) -> Result<u128, String> {
    let typed = input.trim();
    if typed.is_empty() {
        return Err("Enter an amount, such as 1,000.".to_owned());
    }
    if typed.strip_prefix('-').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
        return Err(format!("{typed} is negative. Enter an amount above 0."));
    }
    if !typed.bytes().all(|b| b.is_ascii_digit() || b == b',' || b == b'_') || !typed.bytes().any(|b| b.is_ascii_digit()) {
        return Err(format!("{typed} isn't a whole number. Enter digits only, such as 1000 or 1,000."));
    }
    let groups: Vec<&str> = typed.split([',', '_']).collect();
    // A first group starting with 0 (`0,001`) is no thousands grouping either.
    if groups.len() > 1 && !((1..=3).contains(&groups[0].len()) && !groups[0].starts_with('0') && groups[1..].iter().all(|group| group.len() == 3)) {
        return Err(format!("{typed} isn't a whole number: commas go only between groups of three digits, such as 1,000."));
    }
    let digits = groups.concat();
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Err("Enter an amount above 0.".to_owned());
    }
    digits.parse().map_err(|_| format!("{typed} is more than an amount can be."))
}

/// A sender holding `balance` can send `amount`.
pub fn check_spend(balance: u128, amount: u128, from: &str, token: &str) -> Result<()> {
    if amount == 0 {
        bail!("the amount must be more than 0");
    }
    if balance < amount {
        bail!("{from} holds {balance} {token}, less than {amount}");
    }
    Ok(())
}

/// A recipient holding `held` can take `amount` of `definition`: its balance doesn't
/// overflow, and a new kind of token fits under the program's cap.
pub fn check_credit(
    held: &Holdings,
    definition: &AccountId,
    amount: u128,
    max_holdings: Option<usize>,
    to: &str,
) -> Result<()> {
    match held.get(definition) {
        Some(balance) if balance.checked_add(amount).is_none() => {
            bail!("{to} holds {balance} of it already; {amount} more would overflow its balance")
        }
        Some(_) => Ok(()),
        None if max_holdings.is_some_and(|cap| held.len() >= cap) => {
            bail!(
                "{to} already holds {} kinds of token, the most the token program allows",
                held.len()
            )
        }
        None => Ok(()),
    }
}

/// `by` may mint `amount` more of `definition`.
pub fn check_mint(definition: &Definition, by: AccountId, amount: u128) -> Result<()> {
    match definition.authority {
        None => bail!(
            "{} has a fixed supply: nobody may mint more",
            definition.name
        ),
        Some(authority) if authority != by => {
            bail!(
                "only {authority}, the mint authority of {}, may mint it",
                definition.name
            )
        }
        Some(_) => {}
    }
    if definition.supply.checked_add(amount).is_none() {
        bail!(
            "minting {amount} would overflow the supply of {} ({})",
            definition.name,
            definition.supply
        );
    }
    Ok(())
}

/// A token name the program takes.
pub fn check_token_name(name: &str, max: usize) -> Result<()> {
    if name.is_empty() || name.len() > max {
        bail!("a token name takes 1 to {max} bytes");
    }
    Ok(())
}

#[derive(Subcommand)]
pub enum TokenCommand {
    /// What this wallet's accounts hold of every token (token account and ATA balances per
    /// definition on the official token program, plus any legacy token holdings, and private
    /// credits waiting for `names token receive`).
    List {
        /// Only this account.
        #[arg(long, value_parser = parse_account)]
        account: Option<AccountId>,
        /// Also check this token definition's ATA balance even if not yet held.
        #[arg(long, value_parser = parse_account)]
        definition: Option<AccountId>,
        /// Print JSON, for apps.
        #[arg(long)]
        json: bool,
    },
    /// A token's name, supply and mint authority.
    Info {
        #[arg(value_parser = parse_account)]
        definition: AccountId,
        #[arg(long)]
        json: bool,
    },
    /// Find or create this wallet's token account for a definition (a public account from the
    /// wallet seed, labelled `token:<first 8 of definition>`, initialized with
    /// `initialize-holding`).
    Account {
        /// The token: its definition's account ID.
        #[arg(value_parser = parse_account)]
        definition: AccountId,
        /// The public account that pays the fee; defaults to the setup public account.
        #[arg(long, value_parser = parse_account)]
        payer: Option<AccountId>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print this wallet's Associated Token Account (ATA) receive address for a token.
    ReceiveAddress {
        /// The token: its definition's account ID.
        #[arg(value_parser = parse_account)]
        definition: AccountId,
        /// Owner public account (defaults to this wallet's setup public account).
        #[arg(long, value_parser = parse_account)]
        account: Option<AccountId>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Claim test tokens from the faucet (`token_mint_authority`) into this wallet's token
    /// account for `definition` (rate-limited to once per 24 hours per claimant and token).
    Claim {
        /// The token: its definition's account ID.
        #[arg(value_parser = parse_account)]
        definition: AccountId,
        /// The public account that signs as claimant (defaults to the setup public account).
        #[arg(long, value_parser = parse_account)]
        claimant: Option<AccountId>,
        /// The public account that pays the fee (defaults to the claimant).
        #[arg(long, value_parser = parse_account)]
        payer: Option<AccountId>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Send a token. On the official token program, spends from this wallet's token account
    /// (topping it up from the ATA first if short) and credits the recipient's ATA (creating it
    /// first when missing). On other codecs, sends from `--from` (default `private`).
    Send {
        /// The token: its definition's account ID.
        #[arg(value_parser = parse_account)]
        definition: AccountId,
        /// Amount in base units.
        #[arg(value_parser = parse_amount)]
        amount: u128,
        /// A name, `Public/<id>`, one of this wallet's `Private/<id>`, or someone's private
        /// receiving keys as `<npk hex>:<vpk hex>`.
        #[arg(long, value_parser = parse_to)]
        to: To,
        /// `public` or `private` (the accounts from `names setup`), or an account of this
        /// wallet. On the official token program, omit to spend automatically from the token
        /// account (and ATA if needed); on other codecs, defaults to `private`.
        #[arg(long, value_parser = parse_from)]
        from: Option<Origin>,
        /// To a name: its public account instead of its private keys.
        #[arg(long, conflicts_with = "private")]
        public: bool,
        /// To a name: its private keys (the default when it has them on non-official codecs).
        #[arg(long)]
        private: bool,
    },
    /// Receive the token credits sent to this wallet's private receiving keys. Each one is
    /// a proven transaction, paid from a private account's native balance.
    Receive,
    /// Create a token (for testing and demos): a new public account of this wallet
    /// becomes its definition.
    Create {
        /// Its name, as wallets show it.
        name: String,
        /// The initial supply, in base units.
        supply: u128,
        /// Who receives the initial supply: `public`, `private` or an account. Defaults to
        /// the payer.
        #[arg(long, value_parser = parse_from)]
        to: Option<Origin>,
        /// Let the payer mint more later.
        #[arg(long, conflicts_with = "authority")]
        mintable: bool,
        /// Let this account mint more later.
        #[arg(long, value_parser = parse_account)]
        authority: Option<AccountId>,
        /// The public account that pays the fee; defaults to the one from `names setup`.
        #[arg(long, value_parser = parse_account)]
        payer: Option<AccountId>,
    },
    /// Mint more of a token (for testing and demos); the wallet must hold the mint
    /// authority's key.
    Mint {
        #[arg(value_parser = parse_account)]
        definition: AccountId,
        #[arg(value_parser = parse_amount)]
        amount: u128,
        /// Who receives it: `public`, `private` or an account. Defaults to the authority.
        #[arg(long, value_parser = parse_from)]
        to: Option<Origin>,
    },
}

/// The module's token requests. Each prints its answer as JSON on its last line.
#[derive(Subcommand)]
pub enum TokenRequest {
    /// `[{account, private, definition, name, balance}]`.
    Holdings {
        #[arg(long)]
        account: Option<String>,
    },
    /// `[{position, definition, name, amount, to}]`: credits waiting to be received.
    Pending,
    /// `{definition, name, supply, authority}`.
    Info { definition: String },
    /// Sends the transfer given as JSON on standard input:
    /// `{definition, amount, to, from?, public?, private?}`, `amount` a decimal string.
    /// Answers `{tx, block}`.
    Send,
    /// Receives every pending credit; answers `[{tx, block, definition, amount, to}]`.
    Receive,
}

#[derive(serde::Deserialize)]
struct SendRequest {
    definition: String,
    amount: String,
    to: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    public: bool,
    #[serde(default)]
    private: bool,
}

/// One token one account holds.
#[derive(serde::Serialize)]
pub struct HoldingRow {
    account: String,
    private: bool,
    definition: String,
    name: Option<String>,
    balance: String,
}

/// A credit waiting to be received.
#[derive(serde::Serialize)]
pub struct PendingRow {
    position: u64,
    definition: String,
    name: Option<String>,
    amount: String,
    to: String,
}

/// Per-definition view for the official token program: token account balance + ATA balance.
#[derive(serde::Serialize)]
struct DefinitionSummaryRow {
    definition: String,
    name: Option<String>,
    token_account: Option<String>,
    token_account_balance: String,
    ata: Option<String>,
    ata_balance: String,
    other: Vec<HoldingRow>,
}

/// A holding read from a legacy token program (e.g. `DtFUN7…`).
#[derive(serde::Serialize)]
struct LegacyHoldingRow {
    program: String,
    legacy: bool,
    account: String,
    private: bool,
    definition: String,
    name: Option<String>,
    balance: String,
}

fn account_text(private: bool, account: AccountId) -> String {
    format!("{}/{account}", if private { "Private" } else { "Public" })
}

fn describe_send_step(
    step: &SendStep,
    token_name: &str,
    show: &dyn Fn(u128) -> String,
    own_ata: AccountId,
    token_account: Option<AccountId>,
) -> String {
    match step {
        SendStep::InitializeTokenAccount { definition } => format!(
            "initialize token account ({}) for {token_name}",
            token_account_label(*definition)
        ),
        SendStep::MoveAtaToTokenAccount { amount, .. } => match token_account {
            Some(ta) => format!(
                "move {} from ATA ({own_ata}) to token account (Public/{ta})",
                show(*amount)
            ),
            None => format!(
                "move {} from ATA ({own_ata}) to new token account",
                show(*amount)
            ),
        },
        SendStep::CreateRecipientAta { owner, ata, .. } => format!(
            "create recipient ATA ({ata}) for {owner} ({token_name})"
        ),
        SendStep::Transfer { to, amount } => format!(
            "transfer {} from token account to {to}",
            show(*amount)
        ),
    }
}

/// Plain explanation when a multi-step send moves only the shortfall from the receive address
/// because the token account already holds part of the amount (0.23.9 R2 H-b).
fn split_send_note(
    ta_balance: u128,
    move_amount: u128,
    total_amount: u128,
    show_with_unit: &dyn Fn(u128) -> String,
    show_num: &dyn Fn(u128) -> String,
) -> Option<String> {
    if ta_balance == 0 || move_amount == 0 {
        return None;
    }
    Some(format!(
        "Your token account holds {}; moving {} more from your receive address, then sending {}.",
        show_with_unit(ta_balance),
        show_num(move_amount),
        show_num(total_amount),
    ))
}

impl Client {
    pub async fn token(
        &mut self,
        tokens: &Tokens,
        env: &TokenEnv,
        command: TokenCommand,
    ) -> Result<()> {
        match command {
            TokenCommand::List {
                account,
                definition,
                json,
            } => {
                if account.is_none() && tokens.is_official {
                    return self.token_list_official(tokens, env, definition, json).await;
                }
                let rows = self.token_holdings(tokens, account).await?;
                let pending = self.token_pending(tokens).await?;
                let legacy = if account.is_none() {
                    self.legacy_token_holdings(tokens.program, &env.legacy_tokens)
                        .await?
                } else {
                    Vec::new()
                };
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "holdings": rows,
                            "pending": pending,
                            "legacy": legacy,
                        })
                    );
                    return Ok(());
                }
                if rows.is_empty() && legacy.is_empty() {
                    println!("no tokens held");
                }
                let mut last = None;
                for row in &rows {
                    if last != Some(&row.account) {
                        println!("{}", row.account);
                        last = Some(&row.account);
                    }
                    let name = row.name.as_deref().unwrap_or("(unknown token)");
                    println!("  {}  {name}  {}", row.balance, row.definition);
                }
                print_legacy_rows(&legacy);
                if !pending.is_empty() {
                    println!("waiting to be received (`names token receive`):");
                    for row in &pending {
                        let name = row.name.as_deref().unwrap_or("(unknown token)");
                        println!(
                            "  {}  {name}  {}  to Private/{}",
                            row.amount, row.definition, row.to
                        );
                    }
                }
                Ok(())
            }
            TokenCommand::Info { definition, json } => {
                let found = self.token_definition(tokens, definition).await?;
                if json {
                    println!("{}", definition_json(definition, &found));
                } else {
                    println!("name      {}", found.name);
                    println!("supply    {}", found.supply);
                    match found.authority {
                        Some(authority) => println!("authority {authority}"),
                        None => println!("authority none (fixed supply)"),
                    }
                }
                Ok(())
            }
            TokenCommand::Account {
                definition,
                payer,
                json,
            } => {
                let token = self.token_definition(tokens, definition).await?;
                let fee_payer = match payer {
                    Some(p) => p,
                    None => self.default_public_account_or(Some("--payer"))?,
                };
                let (account, created) = self
                    .ensure_token_account(tokens.program, definition, fee_payer)
                    .await?;
                let balance = match self.official_holding_state(tokens.program, account).await? {
                    Some(h) if h.definition_id == definition => h.balance,
                    _ => 0,
                };
                let label = token_account_label(definition);
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "account": format!("Public/{account}"),
                            "id": account.to_string(),
                            "label": label,
                            "definition": definition.to_string(),
                            "name": token.name,
                            "balance": balance.to_string(),
                            "created": created,
                        })
                    );
                } else {
                    println!("account Public/{account}");
                    println!("label   {label}");
                    println!("token   {} ({definition})", token.name);
                    println!("balance {balance}");
                }
                Ok(())
            }
            TokenCommand::ReceiveAddress {
                definition,
                account,
                json,
            } => {
                let ata_program = env.ata_program.ok_or_else(|| {
                    anyhow!(
                        "no ATA program configured: pass --ata-program <account ID> or use a network profile with programs.ata"
                    )
                })?;
                let owner = match account {
                    Some(a) => a,
                    None => self.default_public_account_or(Some("--account"))?,
                };
                let (ata, _) = derive_ata(ata_program, tokens.program, owner, definition);
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "ata": ata.to_string(),
                            "owner": owner.to_string(),
                            "definition": definition.to_string(),
                            "token_program": tokens.program.to_string(),
                            "ata_program": ata_program.to_string(),
                        })
                    );
                } else {
                    println!("{ata}");
                }
                Ok(())
            }
            TokenCommand::Claim {
                definition,
                claimant,
                payer,
                json,
            } => {
                let faucet_program = env.faucet_program.ok_or_else(|| {
                    anyhow!(
                        "no faucet program configured: pass --faucet-program <account ID> or use a network profile with programs.faucet"
                    )
                })?;
                let claimant = match claimant {
                    Some(c) => c,
                    None => self.default_public_account_or(Some("--claimant"))?,
                };
                let fee_payer = payer.unwrap_or(claimant);
                self.token_claim(tokens, faucet_program, definition, claimant, fee_payer, json, &env.amounts)
                    .await
            }
            TokenCommand::Send {
                definition,
                amount,
                to,
                from,
                public,
                private,
            } => {
                if tokens.is_official
                    && !private
                    && !matches!(to, To::Private(_) | To::Keys { .. })
                {
                    let official_from = match from {
                        None => Some(None),
                        Some(Origin::Account(id)) if !self.is_private(id) => Some(Some(id)),
                        _ => None,
                    };
                    if let (Some(ata_program), Some(explicit_from)) = (env.ata_program, official_from) {
                        return self
                            .official_token_send(tokens, ata_program, definition, amount, &to, explicit_from, &env.amounts)
                            .await
                            .map(drop);
                    }
                }
                let from = self.from_account(from.unwrap_or(Origin::SetupPrivate))?;
                self.token_send(tokens, definition, amount, &to, from, public, private)
                    .await
                    .map(drop)
            }
            TokenCommand::Receive => self.token_receive(tokens).await.map(drop),
            TokenCommand::Create {
                name,
                supply,
                to,
                mintable,
                authority,
                payer,
            } => {
                let payer = match payer {
                    Some(payer) => payer,
                    None => self.from_account(Origin::SetupPublic)?,
                };
                let to = match to {
                    Some(to) => self.from_account(to)?,
                    None => payer,
                };
                let authority = if mintable { Some(payer) } else { authority };
                self.token_create(tokens, &name, supply, to, authority, payer)
                    .await
            }
            TokenCommand::Mint {
                definition,
                amount,
                to,
            } => {
                let to = to.map(|to| self.from_account(to)).transpose()?;
                self.token_mint(tokens, definition, amount, to).await
            }
        }
    }

    pub async fn module_token(&mut self, tokens: &Tokens, request: TokenRequest) -> Result<()> {
        match request {
            TokenRequest::Holdings { account } => {
                let account = account
                    .as_deref()
                    .map(parse_account)
                    .transpose()
                    .map_err(|error| anyhow!(error))?;
                let rows = self.token_holdings(tokens, account).await?;
                println!("{}", serde_json::to_string(&rows)?);
            }
            TokenRequest::Pending => {
                let rows = self.token_pending(tokens).await?;
                println!("{}", serde_json::to_string(&rows)?);
            }
            TokenRequest::Info { definition } => {
                let definition = parse_account(&definition).map_err(|error| anyhow!(error))?;
                let found = self.token_definition(tokens, definition).await?;
                println!("{}", definition_json(definition, &found));
            }
            TokenRequest::Send => {
                let mut input = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut input)
                    .context("cannot read the request")?;
                let request: SendRequest =
                    serde_json::from_slice(&input).context("not a token send request")?;
                let definition =
                    parse_account(&request.definition).map_err(|error| anyhow!(error))?;
                let amount = parse_amount(&request.amount).map_err(|error| anyhow!(error))?;
                let to = parse_to(&request.to).map_err(|error| anyhow!(error))?;
                let from = parse_from(request.from.as_deref().unwrap_or("private"))
                    .map_err(|error| anyhow!(error))?;
                let from = self.from_account(from)?;
                let (hash, block) = self
                    .token_send(
                        tokens,
                        definition,
                        amount,
                        &to,
                        from,
                        request.public,
                        request.private,
                    )
                    .await?;
                println!(
                    "{}",
                    serde_json::json!({ "tx": hash.to_string(), "block": block })
                );
            }
            TokenRequest::Receive => {
                let received = self.token_receive(tokens).await?;
                let rows: Vec<serde_json::Value> = received
                    .into_iter()
                    .map(|(hash, block, credit, to)| {
                        serde_json::json!({
                            "tx": hash.to_string(),
                            "block": block,
                            "definition": credit.map(|(definition, _)| definition.to_string()),
                            "amount": credit.map(|(_, amount)| amount.to_string()),
                            "to": to.to_string(),
                        })
                    })
                    .collect();
                println!("{}", serde_json::Value::Array(rows));
            }
        }
        Ok(())
    }

    /// The account `from` names.
    fn from_account(&self, from: Origin) -> Result<AccountId> {
        let defaults = load_defaults();
        let setup = |id: Option<String>, kind: &str| {
            id.and_then(|id| id.parse().ok()).ok_or_else(|| {
                anyhow!("no {kind} account set up; run `names setup` first, or give an account")
            })
        };
        match from {
            Origin::SetupPublic => setup(defaults.public, "public"),
            Origin::SetupPrivate => setup(defaults.private, "private"),
            Origin::Account(account) => Ok(account),
        }
    }

    /// How `account` takes part in a token call: a private account of this wallet, a public
    /// one whose key this wallet holds (it signs, which also admits an account the chain has
    /// not seen), or someone else's public account.
    fn token_identity(&self, account: AccountId) -> AccountIdentity {
        if let Some(private) = self.wallet.resolve_private_account(account) {
            return private;
        }
        if self
            .wallet
            .get_account_initial_key(account)
            .is_some()
        {
            AccountIdentity::Public(account)
        } else {
            AccountIdentity::PublicNoSign(account)
        }
    }

    /// The token program's state on `account`, read where it lives: a private account's
    /// from this wallet's notes, a public one's from the chain.
    async fn token_state(&self, tokens: &Tokens, account: AccountId) -> Result<Vec<u8>> {
        if self.is_private(account) {
            return Ok(self
                .wallet
                .get_account_private(account)
                .map(|found| found.data.actor_state(tokens.program).to_vec())
                .unwrap_or_default());
        }
        self.actor_state_of(account, tokens.program).await
    }

    async fn held(&self, tokens: &Tokens, account: AccountId) -> Result<Holdings> {
        let state = self.token_state(tokens, account).await?;
        tokens
            .codec
            .holdings(&state)
            .with_context(|| format!("reading what {account} holds"))
    }

    pub async fn token_definition(
        &self,
        tokens: &Tokens,
        definition: AccountId,
    ) -> Result<Definition> {
        let state = self.actor_state_of(definition, tokens.program).await?;
        tokens.codec.definition(&state).ok_or_else(|| {
            anyhow!(
                "{definition} is not a token of the token program {}",
                tokens.program
            )
        })
    }

    async fn token_name(
        &self,
        tokens: &Tokens,
        names: &mut BTreeMap<AccountId, Option<String>>,
        definition: AccountId,
    ) -> Option<String> {
        if let Some(known) = names.get(&definition) {
            return known.clone();
        }
        let name = self
            .token_definition(tokens, definition)
            .await
            .ok()
            .map(|found| found.name);
        names.insert(definition, name.clone());
        name
    }

    async fn token_holdings(
        &mut self,
        tokens: &Tokens,
        only: Option<AccountId>,
    ) -> Result<Vec<HoldingRow>> {
        self.catch_up()
            .await
            .context("cannot sync the private accounts")?;
        let key_chain = self.wallet.storage().key_chain();
        let mut accounts: Vec<(bool, AccountId)> = key_chain
            .public_account_ids()
            .map(|(id, _)| (false, id))
            .chain(key_chain.private_account_ids().map(|(id, _)| (true, id)))
            .collect();
        if let Some(only) = only {
            accounts.retain(|(_, id)| *id == only);
            if accounts.is_empty() {
                // Someone else's public account can be read too.
                accounts.push((false, only));
            }
        }
        let mut names = BTreeMap::new();
        let mut rows = Vec::new();
        for (private, account) in accounts {
            for (definition, balance) in self.held(tokens, account).await? {
                rows.push(HoldingRow {
                    account: account_text(private, account),
                    private,
                    definition: definition.to_string(),
                    name: self.token_name(tokens, &mut names, definition).await,
                    balance: balance.to_string(),
                });
            }
        }
        Ok(rows)
    }

    async fn token_pending(&mut self, tokens: &Tokens) -> Result<Vec<PendingRow>> {
        let pending = self
            .wallet
            .owned_pending_messages()
            .await
            .context("cannot read pending messages")?;
        let mut names = BTreeMap::new();
        let mut rows = Vec::new();
        for message in pending
            .iter()
            .filter(|message| message.body.to.program_account_id == tokens.program)
        {
            let Some((definition, amount)) = tokens.codec.credit(&message.body.message) else {
                continue;
            };
            rows.push(PendingRow {
                position: message.position,
                definition: definition.to_string(),
                name: self.token_name(tokens, &mut names, definition).await,
                amount: amount.to_string(),
                to: message.body.to.account_id.to_string(),
            });
        }
        Ok(rows)
    }

    /// The token program's bytecode, from the chain (cached next to the wallet, checked
    /// against its image ID), for proving; `NAMES_TOKEN_PROGRAM_ELF` overrides it.
    async fn token_catalog(&self, tokens: &Tokens) -> Result<ProgramCatalog> {
        let program = self
            .program_at(
                tokens.program,
                "NAMES_TOKEN_PROGRAM_ELF",
                "names-token",
                "the token program",
            )
            .await?;
        Ok(ProgramCatalog::from([(tokens.program, program)]))
    }

    /// The identity a recipient takes part as, resolving a name like `names pay` does.
    async fn recipient(
        &self,
        to: &To,
        public: bool,
        private: bool,
    ) -> Result<(AccountIdentity, String)> {
        Ok(match to {
            To::Name(name) => {
                let identity = self.payee(name, public, private).await?;
                let shown = match &identity {
                    AccountIdentity::PrivateForeign { .. } => {
                        format!("{name}'s private receiving keys")
                    }
                    other => format!("{name} (Public/{})", other.account_id()),
                };
                (identity, shown)
            }
            To::Public(account) => (self.token_identity(*account), format!("Public/{account}")),
            To::Private(account) => {
                let identity = self.wallet.resolve_private_account(*account).ok_or_else(|| {
                    anyhow!("Private/{account} is not this wallet's; pay someone else's private account by its keys, <npk hex>:<vpk hex>")
                })?;
                (identity, format!("Private/{account}"))
            }
            To::Keys { npk, vpk } => {
                let vpk = ViewingPublicKey::from_bytes(vpk.clone())
                    .map_err(|error| anyhow!("the viewing key is not valid: {error}"))?;
                let identity = AccountIdentity::PrivateForeign {
                    npk: NullifierPublicKey(*npk),
                    vpk,
                    kind: PrivateAccountKind::Regular,
                };
                (identity, "those private receiving keys".to_owned())
            }
        })
    }

    /// Checks that `recipient` can take `amount` of `definition`, where its holdings can be read
    /// (one of this wallet's private accounts after a sync, so its note is current).
    async fn check_recipient(
        &mut self,
        tokens: &Tokens,
        recipient: &AccountIdentity,
        definition: AccountId,
        amount: u128,
        shown: &str,
    ) -> Result<()> {
        if matches!(recipient, AccountIdentity::PrivateForeign { .. }) {
            return Ok(());
        }
        if recipient.is_private() {
            self.wallet
                .sync_to_latest_block()
                .await
                .context("cannot sync the private accounts")?;
        }
        let held = self.held(tokens, recipient.account_id()).await?;
        check_credit(
            &held,
            &definition,
            amount,
            tokens.codec.max_holdings(),
            shown,
        )
    }

    #[allow(clippy::too_many_arguments)]
    async fn token_send(
        &mut self,
        tokens: &Tokens,
        definition: AccountId,
        amount: u128,
        to: &To,
        from: AccountId,
        public: bool,
        private: bool,
    ) -> Result<(HashType, u64)> {
        let token = self.token_definition(tokens, definition).await?;
        let sender = self.token_identity(from);
        if matches!(sender, AccountIdentity::PublicNoSign(_)) {
            bail!("this wallet does not hold the key of {from}");
        }
        if sender.is_private() {
            self.wallet
                .sync_to_latest_block()
                .await
                .context("cannot sync the private accounts")?;
        }
        let shown_from = account_text(sender.is_private(), from);
        let balance = self
            .held(tokens, from)
            .await?
            .get(&definition)
            .copied()
            .unwrap_or(0);
        check_spend(balance, amount, &shown_from, &token.name)?;
        let (recipient, shown_to) = self.recipient(to, public, private).await?;
        if recipient.account_id() == from {
            bail!("{shown_from} would be sending to itself");
        }
        if matches!(recipient, AccountIdentity::PrivateForeign { .. }) && !tokens.codec.credits_unread_recipients() {
            bail!(
                "{} can't be sent to {shown_to}: this token program credits only an account that already holds {}, which the wallet can't check there. Send it to a public account (Public/<id>) that holds it",
                token.name,
                token.name
            );
        }
        self.check_recipient(tokens, &recipient, definition, amount, &shown_to)
            .await?;
        println!(
            "sending {amount} {} from {shown_from} to {shown_to}",
            token.name
        );
        let call = tokens
            .codec
            .transfer(definition, from, recipient.account_id(), amount);
        self.token_call(tokens, sender, call, Some(recipient), None)
            .await
    }

    async fn token_receive(
        &mut self,
        tokens: &Tokens,
    ) -> Result<Vec<(HashType, u64, Option<(AccountId, u128)>, AccountId)>> {
        let pending: Vec<_> = self
            .wallet
            .owned_pending_messages()
            .await
            .context("cannot read pending messages")?
            .into_iter()
            .filter(|message| message.body.to.program_account_id == tokens.program)
            .collect();
        if pending.is_empty() {
            println!("nothing to receive");
            return Ok(Vec::new());
        }
        let catalog = self.token_catalog(tokens).await?;
        let mut received = Vec::new();
        for message in pending {
            let credit = tokens.codec.credit(&message.body.message);
            let to = message.body.to.account_id;
            match credit {
                Some((definition, amount)) => {
                    let name = self
                        .token_definition(tokens, definition)
                        .await
                        .map(|found| found.name)
                        .unwrap_or_default();
                    println!(
                        "receiving {amount} {name} ({definition}); proving it on this computer (several minutes)"
                    );
                }
                None => println!(
                    "receiving a token message at position {}; proving it on this computer",
                    message.position
                ),
            }
            let (hash, _) = self
                .wallet
                .receive_pending_message_with(
                    message,
                    Vec::new(),
                    &catalog,
                    None,
                    AsyncDelivery::default(),
                )
                .await
                .context("the sequencer did not accept the receipt")?;
            println!("submitted {hash}");
            let block = self
                .finish(hash)
                .await
                .unapplied("the receipt")?;
            println!("applied in block {block}");
            received.push((hash, block, credit, to));
        }
        Ok(received)
    }

    async fn token_create(
        &mut self,
        tokens: &Tokens,
        name: &str,
        supply: u128,
        to: AccountId,
        authority: Option<AccountId>,
        payer: AccountId,
    ) -> Result<()> {
        check_token_name(name, tokens.codec.max_name_len())?;
        if self.is_private(payer) || self.wallet.get_account_initial_key(payer).is_none() {
            bail!("the payer must be a public account of this wallet");
        }
        let recipient = self.token_identity(to);
        self.check_recipient(
            tokens,
            &recipient,
            AccountId::new([0; 32]),
            supply,
            &to.to_string(),
        )
        .await?;
        let (definition, _) = self.wallet.create_new_account_public(None);
        crate::save_wallet(&mut self.wallet)?;
        println!("creating {name} at {definition}, {supply} to {to}");
        let call = tokens.codec.create(definition, name, supply, authority, to);
        self.token_call(
            tokens,
            AccountIdentity::Public(definition),
            call,
            Some(recipient),
            Some(payer),
        )
        .await?;
        println!("token {definition}");
        Ok(())
    }

    async fn token_mint(
        &mut self,
        tokens: &Tokens,
        definition: AccountId,
        amount: u128,
        to: Option<AccountId>,
    ) -> Result<()> {
        let token = self.token_definition(tokens, definition).await?;
        let authority = token
            .authority
            .ok_or_else(|| anyhow!("{} has a fixed supply: nobody may mint more", token.name))?;
        check_mint(&token, authority, amount)?;
        let signer = self.token_identity(authority);
        if matches!(signer, AccountIdentity::PublicNoSign(_)) {
            bail!(
                "this wallet does not hold the key of {authority}, the mint authority of {}",
                token.name
            );
        }
        let to = to.unwrap_or(authority);
        let recipient = self.token_identity(to);
        self.check_recipient(tokens, &recipient, definition, amount, &to.to_string())
            .await?;
        println!("minting {amount} {} to {to}", token.name);
        let call = tokens.codec.mint(definition, authority, to, amount);
        self.token_call(tokens, signer, call, Some(recipient), None)
            .await?;
        Ok(())
    }

    /// Sends `call` with `root` as its signer and `recipient` as the account it credits, and
    /// returns the transaction and its block. A call that touches only public accounts is
    /// tried here first and sent with a gas limit sized from that run, as every `names`
    /// change is; one with a private account, or a pending credit, is proven here.
    async fn token_call(
        &mut self,
        tokens: &Tokens,
        root: AccountIdentity,
        call: Call,
        recipient: Option<AccountIdentity>,
        payer: Option<AccountId>,
    ) -> Result<(HashType, u64)> {
        let (mentions, delivery) = self.token_mentions(tokens, root, &call.roles, recipient)?;
        let proven = mentions.iter().any(|mention| mention.identity.is_private())
            || !delivery.recoveries.is_empty()
            || !delivery.seals.is_empty();
        let paying: Vec<AccountMention> = match payer {
            Some(payer) => vec![AccountIdentity::Public(payer).balance()],
            None => mentions.clone(),
        };
        let before = self.held_by(&paying).await;
        let hash = if proven {
            crate::prover::to_prove()?;
            let quote = self.wallet.client().get_fee_state().await?;
            let estimate = crate::fees::private(&quote, self.wallet.config().fee_headroom_blocks);
            println!("{}", crate::fees::estimate_line(&estimate, "paid inside the proof"));
            if std::env::var_os("LOGOS_NAMES_DRY_RUN").is_some() {
                bail!(
                    "LOGOS_NAMES_DRY_RUN is set, so nothing was sent (a private change is not tried first)"
                );
            }
            let catalog = self.token_catalog(tokens).await?;
            println!(
                "proving it on this computer (several minutes), so the chain never learns the private side"
            );
            let started = std::time::Instant::now();
            let (hash, _) = self
                .wallet
                .send_tx_with_pre_check(
                    mentions,
                    0,
                    call.message,
                    &catalog,
                    None,
                    delivery,
                    payer,
                    |_| Ok(()),
                )
                .await
                .context("the sequencer did not accept the transaction")?;
            println!("proved in {}s", started.elapsed().as_secs());
            hash
        } else {
            // A build that can't run programs here (the bundled LEZ 0.4 tool, no r0vm) sends a
            // public token call unchecked with a fixed cap, as it does a registry call
            // (`unchecked_limit`); one that can tries it first and sizes the limit from that run.
            let (cycles, limit) = if crate::prover::can_run() {
                let program = self
                    .program_at(
                        tokens.program,
                        "NAMES_TOKEN_PROGRAM_ELF",
                        "names-token",
                        "the token program",
                    )
                    .await?;
                let cycles = self
                    .simulate(&mentions, &call.message, vec![(tokens.program, program)])
                    .await?;
                (cycles, gas_limit_for(cycles))
            } else {
                println!("This computer can't check the token call first. If the network refuses it, its whole fee reserve is still paid.");
                (UNCHECKED_TOKEN_CYCLES, crate::unchecked_limit(UNCHECKED_TOKEN_CYCLES))
            };
            let max_fee = self
                .check_payer(&paying, call.message.len(), 0, limit, cycles)
                .await?;
            if std::env::var_os("LOGOS_NAMES_DRY_RUN").is_some() {
                bail!("LOGOS_NAMES_DRY_RUN is set, so nothing was sent");
            }
            // Pinned both ways, so the wallet's own run before sending is skipped (unchecked,
            // the bundled tool can't run it) and a refused call burns at most this.
            self.wallet.set_fee_params(wallet::FeeParams {
                gas_limit: Some(limit),
                max_fee: Some(max_fee),
                ..Default::default()
            });
            let sent = self
                .wallet
                .send_pub_tx_paid_by(mentions, 0, call.message, payer)
                .await;
            self.wallet.set_fee_params(wallet::FeeParams::default());
            sent.context("the sequencer did not accept the transaction")?
        };
        println!("submitted {hash}");
        let block = self
            .finish(hash)
            .await
            .unapplied("the transaction")?;
        println!("applied in block {block}");
        // A token call moves no native tokens: all that left the payers is the fee.
        if let Some(line) = crate::fees::paid_line_of(before, self.held_by(&paying).await, 0) {
            println!("{line}");
        }
        Ok((hash, block))
    }

    /// The actors `roles` declare, and what the wallet needs to deliver a credit it leaves
    /// pending. As the LEZ wallet does for native transfers (`credit_destination`): a
    /// recipient this wallet can witness takes part now; someone else's private account is
    /// not declared, and the credit is sealed to it (private sender) or bound to a recovery
    /// note (public sender).
    fn token_mentions(
        &self,
        tokens: &Tokens,
        root: AccountIdentity,
        roles: &[Role],
        recipient: Option<AccountIdentity>,
    ) -> Result<(Vec<AccountMention>, AsyncDelivery)> {
        let mut mentions: Vec<AccountMention> = Vec::new();
        let mut delivery = AsyncDelivery::default();
        let sender_private = root.is_private();
        let mut root = Some(root);
        let mut recipient = recipient;
        for role in roles {
            let declared = |id: &AccountId, mentions: &[AccountMention]| {
                mentions
                    .iter()
                    .any(|mention| mention.identity.account_id() == *id)
            };
            match role {
                Role::Signer(id) => {
                    let identity = root
                        .take()
                        .ok_or_else(|| anyhow!("a token call has one signer"))?;
                    if identity.account_id() != *id || !mentions.is_empty() {
                        bail!("the token call's signer must come first and be {id}");
                    }
                    mentions.push(identity.select_program_actor_state(tokens.program));
                }
                Role::Reached(id) => {
                    if !declared(id, &mentions) {
                        mentions.push(
                            AccountIdentity::PublicNoSign(*id)
                                .select_program_actor_state(tokens.program),
                        );
                    }
                }
                Role::Credited(id) => {
                    let identity = recipient
                        .take()
                        .ok_or_else(|| anyhow!("a token call credits one account"))?;
                    if identity.account_id() != *id {
                        bail!("the token call credits {id}, not the recipient given");
                    }
                    if declared(id, &mentions) {
                        continue;
                    }
                    let mention = identity.clone().select_program_actor_state(tokens.program);
                    if matches!(identity, AccountIdentity::PrivateForeign { .. }) {
                        let (_, mut pending) = if sender_private {
                            self.wallet.seal_destination(mention)
                        } else {
                            self.wallet.async_destination(mention)
                        }
                        .map_err(|error| {
                            anyhow!("cannot address the private recipient: {error}")
                        })?;
                        pending.promotions.listed_only = true;
                        delivery = pending;
                    } else {
                        // rc1's `AccountMention::receiving`, gone in v0.4.0: a private
                        // account that only receives takes part without spending authority.
                        mentions.push(if mention.identity.is_private() { mention.without_authorization() } else { mention });
                    }
                }
            }
        }
        if mentions.is_empty() {
            bail!("a token call needs a signer");
        }
        Ok((mentions, delivery))
    }

    /// This wallet's default public account: `defaults.public` from `names.json`, or the
    /// wallet's sole non-token public account when `names.json` names none.
    pub(crate) fn default_public_account(&self) -> Result<AccountId> {
        self.default_public_account_or(None)
    }

    /// [`Self::default_public_account`], whose error names `flag`, the option of this command
    /// that picks the account instead (`--claimant`, `--payer`, `--account`), when it has one.
    pub(crate) fn default_public_account_or(&self, flag: Option<&str>) -> Result<AccountId> {
        let defaults = load_defaults();
        if let Some(id) = defaults
            .public
            .as_deref()
            .and_then(|s| parse_account(s).ok())
            .filter(|id| self.wallet.get_account_initial_key(*id).is_some())
        {
            return Ok(id);
        }
        let token_accts: BTreeSet<String> = defaults.token_accounts.values().cloned().collect();
        let candidates: Vec<AccountId> = self
            .wallet
            .storage()
            .key_chain()
            .public_account_ids()
            .map(|(id, _)| id)
            .filter(|id| {
                let s = id.to_string();
                let key = format!("Public/{s}");
                !token_accts.contains(&s)
                    && !defaults
                        .labels
                        .get(&key)
                        .is_some_and(|label| label.starts_with("token:"))
            })
            .collect();
        if candidates.len() == 1 {
            return Ok(candidates[0]);
        }
        bail!("{}", no_default_public_account(candidates.len(), flag))
    }

    /// Finds this wallet's existing per-token public holding account for `definition`, if any.
    pub(crate) fn find_token_account(&self, definition: AccountId) -> Option<AccountId> {
        let defaults = load_defaults();
        if let Some(id) = defaults
            .token_accounts
            .get(&definition.to_string())
            .and_then(|s| parse_account(s).ok())
            .filter(|id| self.wallet.get_account_initial_key(*id).is_some())
        {
            return Some(id);
        }
        let want_label = token_account_label(definition);
        for (key, label) in &defaults.labels {
            if label == &want_label {
                if let Some(id) = key
                    .strip_prefix("Public/")
                    .and_then(|s| parse_account(s).ok())
                    .filter(|id| self.wallet.get_account_initial_key(*id).is_some())
                {
                    return Some(id);
                }
            }
        }
        None
    }

    /// Finds or creates (from the wallet seed) this wallet's per-token public keypair for
    /// `definition`, saved and labelled `token:<first 8 of definition>`. Does not touch the
    /// chain. Returns `(account_id, key_was_created)`.
    pub(crate) fn ensure_token_account_key(
        &mut self,
        definition: AccountId,
    ) -> Result<(AccountId, bool)> {
        if let Some(id) = self.find_token_account(definition) {
            let mut defaults = load_defaults();
            let def_key = definition.to_string();
            let id_str = id.to_string();
            let pub_key = format!("Public/{id_str}");
            let label = token_account_label(definition);
            let changed = defaults.token_accounts.get(&def_key).map(String::as_str)
                != Some(id_str.as_str())
                || defaults.labels.get(&pub_key).map(String::as_str) != Some(label.as_str());
            if changed {
                defaults.token_accounts.insert(def_key, id_str);
                defaults.labels.insert(pub_key, label);
                crate::save_defaults(&defaults)?;
            }
            return Ok((id, false));
        }
        let id = crate::new_account_saved(&mut self.wallet, false)?;
        let mut defaults = load_defaults();
        defaults
            .labels
            .insert(format!("Public/{id}"), token_account_label(definition));
        defaults
            .token_accounts
            .insert(definition.to_string(), id.to_string());
        crate::save_defaults(&defaults)?;
        Ok((id, true))
    }

    /// Reads an account's official token holding state under `token_program`, or `None` when
    /// the actor is empty. Refuses definitions and unreadable bytes.
    pub(crate) async fn official_holding_state(
        &self,
        token_program: AccountId,
        account: AccountId,
    ) -> Result<Option<official_token_core::TokenHolding>> {
        let state = self.actor_state_of(account, token_program).await?;
        if state.is_empty() {
            return Ok(None);
        }
        match borsh::from_slice::<official_token_core::TokenState>(&state) {
            Ok(official_token_core::TokenState::Holding(holding)) => Ok(Some(holding)),
            Ok(official_token_core::TokenState::Definition(_)) => {
                bail!("{account} is a token definition, not a holding")
            }
            Err(_) => bail!("{account} holds state the official token program did not write"),
        }
    }

    /// Initializes `token_account` as a zero holding of `definition` under `token_program`
    /// (`official_token_core::Message::InitializeHolding`, `token_account` signs, `fee_payer` pays).
    pub(crate) async fn initialize_official_holding(
        &mut self,
        token_program: AccountId,
        token_account: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<(HashType, u64)> {
        let mentions = vec![
            AccountIdentity::Public(token_account).select_program_actor_state(token_program),
            AccountIdentity::PublicNoSign(definition).select_program_actor_state(token_program),
        ];
        let programs = if crate::prover::can_run() {
            vec![(
                token_program,
                self.program_at(
                    token_program,
                    "NAMES_TOKEN_PROGRAM_ELF",
                    "names-token",
                    "the token program",
                )
                .await?,
            )]
        } else {
            Vec::new()
        };
        let message = initialize_holding_message(definition);
        self.submit_public_program_call(
            mentions,
            message,
            programs,
            fee_payer,
            UNCHECKED_TOKEN_CYCLES,
        )
        .await
    }

    /// Finds or creates this wallet's token account for `definition`, initializing its on-chain
    /// holding with `initialize-holding` if empty. Returns `(account_id, was_initialized)`.
    pub(crate) async fn ensure_token_account(
        &mut self,
        token_program: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<(AccountId, bool)> {
        let (id, _) = self.ensure_token_account_key(definition)?;
        match self.official_holding_state(token_program, id).await? {
            Some(holding) if holding.definition_id == definition => Ok((id, false)),
            Some(holding) => bail!(
                "token account Public/{id} already holds another token ({})",
                holding.definition_id
            ),
            None => {
                println!(
                    "initializing token account Public/{id} ({}) for {definition}",
                    token_account_label(definition)
                );
                self.initialize_official_holding(token_program, id, definition, fee_payer)
                    .await?;
                Ok((id, true))
            }
        }
    }

    /// Creates `owner`'s ATA for `definition` under `token_program` via `ata_core::Message::Create`.
    /// Anyone's ATA actor can create any owner's ATA; `fee_payer` is the root caller and pays.
    pub(crate) async fn create_ata(
        &mut self,
        ata_program: AccountId,
        token_program: AccountId,
        owner: AccountId,
        definition: AccountId,
        fee_payer: AccountId,
    ) -> Result<(AccountId, HashType, u64)> {
        let (ata, seed) = derive_ata(ata_program, token_program, owner, definition);
        let mentions = vec![
            AccountIdentity::Public(fee_payer).select_program_actor_state(ata_program),
            AccountIdentity::PublicPda {
                program: ata_program,
                seed,
            }
            .select_program_actor_state(token_program),
            AccountIdentity::PublicNoSign(definition).select_program_actor_state(token_program),
        ];
        let programs = if crate::prover::can_run() {
            vec![
                (
                    ata_program,
                    self.program_at(
                        ata_program,
                        "NAMES_ATA_PROGRAM_ELF",
                        "lez-ata",
                        "the ATA program",
                    )
                    .await?,
                ),
                (
                    token_program,
                    self.program_at(
                        token_program,
                        "NAMES_TOKEN_PROGRAM_ELF",
                        "names-token",
                        "the token program",
                    )
                    .await?,
                ),
            ]
        } else {
            Vec::new()
        };
        let message = ata_create_message(token_program, owner, definition);
        let (hash, block) = self
            .submit_public_program_call(
                mentions,
                message,
                programs,
                fee_payer,
                UNCHECKED_TOKEN_CYCLES,
            )
            .await?;
        Ok((ata, hash, block))
    }

    /// Moves `amount` from `owner`'s ATA into `token_account` (`ata_core::Message::Transfer`,
    /// `owner` signs at `owner@ata`, `token_account` must already be initialized).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn move_ata_to_token_account(
        &mut self,
        ata_program: AccountId,
        token_program: AccountId,
        owner: AccountId,
        definition: AccountId,
        token_account: AccountId,
        amount: u128,
        fee_payer: AccountId,
    ) -> Result<(HashType, u64)> {
        let (_, seed) = derive_ata(ata_program, token_program, owner, definition);
        let mentions = vec![
            AccountIdentity::Public(owner).select_program_actor_state(ata_program),
            AccountIdentity::PublicPda {
                program: ata_program,
                seed,
            }
            .select_program_actor_state(token_program),
            AccountIdentity::PublicNoSign(token_account).select_program_actor_state(token_program),
        ];
        let programs = if crate::prover::can_run() {
            vec![
                (
                    ata_program,
                    self.program_at(
                        ata_program,
                        "NAMES_ATA_PROGRAM_ELF",
                        "lez-ata",
                        "the ATA program",
                    )
                    .await?,
                ),
                (
                    token_program,
                    self.program_at(
                        token_program,
                        "NAMES_TOKEN_PROGRAM_ELF",
                        "names-token",
                        "the token program",
                    )
                    .await?,
                ),
            ]
        } else {
            Vec::new()
        };
        let message = ata_transfer_message(token_program, definition, token_account, amount);
        self.submit_public_program_call(
            mentions,
            message,
            programs,
            fee_payer,
            UNCHECKED_TOKEN_CYCLES,
        )
        .await
    }

    /// Simulates (when r0vm can run), sizes gas via `gas_limit_for`, checks the fee payer's
    /// balance, submits a public program transaction paid by `fee_payer`, and waits for
    /// inclusion. A simulation refusal prints the program's reason and sends nothing.
    pub(crate) async fn submit_public_program_call(
        &mut self,
        mentions: Vec<AccountMention>,
        message: Vec<u8>,
        programs: Vec<(AccountId, Program)>,
        fee_payer: AccountId,
        fallback_cycles: u64,
    ) -> Result<(HashType, u64)> {
        self.submit_public_program_call_with_spent(
            mentions,
            message,
            programs,
            fee_payer,
            0,
            fallback_cycles,
        )
        .await
    }

    /// Like [`Self::submit_public_program_call`], with `spent` native LEZ moving out of `fee_payer`
    /// in addition to the transaction fee (e.g. `names wrap`).
    pub(crate) async fn submit_public_program_call_with_spent(
        &mut self,
        mentions: Vec<AccountMention>,
        message: Vec<u8>,
        programs: Vec<(AccountId, Program)>,
        fee_payer: AccountId,
        spent: u128,
        fallback_cycles: u64,
    ) -> Result<(HashType, u64)> {
        if self.is_private(fee_payer) || self.wallet.get_account_initial_key(fee_payer).is_none() {
            bail!("the fee payer Public/{fee_payer} must be a public account of this wallet");
        }
        let paying = vec![AccountIdentity::Public(fee_payer).balance()];
        let before = self.held_by(&paying).await;
        let (cycles, limit) = if crate::prover::can_run() {
            let cycles = self.simulate(&mentions, &message, programs).await?;
            (cycles, gas_limit_for(cycles))
        } else {
            println!(
                "This computer can't check the call first. If the network refuses it, its whole fee reserve is still paid."
            );
            (fallback_cycles, crate::unchecked_limit(fallback_cycles))
        };
        let max_fee = self
            .check_payer(&paying, message.len(), spent, limit, cycles)
            .await?;
        if std::env::var_os("LOGOS_NAMES_DRY_RUN").is_some() {
            bail!("LOGOS_NAMES_DRY_RUN is set, so nothing was sent");
        }
        self.wallet.set_fee_params(wallet::FeeParams {
            gas_limit: Some(limit),
            max_fee: Some(max_fee),
            ..Default::default()
        });
        let sent = self
            .wallet
            .send_pub_tx_paid_by(mentions, 0, message, Some(fee_payer))
            .await;
        self.wallet.set_fee_params(wallet::FeeParams::default());
        self.sending = None;
        let hash = sent.context("the sequencer did not accept the transaction")?;
        crate::module::note_sent(&hash.to_string());
        println!("submitted {hash}");
        let (block, block_fee) = self
            .finish_landed(hash)
            .await
            .unapplied("the transaction")?;
        println!("applied in block {block}");
        let line = match block_fee {
            Some(paid) => Some(format!("fee paid: {paid}")),
            None => crate::fees::paid_line_of(before, self.held_by(&paying).await, spent),
        };
        if let Some(line) = line {
            println!("{line}");
        }
        Ok((hash, block))
    }

    /// Reads holdings across legacy token programs (e.g. `DtFUN7…`) using [`CanonicalCodec`].
    async fn legacy_token_holdings(
        &self,
        current_program: AccountId,
        legacy_programs: &[AccountId],
    ) -> Result<Vec<LegacyHoldingRow>> {
        let key_chain = self.wallet.storage().key_chain();
        let accounts: Vec<(bool, AccountId)> = key_chain
            .public_account_ids()
            .map(|(id, _)| (false, id))
            .chain(key_chain.private_account_ids().map(|(id, _)| (true, id)))
            .collect();
        let mut out = Vec::new();
        for &program in legacy_programs {
            if program == current_program {
                continue;
            }
            let legacy_tokens = Tokens {
                program,
                codec: Box::new(CanonicalCodec),
                is_official: false,
            };
            let mut names = BTreeMap::new();
            for &(private, account) in &accounts {
                let held = match self.held(&legacy_tokens, account).await {
                    Ok(held) => held,
                    Err(_) => continue,
                };
                for (definition, balance) in held {
                    out.push(LegacyHoldingRow {
                        program: program.to_string(),
                        legacy: true,
                        account: account_text(private, account),
                        private,
                        definition: definition.to_string(),
                        name: self.token_name(&legacy_tokens, &mut names, definition).await,
                        balance: balance.to_string(),
                    });
                }
            }
        }
        Ok(out)
    }

    /// Official token `list`: per definition, shows the token account balance and the ATA
    /// balance, plus any other wallet accounts holding it and any legacy (`DtFUN7…`) holdings.
    async fn token_list_official(
        &mut self,
        tokens: &Tokens,
        env: &TokenEnv,
        extra_definition: Option<AccountId>,
        json: bool,
    ) -> Result<()> {
        let rows = self.token_holdings(tokens, None).await?;
        let pending = self.token_pending(tokens).await?;
        let legacy = self
            .legacy_token_holdings(tokens.program, &env.legacy_tokens)
            .await?;
        let defaults = load_defaults();
        let owner = self.default_public_account().ok();

        let mut definitions: BTreeSet<AccountId> = BTreeSet::new();
        for row in &rows {
            if let Ok(def) = parse_account(&row.definition) {
                definitions.insert(def);
            }
        }
        for def_str in defaults.token_accounts.keys() {
            if let Ok(def) = parse_account(def_str) {
                definitions.insert(def);
            }
        }
        if let Some(def) = extra_definition {
            definitions.insert(def);
        }

        let mut names = BTreeMap::new();
        let mut by_definition = Vec::new();
        for def in definitions {
            let def_str = def.to_string();
            let name = self.token_name(tokens, &mut names, def).await;
            let token_account = self.find_token_account(def);
            let token_account_text = token_account.map(|id| format!("Public/{id}"));
            let token_account_balance = match token_account {
                Some(ta) => match self.official_holding_state(tokens.program, ta).await? {
                    Some(h) if h.definition_id == def => h.balance,
                    _ => 0,
                },
                None => 0,
            };
            let (ata_text, ata_balance) = match (env.ata_program, owner) {
                (Some(ata_prog), Some(owner_id)) => {
                    let (ata_id, _) = derive_ata(ata_prog, tokens.program, owner_id, def);
                    let bal = match self.official_holding_state(tokens.program, ata_id).await? {
                        Some(h) if h.definition_id == def => h.balance,
                        _ => 0,
                    };
                    (Some(ata_id.to_string()), bal)
                }
                _ => (None, 0),
            };
            let mut other = Vec::new();
            for row in &rows {
                if row.definition != def_str {
                    continue;
                }
                if token_account_text.as_deref() == Some(row.account.as_str()) {
                    continue;
                }
                other.push(HoldingRow {
                    account: row.account.clone(),
                    private: row.private,
                    definition: row.definition.clone(),
                    name: row.name.clone(),
                    balance: row.balance.clone(),
                });
            }
            by_definition.push(DefinitionSummaryRow {
                definition: def_str,
                name,
                token_account: token_account_text,
                token_account_balance: token_account_balance.to_string(),
                ata: ata_text,
                ata_balance: ata_balance.to_string(),
                other,
            });
        }

        if json {
            println!(
                "{}",
                serde_json::json!({
                    "holdings": rows,
                    "by_definition": by_definition,
                    "legacy": legacy,
                    "pending": pending,
                })
            );
            return Ok(());
        }

        if by_definition.is_empty() && legacy.is_empty() {
            println!("no tokens held");
        }
        for row in &by_definition {
            let name = row.name.as_deref().unwrap_or("(unknown token)");
            println!("{name}  {}", row.definition);
            // Whole tokens beside base units for a token the profile lists; base units otherwise.
            let shown = |balance: &str| match (parse_account(&row.definition), balance.parse::<u128>()) {
                (Ok(definition), Ok(amount)) if env.amounts.known(definition).is_some() => env.amounts.show(definition, amount, name),
                _ => balance.to_owned(),
            };
            match &row.token_account {
                Some(acct) => {
                    println!("  token account  {}  ({acct})", shown(&row.token_account_balance));
                }
                None => {
                    println!("  token account  {}  (not created)", shown(&row.token_account_balance));
                }
            }
            if let Some(ata) = &row.ata {
                println!("  ATA            {}  ({ata})", shown(&row.ata_balance));
            }
            for extra in &row.other {
                println!("  other          {}  ({})", shown(&extra.balance), extra.account);
            }
        }
        print_legacy_rows(&legacy);
        if !pending.is_empty() {
            println!("waiting to be received (`names token receive`):");
            for row in &pending {
                let name = row.name.as_deref().unwrap_or("(unknown token)");
                println!(
                    "  {}  {name}  {}  to Private/{}",
                    row.amount, row.definition, row.to
                );
            }
        }
        Ok(())
    }

    /// Keeps waiting for a preparing step of a send whose first wait ended [`crate::NotSeenYet`],
    /// while the whole send (`started`: when its first step began) is under [`PREP_WAIT_S`]
    /// old. Any other error (a revert, a refusal) is returned as it is.
    async fn land_prep_step(&mut self, error: anyhow::Error, step: usize, of: usize, what: &str, started: std::time::Instant) -> Result<(HashType, u64)> {
        let mut error = error;
        loop {
            let late = error.chain().find_map(|cause| cause.downcast_ref::<crate::NotSeenYet>()).cloned();
            let Some(late) = late else { return Err(error) };
            let waited = started.elapsed().as_secs();
            if !prep_waits_on(waited) {
                bail!("{}", send_not_finished(step, of, what, late.hash, waited));
            }
            println!("still waiting for step {step}/{of}'s block ({} min so far); the transfer is sent once it lands", waited / 60);
            match self.finish_landed(late.hash).await {
                Ok((block, fee)) => {
                    println!("applied in block {block}");
                    if let Some(fee) = fee {
                        println!("fee paid: {fee}");
                    }
                    return Ok((late.hash, block));
                }
                Err(again) => error = again,
            }
        }
    }

    /// Official token `send`: when `explicit_from` is `None`, spends from this wallet's token
    /// account first (moving shortfall from ATA → token account first if needed); when
    /// `explicit_from` is `Some(account)`, spends strictly from that public holding account with
    /// no ATA top-up. In both cases creates the recipient's ATA in a prior transaction when
    /// missing, and transfers to the recipient's ATA (or already-initialized holding).
    #[allow(clippy::too_many_arguments)]
    async fn official_token_send(
        &mut self,
        tokens: &Tokens,
        ata_program: AccountId,
        definition: AccountId,
        amount: u128,
        to: &To,
        explicit_from: Option<AccountId>,
        amounts: &crate::amounts::Amounts,
    ) -> Result<(HashType, u64)> {
        let token = self.token_definition(tokens, definition).await?;
        let show = |amount: u128| amounts.show_plain(definition, amount, &token.name);
        let show_num = |amount: u128| amounts.show_number(definition, amount);
        let owner = self.default_public_account()?;
        let (recipient_holding, recipient_ata_to_create, shown_to) = match to {
            To::Name(name) => {
                let identity = self.payee(name, true, false).await?;
                let recipient_owner = identity.account_id();
                let (ata, _) = derive_ata(ata_program, tokens.program, recipient_owner, definition);
                let create = match self.official_holding_state(tokens.program, ata).await? {
                    None => Some(recipient_owner),
                    Some(h) if h.definition_id == definition => None,
                    Some(h) => bail!(
                        "{name}'s ATA ({ata}) already holds another token ({})",
                        h.definition_id
                    ),
                };
                (ata, create, format!("{name}'s ATA ({ata})"))
            }
            To::Public(account) => {
                let state = self.actor_state_of(*account, tokens.program).await?;
                if !state.is_empty() {
                    if let Ok(official_token_core::TokenState::Definition(_)) =
                        borsh::from_slice::<official_token_core::TokenState>(&state)
                    {
                        bail!("{account} is a token definition, not a recipient account");
                    }
                    if let Ok(official_token_core::TokenState::Holding(h)) =
                        borsh::from_slice::<official_token_core::TokenState>(&state)
                    {
                        if h.definition_id == definition {
                            (
                                *account,
                                None,
                                format!("Public/{account}"),
                            )
                        } else {
                            let (ata, _) =
                                derive_ata(ata_program, tokens.program, *account, definition);
                            let create =
                                match self.official_holding_state(tokens.program, ata).await? {
                                    None => Some(*account),
                                    Some(ah) if ah.definition_id == definition => None,
                                    Some(ah) => bail!(
                                        "{account}'s ATA ({ata}) holds another token ({})",
                                        ah.definition_id
                                    ),
                                };
                            (ata, create, format!("{account}'s ATA ({ata})"))
                        }
                    } else {
                        bail!("{account} holds state the official token program did not write");
                    }
                } else {
                    let (ata, _) = derive_ata(ata_program, tokens.program, *account, definition);
                    let create = match self.official_holding_state(tokens.program, ata).await? {
                        None => Some(*account),
                        Some(h) if h.definition_id == definition => None,
                        Some(h) => bail!(
                            "{account}'s ATA ({ata}) holds another token ({})",
                            h.definition_id
                        ),
                    };
                    (ata, create, format!("{account}'s ATA ({ata})"))
                }
            }
            To::Private(_) | To::Keys { .. } => {
                bail!("automatic ATA sends target a name or public account");
            }
        };

        let (existing_ta, own_ata, steps, ta_balance) = if let Some(from_id) = explicit_from {
            if self.is_private(from_id) || self.wallet.get_account_initial_key(from_id).is_none() {
                bail!("this wallet does not hold the key of Public/{from_id}");
            }
            if from_id == recipient_holding {
                bail!("Public/{from_id} would be sending to itself");
            }
            let held = match self.official_holding_state(tokens.program, from_id).await? {
                Some(h) if h.definition_id == definition => h.balance,
                Some(h) => bail!(
                    "Public/{from_id} holds another token ({})",
                    h.definition_id
                ),
                None => 0,
            };
            check_spend(held, amount, &format!("Public/{from_id}"), &token.name)?;
            let (own_ata, _) = derive_ata(ata_program, tokens.program, owner, definition);
            let mut steps = Vec::new();
            if let Some(recipient_owner) = recipient_ata_to_create {
                steps.push(SendStep::CreateRecipientAta {
                    owner: recipient_owner,
                    ata: recipient_holding,
                    definition,
                });
            }
            steps.push(SendStep::Transfer {
                to: recipient_holding,
                amount,
            });
            (Some(from_id), own_ata, steps, 0)
        } else {
            let existing_ta = self.find_token_account(definition);
            if existing_ta == Some(recipient_holding) {
                bail!("Public/{recipient_holding} would be sending to itself");
            }
            let (ta_initialized, ta_balance) = match existing_ta {
                Some(ta) => match self.official_holding_state(tokens.program, ta).await? {
                    Some(h) if h.definition_id == definition => (true, h.balance),
                    Some(h) => bail!(
                        "token account Public/{ta} holds another token ({})",
                        h.definition_id
                    ),
                    None => (false, 0),
                },
                None => (false, 0),
            };
            let (own_ata, _) = derive_ata(ata_program, tokens.program, owner, definition);
            let ata_balance = match self.official_holding_state(tokens.program, own_ata).await? {
                Some(h) if h.definition_id == definition => h.balance,
                _ => 0,
            };

            let steps = plan_official_send(
                definition,
                amount,
                ta_initialized,
                ta_balance,
                ata_balance,
                recipient_holding,
                recipient_ata_to_create,
            )?;
            (existing_ta, own_ata, steps, ta_balance)
        };

        if steps.len() > 1 {
            println!(
                "plan ({} steps) to send {} to {shown_to}:",
                steps.len(),
                show(amount)
            );
            if let Some(top_up) = steps.iter().find_map(|step| match *step {
                SendStep::MoveAtaToTokenAccount { amount, .. } => Some(amount),
                _ => None,
            }) {
                if let Some(note) = split_send_note(ta_balance, top_up, amount, &show, &show_num) {
                    println!("{note}");
                }
            }
            for (idx, step) in steps.iter().enumerate() {
                println!(
                    "  {}. {}",
                    idx + 1,
                    describe_send_step(step, &token.name, &show, own_ata, existing_ta)
                );
            }
        } else {
            println!("sending {} to {shown_to}", show(amount));
        }

        // Every step's fee is checked before the first is sent: a send must not stop for funds
        // after its top-up landed.
        if steps.len() > 1 {
            let quote = sequencer_service_rpc::RpcClient::get_fee_state(self.wallet.client()).await?;
            let checked = crate::prover::can_run();
            let cycles = if checked { TOKEN_STEP_PAID_CYCLES } else { UNCHECKED_TOKEN_CYCLES };
            let limit = if checked { gas_limit_for(TOKEN_STEP_PAID_CYCLES) } else { crate::unchecked_limit(UNCHECKED_TOKEN_CYCLES) };
            let reserve = crate::fees::public(&quote, cycles, limit, TOKEN_STEP_BYTES).at_most;
            let paid = crate::fees::public(&quote, TOKEN_STEP_PAID_CYCLES, limit, TOKEN_STEP_BYTES).about;
            let need = send_fee_need(reserve, paid, steps.len());
            let balance = self.wallet.get_account_balance(owner).await?;
            if balance < need {
                bail!(
                    "Public/{owner} holds {} LEZ; this send takes {} steps and needs about {} held for fees while it runs. Nothing was sent.",
                    crate::chain::grouped(balance),
                    steps.len(),
                    crate::chain::grouped(need),
                );
            }
        }

        let mut token_account = existing_ta;
        let mut last_tx = None;
        let of = steps.len();
        let started = std::time::Instant::now();
        // The accounts this send changes, for the module to read again when it ends.
        if let Some(ta) = token_account {
            println!("touches Public/{owner} Public/{ta}");
        }
        if let To::Public(account) = to {
            println!("touches Public/{account}");
        }
        for (idx, step) in steps.iter().enumerate() {
            let what = describe_send_step(step, &token.name, &show, own_ata, token_account);
            if of > 1 {
                println!("step {}/{of}: {what}", idx + 1);
            }
            match *step {
                SendStep::InitializeTokenAccount { definition } => {
                    let ta = match self.ensure_token_account(tokens.program, definition, owner).await {
                        Ok((ta, _)) => ta,
                        Err(error) => {
                            self.land_prep_step(error, idx + 1, of, &what, started).await?;
                            self.ensure_token_account_key(definition)?.0
                        }
                    };
                    println!("touches Public/{owner} Public/{ta}");
                    token_account = Some(ta);
                }
                SendStep::MoveAtaToTokenAccount { definition, amount } => {
                    let ta = token_account.ok_or_else(|| anyhow!("token account missing"))?;
                    let sent = self
                        .move_ata_to_token_account(ata_program, tokens.program, owner, definition, ta, amount, owner)
                        .await;
                    last_tx = Some(match sent {
                        Ok(landed) => landed,
                        Err(error) => self.land_prep_step(error, idx + 1, of, &what, started).await?,
                    });
                }
                SendStep::CreateRecipientAta { owner: recipient_owner, definition, .. } => {
                    let sent = self
                        .create_ata(ata_program, tokens.program, recipient_owner, definition, owner)
                        .await;
                    last_tx = Some(match sent {
                        Ok((_, hash, block)) => (hash, block),
                        Err(error) => self.land_prep_step(error, idx + 1, of, &what, started).await?,
                    });
                }
                SendStep::Transfer { to, amount } => {
                    let ta = token_account.ok_or_else(|| anyhow!("token account missing"))?;
                    // Sent only when the chain shows the token account covers it now (a
                    // dropped block would make an unchecked transfer revert and pay its reserve).
                    let mut held = 0;
                    for attempt in 0..3 {
                        held = match self.official_holding_state(tokens.program, ta).await? {
                            Some(holding) if holding.definition_id == definition => holding.balance,
                            _ => 0,
                        };
                        if held >= amount {
                            break;
                        }
                        if attempt < 2 {
                            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                        }
                    }
                    if held < amount {
                        bail!("{}", transfer_not_covered(idx + 1, of, held, amount, ta));
                    }
                    let mentions = vec![
                        AccountIdentity::Public(ta).select_program_actor_state(tokens.program),
                        AccountIdentity::PublicNoSign(to)
                            .select_program_actor_state(tokens.program),
                    ];
                    let programs = if crate::prover::can_run() {
                        vec![(
                            tokens.program,
                            self.program_at(
                                tokens.program,
                                "NAMES_TOKEN_PROGRAM_ELF",
                                "names-token",
                                "the token program",
                            )
                            .await?,
                        )]
                    } else {
                        Vec::new()
                    };
                    let message =
                        borsh::to_vec(&official_token_core::Message::Transfer { to, amount })
                            .expect("Transfer serializes");
                    last_tx = Some(
                        self.submit_public_program_call(
                            mentions,
                            message,
                            programs,
                            owner,
                            UNCHECKED_TOKEN_CYCLES,
                        )
                        .await?,
                    );
                }
            }
        }
        last_tx.ok_or_else(|| anyhow!("send plan executed no transactions"))
    }

    /// Claims test tokens from Logos's `token_mint_authority` faucet into this wallet's token
    /// account for `definition` (runbook §14 actor list). A fresh token account signs its own
    /// initialization in the same transaction.
    async fn token_claim(
        &mut self,
        tokens: &Tokens,
        faucet_program: AccountId,
        definition: AccountId,
        claimant: AccountId,
        fee_payer: AccountId,
        json: bool,
        amounts: &crate::amounts::Amounts,
    ) -> Result<()> {
        if self.is_private(claimant) || self.wallet.get_account_initial_key(claimant).is_none() {
            bail!("the claimant Public/{claimant} must be a public account of this wallet");
        }
        let token = self.token_definition(tokens, definition).await?;
        let authority =
            token_mint_authority_core::compute_mint_authority_pda(faucet_program, tokens.program);
        if token.authority != Some(authority) {
            bail!(
                "{} ({definition}) is not faucet-claimable under faucet {faucet_program}: expected mint authority {authority}, found {}",
                token.name,
                token
                    .authority
                    .map_or_else(|| "none (fixed supply)".to_owned(), |id| id.to_string())
            );
        }
        let allowance = token_mint_authority_core::compute_mint_allowance_pda(
            faucet_program,
            tokens.program,
            claimant,
            definition,
        );

        let (token_account, _) = self.ensure_token_account_key(definition)?;
        let fresh = match self
            .official_holding_state(tokens.program, token_account)
            .await?
        {
            None => true,
            Some(h) if h.definition_id == definition => false,
            Some(h) => bail!(
                "token account Public/{token_account} already holds another token ({})",
                h.definition_id
            ),
        };

        // Pre-check cooldown when r0vm can't run locally (when r0vm runs, simulation itself
        // surfaces the program's exact refusal and sends nothing).
        if !crate::prover::can_run() {
            let state = self.actor_state_of(allowance, faucet_program).await?;
            if !state.is_empty() {
                if let Ok(token_mint_authority_core::FaucetState::Allowance { last_mint_ms }) =
                    borsh::from_slice(&state)
                {
                    let ready_at =
                        last_mint_ms.saturating_add(token_mint_authority_core::MINT_COOLDOWN_MS);
                    let now = self.now().await;
                    if now < ready_at {
                        bail!(
                            "FaucetMint cooldown has not elapsed (next claim for {} by Public/{claimant} in {}, at {})",
                            token.name,
                            format_duration_ms(ready_at.saturating_sub(now)),
                            crate::readable(ready_at),
                        );
                    }
                }
            }
        }

        let clock = clock_core::clock_actor();
        let mentions = faucet_claim_mentions(
            faucet_program,
            tokens.program,
            claimant,
            definition,
            token_account,
            fresh,
        );

        let programs = if crate::prover::can_run() {
            vec![
                (
                    faucet_program,
                    self.program_at(
                        faucet_program,
                        "NAMES_FAUCET_PROGRAM_ELF",
                        "lez-faucet",
                        "the faucet program",
                    )
                    .await?,
                ),
                (
                    tokens.program,
                    self.program_at(
                        tokens.program,
                        "NAMES_TOKEN_PROGRAM_ELF",
                        "names-token",
                        "the token program",
                    )
                    .await?,
                ),
                (
                    clock.program_account_id,
                    self.program_at(
                        clock.program_account_id,
                        "LOGOS_NAMES_CLOCK_ELF",
                        "lez-clock",
                        "the network clock",
                    )
                    .await?,
                ),
            ]
        } else {
            Vec::new()
        };

        let grant = token_mint_authority_core::FAUCET_MINT_AMOUNT;
        println!(
            "claiming {grant} {} from faucet into Public/{token_account} ({})",
            token.name,
            token_account_label(definition)
        );
        let message = faucet_mint_message(tokens.program, definition, token_account);
        let (hash, block) = self
            .submit_public_program_call(
                mentions,
                message,
                programs,
                fee_payer,
                UNCHECKED_FAUCET_CYCLES,
            )
            .await?;

        if json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "definition": definition.to_string(),
                    "name": token.name,
                    "amount": grant.to_string(),
                    "account": format!("Public/{token_account}"),
                    "claimant": format!("Public/{claimant}"),
                    "scale": amounts.json_scale(definition),
                })
            );
        } else {
            println!("claimed {} into Public/{token_account}", amounts.show(definition, grant, &token.name));
        }
        Ok(())
    }
}

fn print_legacy_rows(legacy: &[LegacyHoldingRow]) {
    if legacy.is_empty() {
        return;
    }
    println!("legacy tokens:");
    for row in legacy {
        let name = row.name.as_deref().unwrap_or("(unknown token)");
        let prog_short: String = row.program.chars().take(8).collect();
        println!(
            "  {}  {name}  {}  ({}; legacy {prog_short}…)",
            row.balance, row.definition, row.account
        );
    }
}

fn definition_json(definition: AccountId, found: &Definition) -> serde_json::Value {
    serde_json::json!({
        "definition": definition.to_string(),
        "name": found.name,
        "supply": found.supply.to_string(),
        "authority": found.authority.map(|authority| authority.to_string()),
    })
}


/// What to do when no public account is the default: none yet (`names setup`), or several and
/// none chosen (`names module account-use`, or the command's own option).
fn no_default_public_account(public_accounts: usize, flag: Option<&str>) -> String {
    let choose = match flag {
        Some(flag) => format!("pass {flag} Public/<id>, or make one the default with `names module account-use Public/<id>`"),
        None => "make one the default with `names module account-use Public/<id>`".to_owned(),
    };
    if public_accounts == 0 {
        match flag {
            Some(flag) => format!("this wallet has no public account yet: run `names setup` first, or pass {flag} Public/<id>"),
            None => "this wallet has no public account yet: run `names setup` first".to_owned(),
        }
    } else {
        format!("this wallet has {public_accounts} public accounts and none is the default: {choose}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> AccountId {
        AccountId::new([byte; 32])
    }

    /// The v5 bridge's wrapped Sepolia ETH definition (`Dx5tbzn54vKJiMYmjuYV3uuhi4eNwqnzZys7EqT3gj9z`)
    /// as the bridge test network held it on 2026-11-19 (`getAccount`, the bytes under the token
    /// program 5w6nTkft…): authority `Some(Authority::Program(<the v5 bridge>))`.
    const V5_WETH_DEFINITION: &str = "01001800000057726170706564205365706f6c696120455448202876352900007862a441a7100000000000000000000101b0e26e1628be4dd9d35319baf2075ffa260c13af3c43abd8ebd1b34d0a7dd3a9";

    #[test]
    fn a_wrapped_tokens_definition_is_read_by_the_bridge_codec_only() {
        let state = hex::decode(V5_WETH_DEFINITION).unwrap();
        // The prototype's layout leaves a byte over: it is no token to it (why `bridge` exists).
        assert_eq!(PrototypeCodec.definition(&state), None);
        let read = BridgeCodec.definition(&state).expect("a bridge token definition");
        assert_eq!(read.name, "Wrapped Sepolia ETH (v5)");
        assert_eq!(read.supply, u128::from_le_bytes(hex::decode("00007862a441a7100000000000000000").unwrap().try_into().unwrap()));
        assert_eq!(read.authority, None, "a program's authority is no account this wallet signs for");
        assert!(BridgeCodec.holdings(&state).unwrap().is_empty(), "a definition holds nothing");
        // An account authority is read as the account.
        let own = borsh::to_vec(&bridge_wire::State::Definition(bridge_wire::Definition::Fungible {
            name: "Demo".to_owned(),
            total_supply: 5,
            metadata_id: None,
            authority: Some(bridge_wire::Authority::Account(id(7))),
        }))
        .unwrap();
        assert_eq!(BridgeCodec.definition(&own).unwrap().authority, Some(id(7)));
        // Holdings, transfers and credits are the prototype's bytes.
        let holdings = borsh::to_vec(&token_core::TokenState::Holdings([(id(1), 10u128)].into_iter().collect())).unwrap();
        assert_eq!(BridgeCodec.holdings(&holdings).unwrap(), PrototypeCodec.holdings(&holdings).unwrap());
        assert_eq!(BridgeCodec.transfer(id(1), id(2), id(3), 250), PrototypeCodec.transfer(id(1), id(2), id(3), 250));
        assert_eq!(
            borsh::to_vec(&bridge_wire::Message::Transfer { definition: id(1), to: id(3), amount: 250 }).unwrap(),
            BridgeCodec.transfer(id(1), id(2), id(3), 250).message
        );
        let credit = borsh::to_vec(&token_core::Message::Credit { definition: id(1), amount: 9 }).unwrap();
        assert_eq!(BridgeCodec.credit(&credit), Some((id(1), 9)));
        // A new token's authority is written as the bridge program reads it.
        let create = BridgeCodec.create(id(4), "Demo", 100, Some(id(2)), id(2));
        assert_eq!(create.message[0], 1);
        assert_eq!(
            borsh::from_slice::<bridge_wire::Message>(&create.message).unwrap(),
            bridge_wire::Message::NewFungibleDefinition { name: "Demo".to_owned(), total_supply: 100, mint_authority: Some(bridge_wire::Authority::Account(id(2))), supply_to: id(2) }
        );
        assert!(codec("bridge").is_ok());
        match codec("nope") {
            Err(error) => assert!(error.to_string().contains("prototype, bridge")),
            Ok(_) => panic!("an unknown codec is refused"),
        }
    }

    #[test]
    fn the_prototype_codec_writes_the_programs_messages() {
        let codec = PrototypeCodec;
        let transfer = codec.transfer(id(1), id(2), id(3), 250);
        assert_eq!(transfer.message[0], 0, "Transfer is variant 0");
        assert_eq!(
            borsh::from_slice::<token_core::Message>(&transfer.message).unwrap(),
            token_core::Message::Transfer {
                definition: id(1),
                to: id(3),
                amount: 250
            }
        );
        assert_eq!(
            transfer.roles,
            vec![Role::Signer(id(2)), Role::Credited(id(3))]
        );

        let create = codec.create(id(4), "Demo", 1_000_000, Some(id(2)), id(2));
        assert_eq!(create.message[0], 1, "NewFungibleDefinition is variant 1");
        assert_eq!(
            borsh::from_slice::<token_core::Message>(&create.message).unwrap(),
            token_core::Message::NewFungibleDefinition {
                name: "Demo".to_owned(),
                total_supply: 1_000_000,
                mint_authority: Some(id(2)),
                supply_to: id(2),
            }
        );
        assert_eq!(
            create.roles,
            vec![Role::Signer(id(4)), Role::Credited(id(2))]
        );

        let mint = codec.mint(id(1), id(2), id(3), 5);
        assert_eq!(mint.message[0], 2, "Mint is variant 2");
        assert_eq!(
            mint.roles,
            vec![
                Role::Signer(id(2)),
                Role::Reached(id(1)),
                Role::Credited(id(3))
            ]
        );
        // A definition that is its own authority takes the mint itself.
        let own = codec.mint(id(1), id(1), id(3), 5);
        assert_eq!(own.roles, vec![Role::Signer(id(1)), Role::Credited(id(3))]);
    }

    #[test]
    fn the_prototype_codec_reads_holdings_definitions_and_credits() {
        let codec = PrototypeCodec;
        assert!(
            codec.holdings(&[]).unwrap().is_empty(),
            "empty state holds nothing"
        );
        let held: Holdings = [(id(1), 7), (id(2), u128::MAX)].into();
        let state = borsh::to_vec(&token_core::TokenState::Holdings(held.clone())).unwrap();
        assert_eq!(codec.holdings(&state).unwrap(), held);
        assert_eq!(codec.definition(&state), None);

        let definition =
            token_core::TokenState::Definition(token_core::TokenDefinition::Fungible {
                name: "Demo".to_owned(),
                total_supply: 9,
                metadata_id: None,
                authority: Some(id(3)),
            });
        let state = borsh::to_vec(&definition).unwrap();
        assert!(
            codec.holdings(&state).unwrap().is_empty(),
            "a definition holds no balances"
        );
        assert_eq!(
            codec.definition(&state),
            Some(Definition {
                name: "Demo".to_owned(),
                supply: 9,
                authority: Some(id(3))
            })
        );
        assert!(
            codec.holdings(&[9, 9, 9]).is_err(),
            "state the program never writes is refused"
        );

        let credit = borsh::to_vec(&token_core::Message::Credit {
            definition: id(1),
            amount: 200,
        })
        .unwrap();
        assert_eq!(credit[0], 5, "Credit is variant 5");
        assert_eq!(codec.credit(&credit), Some((id(1), 200)));
        assert_eq!(
            codec.credit(&codec.transfer(id(1), id(2), id(3), 1).message),
            None
        );
        assert_eq!(codec.credit(&[0xff]), None);
    }

    #[test]
    fn a_recipient_is_a_name_an_account_or_keys() {
        let account = id(7);
        assert_eq!(
            parse_to(&format!("Public/{account}")),
            Ok(To::Public(account))
        );
        assert_eq!(parse_to(&account.to_string()), Ok(To::Public(account)));
        assert_eq!(
            parse_to(&format!("Private/{account}")),
            Ok(To::Private(account))
        );
        assert_eq!(parse_to("alice"), Ok(To::Name("alice".to_owned())));
        assert_eq!(parse_to("@Alice"), Ok(To::Name("alice".to_owned())));
        // `lns:` is a way of writing a name, not a key pair.
        assert_eq!(parse_to("lns:alice"), Ok(To::Name("alice".to_owned())));
        let keys = format!("{}:{}", "ab".repeat(32), "02".repeat(33));
        assert_eq!(
            parse_to(&keys),
            Ok(To::Keys {
                npk: [0xab; 32],
                vpk: vec![2; 33]
            })
        );
        assert!(
            parse_to(&format!("{}:", "ab".repeat(32))).is_err(),
            "keys need a viewing key"
        );
        assert!(parse_to("Public/nope").is_err());
        assert!(parse_to("not a name!").is_err());
    }

    #[test]
    fn a_sender_is_a_setup_account_or_an_account() {
        assert_eq!(parse_from("public"), Ok(Origin::SetupPublic));
        assert_eq!(parse_from("Private"), Ok(Origin::SetupPrivate));
        assert_eq!(
            parse_from(&format!("Private/{}", id(4))),
            Ok(Origin::Account(id(4)))
        );
        assert!(parse_from("alice").is_err());
    }

    #[test]
    fn amounts_are_positive_and_fit() {
        assert_eq!(parse_amount("250"), Ok(250));
        assert_eq!(parse_amount("1_000,000"), Ok(1_000_000));
        assert_eq!(parse_amount(&u128::MAX.to_string()), Ok(u128::MAX));
        assert!(parse_amount("0").is_err());
        // grouped-amount-leading-zero: refused like 1,5, not read as 1.
        for bad in ["0,001", "0,100", "00,001", "0_001", "1,5"] {
            assert!(parse_amount(bad).unwrap_err().contains("groups of three"), "{bad}");
        }
        assert!(parse_amount("-1").is_err());
        assert!(parse_amount("1.5").is_err());
        assert!(parse_amount("1,5").is_err());
        assert!(parse_amount(",7").is_err());
        assert!(parse_amount("").is_err());
        assert!(
            parse_amount("340282366920938463463374607431768211456").is_err(),
            "2^128 overflows"
        );
    }

    /// The app and the Basecamp module read every amount from this same table, so the
    /// CLI, the module and every field in the app accept and refuse the same text with
    /// the same words (amount-comma-stripped-in-bridge-token-send).
    #[test]
    fn every_amount_is_read_as_the_app_and_the_module_read_it() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../basecamp-module/rust-lib/src/amounts.json")).unwrap();
        for case in table["accept"].as_array().unwrap() {
            let (typed, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            assert_eq!(parse_amount(typed).map(|amount| amount.to_string()).as_deref(), Ok(want), "{typed:?}");
        }
        for case in table["refuse"].as_array().unwrap() {
            let (typed, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            assert_eq!(parse_amount(typed), Err(want.to_owned()), "{typed:?}");
        }
    }

    #[test]
    fn sends_and_credits_are_checked_before_proving() {
        assert!(check_spend(250, 250, "B", "Demo").is_ok());
        assert!(check_spend(250, 251, "B", "Demo").is_err());
        assert!(check_spend(250, 0, "B", "Demo").is_err());

        let held: Holdings = [(id(1), u128::MAX - 1)].into();
        assert!(check_credit(&held, &id(1), 1, Some(32), "B").is_ok());
        assert!(
            check_credit(&held, &id(1), 2, Some(32), "B").is_err(),
            "the balance would overflow"
        );
        let full: Holdings = (0..32).map(|n| (id(n), 1)).collect();
        assert!(
            check_credit(&full, &id(5), 1, Some(32), "B").is_ok(),
            "a kind it holds already fits"
        );
        assert!(
            check_credit(&full, &id(200), 1, Some(32), "B").is_err(),
            "a 33rd kind does not"
        );
        assert!(check_credit(&full, &id(200), 1, None, "B").is_ok());
    }

    #[test]
    fn mints_are_checked_before_sending() {
        let token = Definition {
            name: "Demo".to_owned(),
            supply: u128::MAX - 5,
            authority: Some(id(2)),
        };
        assert!(check_mint(&token, id(2), 5).is_ok());
        assert!(
            check_mint(&token, id(2), 6).is_err(),
            "the supply would overflow"
        );
        assert!(
            check_mint(&token, id(3), 1).is_err(),
            "only the authority mints"
        );
        let fixed = Definition {
            authority: None,
            ..token
        };
        assert!(check_mint(&fixed, id(2), 1).is_err());
        assert!(check_token_name("Demo", 64).is_ok());
        assert!(check_token_name("", 64).is_err());
        assert!(check_token_name(&"x".repeat(65), 64).is_err());
    }

    #[test]
    fn only_known_codecs_are_chosen() {
        assert!(codec("prototype").is_ok());
        assert!(codec("canonical").is_ok());
        assert!(codec("official").is_ok());
        assert!(codec("unknown").is_err());
        assert!(Tokens::select(Some(id(9)), "prototype").is_ok());
    }

    /// A canonical holding as the program writes it: tag 1, the definition, the balance.
    fn canonical_holding_state(definition: u8, balance: u128) -> Vec<u8> {
        let mut state = vec![1];
        state.extend_from_slice(&[definition; 32]);
        state.extend_from_slice(&balance.to_le_bytes());
        state
    }

    /// Names 0.21 round 6 (R6-3): the canonical token program's holdings, definitions, credits
    /// and transfers, in its own layout.
    #[test]
    fn the_canonical_codec_reads_and_writes_the_canonical_layout() {
        let holding = canonical_holding_state(4, 32_581_543);
        let held = CanonicalCodec.holdings(&holding).unwrap();
        assert_eq!(held.into_iter().collect::<Vec<_>>(), vec![(id(4), 32_581_543)]);
        assert!(CanonicalCodec.holdings(&[]).unwrap().is_empty());
        assert_eq!(CanonicalCodec.definition(&holding), None);
        assert!(CanonicalCodec.holdings(&[9, 9, 9]).is_err());
        // A definition: tag 0, the name (u32 length), the supply, the authority.
        let mut fixed = vec![0];
        fixed.extend_from_slice(&8_u32.to_le_bytes());
        fixed.extend_from_slice(b"VESTTEST");
        fixed.extend_from_slice(&1_000_u128.to_le_bytes());
        let mut mintable = fixed.clone();
        fixed.push(0);
        mintable.push(1);
        mintable.extend_from_slice(&[7; 32]);
        assert_eq!(
            CanonicalCodec.definition(&mintable),
            Some(Definition { name: "VESTTEST".into(), supply: 1_000, authority: Some(id(7)) })
        );
        assert_eq!(CanonicalCodec.definition(&fixed), Some(Definition { name: "VESTTEST".into(), supply: 1_000, authority: None }));
        assert!(CanonicalCodec.holdings(&mintable).unwrap().is_empty(), "a definition holds nothing");
        // Transfer { to, amount }: tag 2, the recipient, the amount (u128 LE); the sender signs.
        let call = CanonicalCodec.transfer(id(4), id(1), id(2), 1_000_000);
        let mut want = vec![2];
        want.extend_from_slice(&[2; 32]);
        want.extend_from_slice(&1_000_000_u128.to_le_bytes());
        assert_eq!(call.message, want);
        assert_eq!(call.roles, vec![Role::Signer(id(1)), Role::Credited(id(2))]);
        // A credit: Internal::IncreaseBalance { definition, amount } (tag 0).
        let mut credit = vec![0];
        credit.extend_from_slice(&[4; 32]);
        credit.extend_from_slice(&5_u128.to_le_bytes());
        assert_eq!(CanonicalCodec.credit(&credit), Some((id(4), 5)));
        // Mint is tag 4 and NewDefinition tag 0, as the canonical enum orders them.
        assert_eq!(CanonicalCodec.mint(id(4), id(7), id(2), 5).message[0], 4);
        assert_eq!(CanonicalCodec.create(id(4), "VESTTEST", 1_000, None, id(2)).message[0], 0);
        assert_eq!(CanonicalCodec.max_holdings(), Some(1));
        assert!(!CanonicalCodec.credits_unread_recipients(), "never to keys it can't check");
        assert!(PrototypeCodec.credits_unread_recipients() && BridgeCodec.credits_unread_recipients());
        // A recipient holding another token can't take this one; an empty one can be tried.
        let other = CanonicalCodec.holdings(&canonical_holding_state(5, 1)).unwrap();
        assert!(check_credit(&other, &id(4), 1, CanonicalCodec.max_holdings(), "Public/x").is_err());
    }

    /// The network profile's token program is read with the canonical codec; another program,
    /// or another codec asked for, is not.
    #[test]
    fn the_profile_s_token_program_is_spoken_with_the_canonical_codec() {
        let holding = canonical_holding_state(4, 7);
        let read = |tokens: &Tokens| tokens.codec.holdings(&holding).ok();
        let canonical = id(9);
        let picked = Tokens::select_on(Some(canonical), DEFAULT_CODEC, Some(canonical)).unwrap();
        assert_eq!(read(&picked), Some(Holdings::from([(id(4), 7)])));
        let other = Tokens::select_on(Some(id(8)), DEFAULT_CODEC, Some(canonical)).unwrap();
        assert_ne!(read(&other), Some(Holdings::from([(id(4), 7)])), "another program keeps the prototype codec");
        let asked = Tokens::select_on(Some(canonical), "bridge", Some(canonical)).unwrap();
        assert_ne!(read(&asked), Some(Holdings::from([(id(4), 7)])), "a codec asked for is kept");
        let unnamed = Tokens::select_on(Some(canonical), DEFAULT_CODEC, None).unwrap();
        assert_ne!(read(&unnamed), Some(Holdings::from([(id(4), 7)])), "a profile without one");
    }

    #[test]
    fn official_codec_matches_official_token_core_borsh() {
        let def = id(10);
        let from = id(11);
        let to = id(12);
        let auth = id(13);

        // Message bytes equal official_token_core's borsh exactly.
        let transfer = OfficialCodec.transfer(def, from, to, 42_000);
        assert_eq!(
            transfer.message,
            borsh::to_vec(&official_token_core::Message::Transfer { to, amount: 42_000 }).unwrap()
        );
        assert_eq!(transfer.message, CanonicalCodec.transfer(def, from, to, 42_000).message);

        let init = initialize_holding_message(def);
        assert_eq!(
            init,
            borsh::to_vec(&official_token_core::Message::InitializeHolding { definition: def })
                .unwrap()
        );
        assert_eq!(init[0], 1, "InitializeHolding is variant 1");

        let mint = OfficialCodec.mint(def, auth, to, 500);
        assert_eq!(
            mint.message,
            borsh::to_vec(&official_token_core::Message::Mint {
                definition: def,
                to,
                amount: 500,
            })
            .unwrap()
        );
        assert_eq!(mint.message, CanonicalCodec.mint(def, auth, to, 500).message);

        let create = OfficialCodec.create(def, "TKNA", 1_000, Some(auth), to);
        assert_eq!(
            create.message,
            borsh::to_vec(&official_token_core::Message::NewDefinition {
                name: "TKNA".to_owned(),
                total_supply: 1_000,
                mint_authority: Some(auth),
                holding: to,
            })
            .unwrap()
        );
        assert_eq!(
            create.message,
            CanonicalCodec.create(def, "TKNA", 1_000, Some(auth), to).message
        );

        // State decoding matches official_token_core::TokenState.
        let holding_bytes = official_token_core::TokenState::Holding(official_token_core::TokenHolding {
            definition_id: def,
            balance: 99_999,
        })
        .encode();
        assert_eq!(
            OfficialCodec.holdings(&holding_bytes).unwrap(),
            Holdings::from([(def, 99_999)])
        );
        assert_eq!(OfficialCodec.definition(&holding_bytes), None);
        assert!(OfficialCodec.holdings(&[]).unwrap().is_empty());
        assert!(OfficialCodec.holdings(&[9, 9, 9]).is_err());

        let def_bytes =
            official_token_core::TokenState::Definition(official_token_core::TokenDefinition {
                name: "TKNA".to_owned(),
                total_supply: 1_000_000,
                authority: Some(auth),
            })
            .encode();
        assert_eq!(
            OfficialCodec.definition(&def_bytes),
            Some(Definition {
                name: "TKNA".to_owned(),
                supply: 1_000_000,
                authority: Some(auth),
            })
        );
        assert!(OfficialCodec.holdings(&def_bytes).unwrap().is_empty());

        // Credits match official_token_core::Internal::IncreaseBalance.
        let credit_bytes = borsh::to_vec(&official_token_core::Internal::IncreaseBalance {
            definition: def,
            amount: 777,
        })
        .unwrap();
        assert_eq!(OfficialCodec.credit(&credit_bytes), Some((def, 777)));
        assert_eq!(OfficialCodec.max_name_len(), official_token_core::MAX_NAME_LEN);
        assert_eq!(OfficialCodec.max_holdings(), Some(1));
        assert!(!OfficialCodec.credits_unread_recipients());
    }

    #[test]
    fn ata_and_faucet_messages_and_pdas_match_core_crates() {
        let token = parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let ata = parse_account("CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ").unwrap();
        let faucet = parse_account("5xNv1AqdHaU7JyFSazAajNmT11RRXAuY6Ea4MieZetDx").unwrap();
        let owner = id(21);
        let def = id(22);
        let to = id(23);

        assert_eq!(
            ata_create_message(token, owner, def),
            borsh::to_vec(&ata_core::Message::Create {
                token_program_id: token,
                owner,
                definition: def,
            })
            .unwrap()
        );
        assert_eq!(
            ata_transfer_message(token, def, to, 123_456),
            borsh::to_vec(&ata_core::Message::Transfer {
                token_program_id: token,
                definition: def,
                to,
                amount: 123_456,
            })
            .unwrap()
        );
        assert_eq!(
            faucet_mint_message(token, def, to),
            borsh::to_vec(&token_mint_authority_core::Message::FaucetMint {
                token_program_id: token,
                definition: def,
                to,
            })
            .unwrap()
        );

        let (derived_ata, seed) = derive_ata(ata, token, owner, def);
        assert_eq!(seed, ata_core::compute_ata_seed(token, owner, def));
        assert_eq!(
            derived_ata,
            ata_core::get_associated_token_account_id(&ata, &seed)
        );
        assert_ne!(derived_ata, derive_ata(ata, token, to, def).0);

        let authority = token_mint_authority_core::compute_mint_authority_pda(faucet, token);
        let legacy_token = parse_account("DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD").unwrap();
        assert_ne!(
            authority,
            token_mint_authority_core::compute_mint_authority_pda(faucet, legacy_token),
            "faucet mint authority is scoped to the token program deployment"
        );
        let allowance =
            token_mint_authority_core::compute_mint_allowance_pda(faucet, token, owner, def);
        assert_ne!(allowance, authority);
        assert_ne!(
            allowance,
            token_mint_authority_core::compute_mint_allowance_pda(faucet, token, to, def)
        );
    }

    #[test]
    fn token_account_label_uses_first_eight_chars_of_definition() {
        let token = parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        assert_eq!(token_account_label(token), "token:FWX7CEBW");
    }

    #[test]
    fn official_send_plan_orders_ata_topup_and_recipient_ata_creation() {
        let def = id(30);
        let recipient_owner = id(31);
        let recipient_ata = id(32);

        // Enough in token account + existing recipient ATA -> 1 step.
        let direct =
            plan_official_send(def, 500, true, 500, 0, recipient_ata, None).unwrap();
        assert_eq!(
            direct,
            vec![SendStep::Transfer {
                to: recipient_ata,
                amount: 500,
            }]
        );

        // Token account short, ATA covers shortfall, recipient ATA exists -> 2 steps in order:
        // (1) ATA -> token account, (2) Transfer.
        let ata_first =
            plan_official_send(def, 500, true, 200, 400, recipient_ata, None).unwrap();
        assert_eq!(
            ata_first,
            vec![
                SendStep::MoveAtaToTokenAccount {
                    definition: def,
                    amount: 300,
                },
                SendStep::Transfer {
                    to: recipient_ata,
                    amount: 500,
                },
            ]
        );

        // Token account not initialized + ATA covers + recipient ATA missing -> 4 steps in order.
        let full = plan_official_send(
            def,
            500,
            false,
            0,
            500,
            recipient_ata,
            Some(recipient_owner),
        )
        .unwrap();
        assert_eq!(
            full,
            vec![
                SendStep::InitializeTokenAccount { definition: def },
                SendStep::MoveAtaToTokenAccount {
                    definition: def,
                    amount: 500,
                },
                SendStep::CreateRecipientAta {
                    owner: recipient_owner,
                    ata: recipient_ata,
                    definition: def,
                },
                SendStep::Transfer {
                    to: recipient_ata,
                    amount: 500,
                },
            ]
        );

        // Insufficient combined balance -> refused.
        assert!(plan_official_send(def, 500, true, 100, 399, recipient_ata, None).is_err());
        assert!(plan_official_send(def, 0, true, 100, 0, recipient_ata, None).is_err());

        // Rerun after J2's top-up landed: token account 12, receive address 9,985, amount 12 -> one step.
        let rerun = plan_official_send(def, 12, true, 12, 9_985, recipient_ata, None).unwrap();
        assert_eq!(
            rerun,
            vec![SendStep::Transfer {
                to: recipient_ata,
                amount: 12,
            }]
        );
    }

    #[test]
    fn send_prep_helpers_and_not_finished_copy() {
        assert_eq!(send_fee_need(5_410_017, 488_904, 1), 5_410_017);
        assert_eq!(send_fee_need(5_410_017, 488_904, 2), 5_898_921);
        assert_eq!(send_fee_need(5_410_017, 488_904, 3), 6_387_825);

        assert!(prep_waits_on(0));
        assert!(prep_waits_on(1199));
        assert!(!prep_waits_on(1200));
        assert!(PREP_WAIT_S + 600 + 600 < 45 * 60);

        let hash = HashType([0x0f; 32]);
        let waiting = send_not_finished(1, 2, "move 5 TKNA from ATA to token account", hash, 1560);
        let uncovered = transfer_not_covered(2, 2, 7, 12, id(9));
        let forbidden = [
            "not seen yet",
            "still checking",
            "not in a block",
            "in no block",
            "was not included",
            "not found in a block",
        ];
        for text in [&waiting, &uncovered] {
            assert!(text.starts_with("send not finished: "), "{text}");
            assert!(text.contains("the transfer was not sent"), "{text}");
            let low = text.to_ascii_lowercase();
            for mark in forbidden {
                assert!(!low.contains(mark), "{text} must not contain {mark:?}");
            }
        }

        assert_eq!(crate::unchecked_limit(UNCHECKED_TOKEN_CYCLES), 600_000);
    }

    #[test]
    fn step_lines_use_thousands_separators_and_explain_partial_top_up() {
        let names_def = id(5);
        let amounts = crate::amounts::Amounts::new(vec![crate::network::KnownToken {
            symbol: "NAMES".to_owned(),
            name: "Names".to_owned(),
            definition: names_def.to_string(),
            decimals: 0,
        }]);
        let show = |a: u128| amounts.show_plain(names_def, a, "Names");
        let show_num = |a: u128| amounts.show_number(names_def, a);
        let move_step = SendStep::MoveAtaToTokenAccount { definition: names_def, amount: 999_800 };
        let xfer_step = SendStep::Transfer { to: id(7), amount: 1_000_000 };
        let move_line = describe_send_step(&move_step, "Names", &show, id(8), Some(id(9)));
        let xfer_line = describe_send_step(&xfer_step, "Names", &show, id(8), Some(id(9)));
        assert!(move_line.starts_with("move 999,800 NAMES from ATA ("), "{move_line}");
        assert!(!move_line.contains("base units"), "{move_line}");
        assert!(xfer_line.starts_with("transfer 1,000,000 NAMES from token account to "), "{xfer_line}");
        assert_eq!(
            split_send_note(200, 999_800, 1_000_000, &show, &show_num).as_deref(),
            Some("Your token account holds 200 NAMES; moving 999,800 more from your receive address, then sending 1,000,000.")
        );
        assert_eq!(split_send_note(0, 1_000_000, 1_000_000, &show, &show_num), None);
    }

    #[test]
    fn select_for_network_picks_official_and_legacy_codecs() {
        let official = parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let legacy = parse_account("DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD").unwrap();
        let holding = canonical_holding_state(4, 7);

        let picked = Tokens::select_for_network(Some(official), DEFAULT_CODEC, Some(official), &[legacy]).unwrap();
        assert!(picked.is_official);
        assert_eq!(picked.codec.holdings(&holding).unwrap(), Holdings::from([(id(4), 7)]));

        let picked_legacy = Tokens::select_for_network(Some(legacy), DEFAULT_CODEC, Some(official), &[legacy]).unwrap();
        assert!(!picked_legacy.is_official);
        assert_eq!(picked_legacy.codec.holdings(&holding).unwrap(), Holdings::from([(id(4), 7)]));
    }

    #[test]
    fn faucet_claim_mentions_match_v04_actor_list_and_fresh_signing_rule() {
        use lee_core::account::Actor;

        let faucet = parse_account("5xNv1AqdHaU7JyFSazAajNmT11RRXAuY6Ea4MieZetDx").unwrap();
        let token = parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let claimant = id(40);
        let def = id(41);
        let holding = id(42);
        let allowance =
            token_mint_authority_core::compute_mint_allowance_pda(faucet, token, claimant, def);
        let authority = token_mint_authority_core::compute_mint_authority_pda(faucet, token);
        let clock = clock_core::clock_actor();

        let expected_actors = vec![
            Actor::new(claimant, faucet),
            Actor::new(allowance, faucet),
            clock,
            Actor::new(holding, faucet),
            Actor::new(holding, token),
            Actor::new(authority, token),
            Actor::new(def, token),
        ];

        // Existing holding: only claimant signs.
        let existing = faucet_claim_mentions(faucet, token, claimant, def, holding, false);
        assert_eq!(
            existing.iter().map(AccountMention::actor).collect::<Vec<_>>(),
            expected_actors
        );
        let existing_signers: Vec<AccountId> = existing
            .iter()
            .filter(|m| m.authorizes && matches!(m.identity, AccountIdentity::Public(_)))
            .map(|m| m.identity.account_id())
            .collect();
        assert_eq!(existing_signers, vec![claimant]);

        // Fresh holding: both claimant and holding@token sign (once each).
        let fresh = faucet_claim_mentions(faucet, token, claimant, def, holding, true);
        assert_eq!(
            fresh.iter().map(AccountMention::actor).collect::<Vec<_>>(),
            expected_actors
        );
        let fresh_signers: Vec<AccountId> = fresh
            .iter()
            .filter(|m| m.authorizes && matches!(m.identity, AccountIdentity::Public(_)))
            .map(|m| m.identity.account_id())
            .collect();
        assert_eq!(fresh_signers, vec![claimant, holding]);
    }

    #[test]
    fn format_duration_ms_formats_hours_minutes_and_seconds() {
        assert_eq!(format_duration_ms(24 * 3_600_000), "24h 0m");
        assert_eq!(format_duration_ms(3_660_000), "1h 1m");
        assert_eq!(format_duration_ms(125_000), "2m 5s");
        assert_eq!(format_duration_ms(45_000), "45s");
    }
}
