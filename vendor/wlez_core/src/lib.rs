//! Core types, PDA derivations, validation rules, and events for wrapped LEZ (wLEZ).
//!
//! Vendored from `.neon-job/reference/wlez/core` (`wlez-core` v0.1.0, LEZ `v0.4.1`, immutable
//! program; see `vendor/wlez_core/README.md`).
//!
//! wLEZ is a fungible token on Logos's token program backed 1:1 in base units by native LEZ
//! held in this program's custody vault PDA (`vault_address`). No admin can mint wLEZ, move
//! the vault, or rotate the mint authority.

use std::fmt;

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{
    account::{AccountId, Actor},
    native_token::NATIVE_TOKEN_PROGRAM_ID,
    program::PdaSeed,
};
use risc0_zkvm::sha::{Impl, Sha256 as _};
use serde::{Deserialize, Serialize};

pub mod event;

/// Current Borsh state layout version stored in `Settings`.
pub const STATE_VERSION: u8 = 1;

/// Default token name for wLEZ on Logos's token program.
pub const DEFAULT_TOKEN_NAME: &str = "wLEZ";

/// Maximum UTF-8 byte length of a token name (mirrors `token_core::MAX_NAME_LEN`).
pub const MAX_NAME_LEN: usize = 64;

/// Seed domain for the write-once settings PDA.
pub const SETTINGS_SEED_DOMAIN: &[u8] = b"/wlez/v1/settings";
/// Seed domain for the native LEZ custody vault PDA.
pub const VAULT_SEED_DOMAIN: &[u8] = b"/wlez/v1/vault";
/// Seed domain for the wLEZ token definition PDA (which is also its own mint authority).
pub const DEFINITION_SEED_DOMAIN: &[u8] = b"/wlez/v1/definition";
/// Seed domain for the program-owned wLEZ holding PDA used as the burn sink in `Unwrap`.
pub const BURN_HOLDING_SEED_DOMAIN: &[u8] = b"/wlez/v1/burn_holding";

/// Public messages accepted by the wLEZ program. Append-only for Borsh compatibility.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Instruction {
    /// One-time initialization. Must be sent as a signed root call to `(program, program)` with
    /// `(program, token_program)` also authorized so the token program can create the empty
    /// initial holding required by `NewDefinition`.
    CreateToken {
        token_program: AccountId,
        name: String,
    },

    /// Lock `amount` native LEZ from `from` into `vault_pda` and mint exactly `amount` wLEZ
    /// into `to_holding` in the same transaction.
    ///
    /// Sent to `(settings_pda, wlez_program)` with `(from, NATIVE_TOKEN_PROGRAM_ID)` authorized
    /// (and `(to_holding, token_program)` authorized if `to_holding` is uninitialized).
    Wrap {
        from: AccountId,
        to_holding: AccountId,
        amount: u128,
    },

    /// Burn `amount` genuine wLEZ from `from_holding` (via `burn_holding_pda`) and release
    /// exactly `amount` native LEZ from `vault_pda` to `to` in the same transaction.
    ///
    /// Sent to `(settings_pda, wlez_program)` with `(from_holding, token_program)` authorized.
    Unwrap {
        from_holding: AccountId,
        to: AccountId,
        amount: u128,
    },

    /// Reply to the sender with this actor's raw state as a `lee_core::program::StateReply`.
    ReadState,
}

/// Internal messages sent strictly between wLEZ actors.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Internal {
    /// Write immutable settings to `settings_pda` during `CreateToken`.
    InitSettings {
        token_program: AccountId,
        definition: AccountId,
        name: String,
    },
    /// Write the vault marker to `vault_pda` during `CreateToken` so `vault_pda` stays admitted
    /// in public state even when its native LEZ balance is 0.
    InitVault,
}

/// Immutable configuration written once to `(settings_pda, wlez_program)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct Settings {
    pub version: u8,
    pub token_program: AccountId,
    pub definition: AccountId,
    pub name: String,
}

/// State stored on wLEZ program actors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub enum WlezState {
    Settings(Settings),
    Vault,
}

impl WlezState {
    /// Decodes an actor state; returns `None` for an empty actor state.
    ///
    /// # Panics
    /// Panics if non-empty bytes do not decode as a `WlezState`.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        Some(borsh::from_slice(bytes).expect("wlez actor state must decode"))
    }

    /// Encodes this state as Borsh bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        borsh::to_vec(self).expect("borsh serialization is infallible")
    }
}

/// All deterministic PDAs belonging to one wLEZ program deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pdas {
    pub settings: AccountId,
    pub vault: AccountId,
    pub definition: AccountId,
    pub burn_holding: AccountId,
}

impl Pdas {
    /// Derives all four wLEZ PDAs for `program`.
    #[must_use]
    pub fn derive(program: &AccountId) -> Self {
        Self {
            settings: settings_address(program),
            vault: vault_address(program),
            definition: definition_address(program),
            burn_holding: burn_holding_address(program),
        }
    }
}

/// Domain validation errors for wLEZ instructions and invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WlezError {
    ZeroTokenProgram,
    TokenProgramIsSelf,
    InvalidTokenNameLen { len: usize },
    ZeroWrapAmount,
    ZeroUnwrapAmount,
    WrapFromVault,
    WrapIntoBurnHolding,
    WrapIntoDefinition,
    UnwrapFromBurnHolding,
    UnwrapFromDefinition,
    UnwrapToVault,
    BackingInvariantViolated { vault_lez: u128, total_supply: u128 },
}

impl fmt::Display for WlezError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroTokenProgram => {
                write!(f, "wlez: token program cannot be zero or native token")
            }
            Self::TokenProgramIsSelf => {
                write!(f, "wlez: token program cannot be the wlez program itself")
            }
            Self::InvalidTokenNameLen { len } => write!(
                f,
                "wlez: token name must be 1 to {MAX_NAME_LEN} bytes (got {len})"
            ),
            Self::ZeroWrapAmount => write!(f, "wlez: wrap amount must be nonzero"),
            Self::ZeroUnwrapAmount => write!(f, "wlez: unwrap amount must be nonzero"),
            Self::WrapFromVault => write!(f, "wlez: cannot wrap from the vault"),
            Self::WrapIntoBurnHolding => write!(f, "wlez: cannot wrap into the burn holding"),
            Self::WrapIntoDefinition => write!(f, "wlez: cannot wrap into the token definition"),
            Self::UnwrapFromBurnHolding => write!(f, "wlez: cannot unwrap from the burn holding"),
            Self::UnwrapFromDefinition => {
                write!(f, "wlez: cannot unwrap from the token definition")
            }
            Self::UnwrapToVault => write!(f, "wlez: cannot unwrap native LEZ into the vault"),
            Self::BackingInvariantViolated {
                vault_lez,
                total_supply,
            } => write!(
                f,
                "wlez: backing invariant violated (vault LEZ {vault_lez} != wLEZ total_supply {total_supply})"
            ),
        }
    }
}

impl std::error::Error for WlezError {}

fn hash_seed(domain: &[u8]) -> PdaSeed {
    let digest = Impl::hash_bytes(domain);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest.as_bytes()[..32]);
    PdaSeed::new(bytes)
}

#[must_use]
pub fn settings_seed() -> PdaSeed {
    hash_seed(SETTINGS_SEED_DOMAIN)
}

#[must_use]
pub fn vault_seed() -> PdaSeed {
    hash_seed(VAULT_SEED_DOMAIN)
}

#[must_use]
pub fn definition_seed() -> PdaSeed {
    hash_seed(DEFINITION_SEED_DOMAIN)
}

#[must_use]
pub fn burn_holding_seed() -> PdaSeed {
    hash_seed(BURN_HOLDING_SEED_DOMAIN)
}

#[must_use]
pub fn settings_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &settings_seed())
}

#[must_use]
pub fn vault_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &vault_seed())
}

#[must_use]
pub fn definition_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &definition_seed())
}

#[must_use]
pub fn burn_holding_address(program: &AccountId) -> AccountId {
    AccountId::for_public_pda(program, &burn_holding_seed())
}

/// Validates parameters for `Instruction::CreateToken`.
pub fn validate_create_token(
    program: AccountId,
    token_program: AccountId,
    name: &str,
) -> Result<(), WlezError> {
    if token_program == AccountId::default() || token_program == NATIVE_TOKEN_PROGRAM_ID {
        return Err(WlezError::ZeroTokenProgram);
    }
    if token_program == program {
        return Err(WlezError::TokenProgramIsSelf);
    }
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(WlezError::InvalidTokenNameLen { len: name.len() });
    }
    Ok(())
}

/// Validates parameters for `Instruction::Wrap`.
pub fn validate_wrap(
    program: AccountId,
    settings: &Settings,
    from: AccountId,
    to_holding: AccountId,
    amount: u128,
) -> Result<(), WlezError> {
    if amount == 0 {
        return Err(WlezError::ZeroWrapAmount);
    }
    let pdas = Pdas::derive(&program);
    if from == pdas.vault {
        return Err(WlezError::WrapFromVault);
    }
    if to_holding == pdas.burn_holding {
        return Err(WlezError::WrapIntoBurnHolding);
    }
    if to_holding == settings.definition || to_holding == pdas.definition {
        return Err(WlezError::WrapIntoDefinition);
    }
    Ok(())
}

/// Validates parameters for `Instruction::Unwrap`.
pub fn validate_unwrap(
    program: AccountId,
    settings: &Settings,
    from_holding: AccountId,
    to: AccountId,
    amount: u128,
) -> Result<(), WlezError> {
    if amount == 0 {
        return Err(WlezError::ZeroUnwrapAmount);
    }
    let pdas = Pdas::derive(&program);
    if from_holding == pdas.burn_holding {
        return Err(WlezError::UnwrapFromBurnHolding);
    }
    if from_holding == settings.definition || from_holding == pdas.definition {
        return Err(WlezError::UnwrapFromDefinition);
    }
    if to == pdas.vault {
        return Err(WlezError::UnwrapToVault);
    }
    Ok(())
}

/// Verifies the exact 1:1 backing invariant (`vault native LEZ == wLEZ total_supply`).
pub fn check_backing_invariant(vault_lez: u128, total_supply: u128) -> Result<(), WlezError> {
    if vault_lez != total_supply {
        return Err(WlezError::BackingInvariantViolated {
            vault_lez,
            total_supply,
        });
    }
    Ok(())
}

/// Public actors that must be declared for a `CreateToken` transaction.
///
/// The transaction must sign `program` (marking `(program, program)` and `(program, token_program)`
/// as `Signer`).
#[must_use]
pub fn create_token_actors(program: AccountId, token_program: AccountId) -> Vec<Actor> {
    let pdas = Pdas::derive(&program);
    vec![
        Actor::new(program, program),
        Actor::new(program, token_program),
        Actor::new(pdas.settings, program),
        Actor::new(pdas.vault, program),
        Actor::new(pdas.definition, token_program),
        Actor::new(pdas.burn_holding, token_program),
    ]
}

/// Public actors that must be declared for a `Wrap` transaction.
///
/// The transaction must sign `from` (authorizing `(from, NATIVE_TOKEN_PROGRAM_ID)`), and sign
/// `to_holding` if `to_holding` is uninitialized and needs auto-initialization.
#[must_use]
pub fn wrap_actors(
    program: AccountId,
    token_program: AccountId,
    from: AccountId,
    to_holding: AccountId,
) -> Vec<Actor> {
    let pdas = Pdas::derive(&program);
    vec![
        Actor::new(pdas.settings, program),
        Actor::native_balance(from),
        Actor::native_balance(pdas.vault),
        Actor::new(pdas.definition, token_program),
        Actor::new(to_holding, token_program),
    ]
}

/// Public actors that must be declared for an `Unwrap` transaction.
///
/// The transaction must sign `from_holding` (authorizing `(from_holding, token_program)`).
#[must_use]
pub fn unwrap_actors(
    program: AccountId,
    token_program: AccountId,
    from_holding: AccountId,
    to: AccountId,
) -> Vec<Actor> {
    let pdas = Pdas::derive(&program);
    vec![
        Actor::new(pdas.settings, program),
        Actor::new(from_holding, token_program),
        Actor::new(pdas.burn_holding, token_program),
        Actor::new(pdas.definition, token_program),
        Actor::native_balance(pdas.vault),
        Actor::native_balance(to),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: AccountId = AccountId::new([0x11; 32]);
    const OTHER_PROGRAM: AccountId = AccountId::new([0x22; 32]);
    const TOKEN_PROGRAM: AccountId = AccountId::new([0x33; 32]);
    const ALICE: AccountId = AccountId::new([0x44; 32]);
    const BOB: AccountId = AccountId::new([0x55; 32]);

    fn hex_of(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn sample_settings() -> Settings {
        Settings {
            version: STATE_VERSION,
            token_program: TOKEN_PROGRAM,
            definition: definition_address(&PROGRAM),
            name: DEFAULT_TOKEN_NAME.to_owned(),
        }
    }

    #[test]
    fn fixed_pda_and_instruction_vectors_match_reference() {
        let pdas = Pdas::derive(&PROGRAM);
        assert_eq!(
            hex_of(pdas.settings.value()),
            "b7627f2e0b5a09eb2274c7754dfe55c76d6949f8373cb348adb1fbaeb41a9f4f"
        );
        assert_eq!(
            hex_of(pdas.vault.value()),
            "b128c05337c79f3f08c22a95767c5df84ac113711fa5c08bfd5545e10435f49b"
        );
        assert_eq!(
            hex_of(pdas.definition.value()),
            "e817fa671800265c4f16143012ac1d4acd4a6be0ca68b00d1897cf2a5a6bc906"
        );
        assert_eq!(
            hex_of(pdas.burn_holding.value()),
            "8ab5178f34ddfd75473eb6d70ea9feca42f4012c76b6e682ca87680bc1d7fed0"
        );

        let wrap = borsh::to_vec(&Instruction::Wrap {
            from: ALICE,
            to_holding: BOB,
            amount: 5,
        })
        .unwrap();
        assert_eq!(wrap.len(), 81);
        assert_eq!(
            hex_of(&wrap),
            "014444444444444444444444444444444444444444444444444444444444444444555555555555555555555555555555555555555555555555555555555555555505000000000000000000000000000000"
        );

        let unwrap = borsh::to_vec(&Instruction::Unwrap {
            from_holding: ALICE,
            to: BOB,
            amount: 5,
        })
        .unwrap();
        assert_eq!(unwrap.len(), 81);
        assert_eq!(
            hex_of(&unwrap),
            "024444444444444444444444444444444444444444444444444444444444444444555555555555555555555555555555555555555555555555555555555555555505000000000000000000000000000000"
        );
    }

    #[test]
    fn all_four_pdas_are_distinct_and_program_scoped() {
        let pdas = Pdas::derive(&PROGRAM);
        let all = [pdas.settings, pdas.vault, pdas.definition, pdas.burn_holding];
        for i in 0..all.len() {
            assert_ne!(all[i], PROGRAM);
            assert_ne!(all[i], AccountId::default());
            for j in (i + 1)..all.len() {
                assert_ne!(all[i], all[j], "PDAs {i} and {j} must be distinct");
            }
        }
        let other = Pdas::derive(&OTHER_PROGRAM);
        assert_ne!(pdas.settings, other.settings);
        assert_ne!(pdas.vault, other.vault);
        assert_ne!(pdas.definition, other.definition);
        assert_ne!(pdas.burn_holding, other.burn_holding);
    }

    #[test]
    fn state_borsh_round_trips_and_empty_is_none() {
        assert_eq!(WlezState::decode(&[]), None);

        let settings = WlezState::Settings(sample_settings());
        assert_eq!(WlezState::decode(&settings.encode()), Some(settings));

        let vault = WlezState::Vault;
        assert_eq!(WlezState::decode(&vault.encode()), Some(vault));
    }

    #[test]
    fn instructions_and_internal_messages_round_trip() {
        let instructions = [
            Instruction::CreateToken {
                token_program: TOKEN_PROGRAM,
                name: DEFAULT_TOKEN_NAME.to_owned(),
            },
            Instruction::Wrap {
                from: ALICE,
                to_holding: ALICE,
                amount: 123_456,
            },
            Instruction::Unwrap {
                from_holding: ALICE,
                to: BOB,
                amount: 789,
            },
            Instruction::ReadState,
        ];
        for msg in instructions {
            let encoded = borsh::to_vec(&msg).unwrap();
            let decoded: Instruction = borsh::from_slice(&encoded).unwrap();
            assert_eq!(decoded, msg);
        }

        let internals = [
            Internal::InitSettings {
                token_program: TOKEN_PROGRAM,
                definition: definition_address(&PROGRAM),
                name: DEFAULT_TOKEN_NAME.to_owned(),
            },
            Internal::InitVault,
        ];
        for msg in internals {
            let encoded = borsh::to_vec(&msg).unwrap();
            let decoded: Internal = borsh::from_slice(&encoded).unwrap();
            assert_eq!(decoded, msg);
        }
    }

    #[test]
    fn validate_create_token_enforces_token_program_and_name_bounds() {
        assert_eq!(
            validate_create_token(PROGRAM, TOKEN_PROGRAM, DEFAULT_TOKEN_NAME),
            Ok(())
        );
        assert_eq!(
            validate_create_token(PROGRAM, TOKEN_PROGRAM, &"a".repeat(MAX_NAME_LEN)),
            Ok(())
        );
        assert_eq!(
            validate_create_token(PROGRAM, AccountId::default(), DEFAULT_TOKEN_NAME),
            Err(WlezError::ZeroTokenProgram)
        );
        assert_eq!(
            validate_create_token(PROGRAM, NATIVE_TOKEN_PROGRAM_ID, DEFAULT_TOKEN_NAME),
            Err(WlezError::ZeroTokenProgram)
        );
        assert_eq!(
            validate_create_token(PROGRAM, PROGRAM, DEFAULT_TOKEN_NAME),
            Err(WlezError::TokenProgramIsSelf)
        );
        assert_eq!(
            validate_create_token(PROGRAM, TOKEN_PROGRAM, ""),
            Err(WlezError::InvalidTokenNameLen { len: 0 })
        );
        assert_eq!(
            validate_create_token(PROGRAM, TOKEN_PROGRAM, &"a".repeat(MAX_NAME_LEN + 1)),
            Err(WlezError::InvalidTokenNameLen {
                len: MAX_NAME_LEN + 1,
            })
        );
    }

    #[test]
    fn validate_wrap_refuses_zero_and_reserved_accounts() {
        let settings = sample_settings();
        let pdas = Pdas::derive(&PROGRAM);

        assert_eq!(validate_wrap(PROGRAM, &settings, ALICE, ALICE, 1), Ok(()));
        assert_eq!(validate_wrap(PROGRAM, &settings, ALICE, BOB, 100), Ok(()));
        assert_eq!(
            validate_wrap(PROGRAM, &settings, ALICE, ALICE, 0),
            Err(WlezError::ZeroWrapAmount)
        );
        assert_eq!(
            validate_wrap(PROGRAM, &settings, pdas.vault, ALICE, 1),
            Err(WlezError::WrapFromVault)
        );
        assert_eq!(
            validate_wrap(PROGRAM, &settings, ALICE, pdas.burn_holding, 1),
            Err(WlezError::WrapIntoBurnHolding)
        );
        assert_eq!(
            validate_wrap(PROGRAM, &settings, ALICE, pdas.definition, 1),
            Err(WlezError::WrapIntoDefinition)
        );
    }

    #[test]
    fn validate_unwrap_refuses_zero_and_reserved_accounts() {
        let settings = sample_settings();
        let pdas = Pdas::derive(&PROGRAM);

        assert_eq!(validate_unwrap(PROGRAM, &settings, ALICE, ALICE, 1), Ok(()));
        assert_eq!(validate_unwrap(PROGRAM, &settings, ALICE, BOB, 50), Ok(()));
        assert_eq!(
            validate_unwrap(PROGRAM, &settings, ALICE, ALICE, 0),
            Err(WlezError::ZeroUnwrapAmount)
        );
        assert_eq!(
            validate_unwrap(PROGRAM, &settings, pdas.burn_holding, ALICE, 1),
            Err(WlezError::UnwrapFromBurnHolding)
        );
        assert_eq!(
            validate_unwrap(PROGRAM, &settings, pdas.definition, ALICE, 1),
            Err(WlezError::UnwrapFromDefinition)
        );
        assert_eq!(
            validate_unwrap(PROGRAM, &settings, ALICE, pdas.vault, 1),
            Err(WlezError::UnwrapToVault)
        );
    }

    #[test]
    fn backing_invariant_checks_equality() {
        assert_eq!(check_backing_invariant(0, 0), Ok(()));
        assert_eq!(check_backing_invariant(1_000, 1_000), Ok(()));
        assert_eq!(
            check_backing_invariant(999, 1_000),
            Err(WlezError::BackingInvariantViolated {
                vault_lez: 999,
                total_supply: 1_000,
            })
        );
    }

    #[test]
    fn event_selectors_are_distinct_and_deterministic() {
        use crate::event::WlezEvent as _;
        let s1 = event::selector(event::TokenCreated::NAME);
        let s2 = event::selector(event::Wrapped::NAME);
        let s3 = event::selector(event::Unwrapped::NAME);
        assert_ne!(s1, s2);
        assert_ne!(s2, s3);
        assert_ne!(s1, s3);
        assert_eq!(s1, event::selector("TokenCreated"));
    }
}
