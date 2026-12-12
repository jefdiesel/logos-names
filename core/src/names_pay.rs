//! Paying the registry in a fungible token (the Names token) through Logos's ATA program.
//!
//! The switch is `Settings.mode`: [`crate::MODE_TOKEN`] means the registry takes the token
//! only (the native-LEZ `Register`, `Renew` and `Buy` are refused). `Settings` cannot gain
//! fields (it decodes strictly and the live registry holds one), and the native paths already
//! read it, so the switch lives there and today's clients keep their account lists while it is
//! off. The token's details live in a separate account, [`NamesPay`] at
//! [`names_pay_address`]: the route (ATA program, token program, token definition, treasury
//! owner), the token price table and the token re-release premium.
//!
//! A payment is two chained calls from the payer's registry actor to the payer's ATA actor
//! (`(payer, ata_program)`), see [`send_payments`]:
//!
//! 1. ATA `Create` of the recipient's holding: a no-op when it exists, otherwise it creates it.
//!    Either way it is a synchronous call to the recipient's holding, so the transaction must
//!    declare it, and the token credit (which the token program sends asynchronously) lands in
//!    the same transaction instead of waiting in the holding's mailbox.
//! 2. ATA `Transfer` with the grant the payer lent the registry over `(payer, ata_program)`.
//!
//! The recipient's holding is derived here from `(token_program, recipient, definition)`, never
//! taken from the client, so the token is fixed by the address: a holding of another token
//! has another address. The client names the route in the instruction (the root actor cannot
//! read other accounts) and the `NamesPay` account checks it against the stored one.
//!
//! **Private payers** (`Instruction::PayFrom`, [`TokenSource`]). An ATA holding is a public PDA
//! of the ATA program derived from its owner, so paying from it shows one stable public
//! address per owner: every name it pays for is linked to it, as is whatever funded it. A
//! private account instead holds the token itself, as its own actor under the token program
//! (`(private_account, token_program)`), and pays from there ([`TokenSource::Own`]). Nothing
//! derives that actor's address from the token, so the registry checks the token itself: the
//! payment first sends the token program `ReadState` at that actor, the token program replies
//! with the holding's state (a `StateReply`, which [`crate::receive`] takes), and
//! [`holding_reply`] forwards its definition to [`NamesPay`], which refuses any but the
//! route's. The credit is bound a second time on the recipient side: the `Create` makes the
//! transaction declare the recipient's holding, so the credit runs in the same transaction,
//! where the token program refuses a credit of another token ("recipient holds another
//! token"). In a privacy-preserving transaction all of the payer's side runs inside the proof;
//! the chain sees the recipient's holding credited by a blinded sender, as with a private LEZ
//! payment to the treasury.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    native_token::NATIVE_TOKEN_PROGRAM_ID,
    program::{PdaSeed, ReceiveInput, Response, StateReply, SyncMessage},
};

use crate::{DEFAULT_PREMIUM_START, DEFAULT_PRICES, Effect, PRICE_TIERS, TERMS, effect, sha256};

const NAMES_PAY_SEED_DOMAIN: &[u8] = b"logos-names/v8/names-pay";

/// Starting token price table `[price_tier][term]` in token base units (the Names token has
/// 0 decimals, so whole Names): the same numbers as the LEZ [`DEFAULT_PRICES`]. Admin-adjustable
/// with [`crate::Instruction::SetTokenPrices`].
pub const DEFAULT_TOKEN_PRICES: [[u128; TERMS]; PRICE_TIERS] = DEFAULT_PRICES;
/// Starting day-0 token re-release premium: the same number as the LEZ
/// [`DEFAULT_PREMIUM_START`]. Admin-adjustable with [`crate::Instruction::SetTokenPremium`].
pub const DEFAULT_TOKEN_PREMIUM_START: u128 = DEFAULT_PREMIUM_START;

/// Which token a payment moves, through which programs, and who receives the registry's share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TokenRoute {
    /// The ATA program (Logos's `CvZx4r…` on the LEZ testnet).
    pub ata_program: AccountId,
    /// The fungible token program (`FWX7CE…aK2Y` on the LEZ testnet).
    pub token_program: AccountId,
    /// The token definition (the Names token, `F21heg…XEnk` on the LEZ testnet).
    pub definition: AccountId,
    /// The owner whose ATA holding receives fees, premiums and the resale cut.
    pub treasury: AccountId,
}

impl TokenRoute {
    /// `owner`'s ATA holding of this route's token.
    #[must_use]
    pub fn holding(&self, owner: &AccountId) -> AccountId {
        ata_holding_address(&self.ata_program, &self.token_program, owner, &self.definition)
    }
}

/// The registry's token-payment account (`NamesPay`), stored at [`names_pay_address`].
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct NamesPay {
    pub version: u8,
    /// Mirrors `Settings.mode == MODE_TOKEN` (the switch itself), for readers of this account.
    pub enabled: bool,
    pub route: TokenRoute,
    /// Token price table `[price_tier][term]` in token base units.
    pub prices: [[u128; TERMS]; PRICE_TIERS],
    /// Day-0 token re-release premium (halving daily over 21 days); `0` disables it.
    pub premium_start: u128,
}

/// The wire layout of `ata_core::Message` (lez-programs `programs/ata/core`), up to the
/// variants the registry sends. Borsh tags: `Create` = 0, `Transfer` = 1 (append-only there).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum AtaMessage {
    /// Initialize `owner`'s derived holding of `definition` (no-op if it exists). Open to anyone.
    Create {
        token_program_id: AccountId,
        owner: AccountId,
        definition: AccountId,
    },
    /// Move `amount` from the receiving ATA actor's owner's derived holding to the holding `to`.
    Transfer {
        token_program_id: AccountId,
        definition: AccountId,
        to: AccountId,
        amount: u128,
    },
}

/// Where a token payment comes from: the `source` of `Instruction::PayFrom`. Without
/// `PayFrom`, a `*WithToken` instruction pays from the signer's own ATA holding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum TokenSource {
    /// `0`: the signer's own token actor, `(signer, route.token_program)`: how a private
    /// account holds a token (a public account can hold one this way too). The registry reads
    /// it first and refuses any token but the route's (see the module notes).
    Own,
    /// `1`: `payer`'s ATA holding, `payer` signing the transaction as well: someone else pays
    /// for the signer, who becomes the owner (a public payer paying for a private owner).
    Ata { payer: AccountId },
}

/// The wire layout of `token_core::Message` (lez-programs `programs/token/core`), for the two
/// variants the registry sends. Borsh tags there: `NewDefinition` 0, `InitializeHolding` 1,
/// `Transfer` 2, `Burn` 3, `Mint` 4, `SetAuthority` 5, `ReadState` 6 (append-only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenMessage {
    /// Move `amount` from the receiving holding (authorized) to the holding `to`, which must
    /// already hold the same token.
    Transfer { to: AccountId, amount: u128 },
    /// Reply to the sender with this actor's state, as a `StateReply`.
    ReadState,
}

const TOKEN_TRANSFER_TAG: u8 = 2;
const TOKEN_READ_STATE_TAG: u8 = 6;

impl BorshSerialize for TokenMessage {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        match self {
            Self::Transfer { to, amount } => {
                TOKEN_TRANSFER_TAG.serialize(writer)?;
                to.serialize(writer)?;
                amount.serialize(writer)
            }
            Self::ReadState => TOKEN_READ_STATE_TAG.serialize(writer),
        }
    }
}

impl BorshDeserialize for TokenMessage {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        match u8::deserialize_reader(reader)? {
            TOKEN_TRANSFER_TAG => Ok(Self::Transfer {
                to: AccountId::deserialize_reader(reader)?,
                amount: u128::deserialize_reader(reader)?,
            }),
            TOKEN_READ_STATE_TAG => Ok(Self::ReadState),
            tag => Err(borsh::io::Error::new(
                borsh::io::ErrorKind::InvalidData,
                format!("not a token message the registry sends: tag {tag}"),
            )),
        }
    }
}

/// The wire layout of `token_core::TokenState`, a token actor's state: a definition or a
/// holding.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum TokenState {
    Definition {
        name: String,
        total_supply: u128,
        authority: Option<AccountId>,
    },
    Holding {
        definition_id: AccountId,
        balance: u128,
    },
}

/// The seed behind [`names_pay_address`].
#[must_use]
pub fn names_pay_seed() -> PdaSeed {
    PdaSeed::new(sha256(NAMES_PAY_SEED_DOMAIN))
}

/// The registry's `NamesPay` account.
#[must_use]
pub fn names_pay_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &names_pay_seed())
}

/// `ata_core::compute_ata_seed`: `SHA-256(token_program || owner || definition)`.
#[must_use]
pub fn ata_seed(token_program: &AccountId, owner: &AccountId, definition: &AccountId) -> PdaSeed {
    let mut bytes = [0u8; 96];
    bytes[..32].copy_from_slice(token_program.value());
    bytes[32..64].copy_from_slice(owner.value());
    bytes[64..].copy_from_slice(definition.value());
    PdaSeed::new(sha256(&bytes))
}

/// `ata_core::get_associated_token_account_id`: `owner`'s holding of `definition`, a public
/// PDA of the ATA program (its token state lives under `token_program`).
#[must_use]
pub fn ata_holding_address(
    ata_program: &AccountId,
    token_program: &AccountId,
    owner: &AccountId,
    definition: &AccountId,
) -> AccountId {
    AccountId::for_public_pda(ata_program, &ata_seed(token_program, owner, definition))
}

/// `response` plus the token payments `(recipient, amount)` from `source`, in order; a zero
/// amount sends nothing. Each payment is two chained calls through the payer's ATA actor
/// `(payer, ata_program)`:
///
/// 1. `Create` the recipient's ATA holding: a no-op if it exists. It makes the transaction
///    declare that holding, so the credit lands in this transaction, on a holding whose address
///    fixes the token.
/// 2. The debit: an ATA `Transfer` with the grant the payer lent over its ATA actor
///    ([`TokenSource::Ata`], the default), or a token `Transfer` from the signer's own token
///    actor with the grant over it ([`TokenSource::Own`]), which the registry checks first with
///    one `ReadState` ([`holding_reply`]).
pub(crate) fn send_payments(
    mut response: Response,
    input: &ReceiveInput,
    source: &TokenSource,
    route: &TokenRoute,
    payments: &[(AccountId, u128)],
) -> Response {
    let payer = match source {
        TokenSource::Own => input.receiver.account_id,
        TokenSource::Ata { payer } => *payer,
    };
    let ata = Actor::new(payer, route.ata_program);
    let own = Actor::new(payer, route.token_program);
    if *source == TokenSource::Own && payments.iter().any(|(_, amount)| *amount > 0) {
        response = response.send(SyncMessage::new(own, &TokenMessage::ReadState));
    }
    for (recipient, amount) in payments {
        if *amount == 0 {
            continue;
        }
        let create = SyncMessage::new(
            ata,
            &AtaMessage::Create {
                token_program_id: route.token_program,
                owner: *recipient,
                definition: route.definition,
            },
        );
        let debit = match source {
            TokenSource::Ata { .. } => SyncMessage::new(
                ata,
                &AtaMessage::Transfer {
                    token_program_id: route.token_program,
                    definition: route.definition,
                    to: route.holding(recipient),
                    amount: *amount,
                },
            ),
            TokenSource::Own => SyncMessage::new(
                own,
                &TokenMessage::Transfer {
                    to: route.holding(recipient),
                    amount: *amount,
                },
            ),
        }
        .with_lent_grant(input);
        response = response.send(create).send(debit);
    }
    response
}

/// At the signer's registry actor: the token program's [`StateReply`] to the `ReadState` a
/// [`TokenSource::Own`] payment sends, carrying the signer's own token actor's state. Refuses
/// anything but a holding, then has [`NamesPay`] check that it is the route's token program's
/// holding of the route's token (`Effect::RequireTokenHolding`). The reply only ever leads to
/// that check, so a reply from anywhere else can only fail the transaction.
pub(crate) fn holding_reply(input: &ReceiveInput, reply: &StateReply) -> Response {
    let program = &input.receiver.program_account_id;
    let from = input
        .from
        .expect("a token holding reply comes from the payer's token actor");
    assert!(
        from.account_id == input.receiver.account_id && from.program_account_id != *program,
        "a token holding reply comes from the payer's own token actor"
    );
    let state: &[u8] = reply.state.as_ref();
    assert!(
        !state.is_empty(),
        "the payer holds no token: initialize a holding of the registry's token first"
    );
    let definition = match borsh::from_slice::<TokenState>(state) {
        Ok(TokenState::Holding { definition_id, .. }) => definition_id,
        Ok(TokenState::Definition { .. }) => {
            panic!("the payer's token actor is a token definition, not a holding")
        }
        Err(_) => panic!("the payer's token actor's state did not decode"),
    };
    Response::keep_state().send(effect(
        names_pay_address(program),
        program,
        Effect::RequireTokenHolding {
            token_program: from.program_account_id,
            definition,
        },
    ))
}

/// At [`NamesPay`]: the holding a [`TokenSource::Own`] payment debits belongs to the route's
/// token program and holds the route's token.
pub(crate) fn require_holding(pre_data: &[u8], token_program: &AccountId, definition: &AccountId) {
    let pay = load(pre_data).expect("token payment is not set up");
    assert!(
        *token_program == pay.route.token_program,
        "the paying holding is not the route's token program's"
    );
    assert!(
        *definition == pay.route.definition,
        "the paying holding holds another token: pay from a holding of the registry's token"
    );
}

/// Refuses a route that names the zero account (the native token program's id), or the
/// registry itself, or the same program twice.
pub(crate) fn check_route_accounts(program: &AccountId, route: &TokenRoute) {
    for account in [
        route.ata_program,
        route.token_program,
        route.definition,
        route.treasury,
    ] {
        assert!(
            account != NATIVE_TOKEN_PROGRAM_ID,
            "a token route account cannot be the zero account"
        );
    }
    assert!(
        route.ata_program != *program && route.token_program != *program,
        "the token route cannot name the registry as the ATA or token program"
    );
    assert!(
        route.ata_program != route.token_program,
        "the ATA program and the token program must differ"
    );
}

/// Decodes the [`NamesPay`] account; `None` when it is empty (token pay never set up).
pub(crate) fn load(pre_data: &[u8]) -> Option<NamesPay> {
    (!pre_data.is_empty())
        .then(|| borsh::from_slice(pre_data).expect("the NamesPay actor holds valid settings"))
}

/// The stored [`NamesPay`], switched on, with exactly `route`.
pub(crate) fn require_route(pre_data: &[u8], route: &TokenRoute) -> NamesPay {
    let pay = load(pre_data).expect("token payment is not set up");
    assert!(pay.enabled, "token payment is off");
    assert!(
        *route == pay.route,
        "the token route is not the registry's (token definition, ATA or token program, or treasury)"
    );
    pay
}
