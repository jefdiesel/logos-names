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
//! (`(payer, ata_program)`), see [`token_payment`]:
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

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    native_token::NATIVE_TOKEN_PROGRAM_ID,
    program::{PdaSeed, ReceiveInput, Response, SyncMessage},
};

use crate::{DEFAULT_PREMIUM_START, DEFAULT_PRICES, PRICE_TIERS, TERMS, sha256};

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

/// The two chained calls that pay `amount` of `route`'s token from the signer's ATA holding
/// to `recipient`'s: `Create` the recipient's holding (no-op if it exists; it makes the
/// transaction declare that holding, so the credit lands in this transaction), then
/// `Transfer` with the grant the signer lent over its ATA actor.
pub(crate) fn token_payment(
    input: &ReceiveInput,
    route: &TokenRoute,
    recipient: &AccountId,
    amount: u128,
) -> [SyncMessage; 2] {
    let ata = Actor::new(input.receiver.account_id, route.ata_program);
    [
        SyncMessage::new(
            ata,
            &AtaMessage::Create {
                token_program_id: route.token_program,
                owner: *recipient,
                definition: route.definition,
            },
        ),
        SyncMessage::new(
            ata,
            &AtaMessage::Transfer {
                token_program_id: route.token_program,
                definition: route.definition,
                to: route.holding(recipient),
                amount,
            },
        )
        .with_lent_grant(input),
    ]
}

/// `response` plus [`token_payment`] of `amount` to `recipient`; nothing when `amount == 0`.
pub(crate) fn send_payment(
    response: Response,
    input: &ReceiveInput,
    route: &TokenRoute,
    recipient: &AccountId,
    amount: u128,
) -> Response {
    if amount == 0 {
        return response;
    }
    token_payment(input, route, recipient, amount)
        .into_iter()
        .fold(response, Response::send)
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
