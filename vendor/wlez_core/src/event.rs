//! Events emitted by the wLEZ program.
//!
//! Selector convention follows `lee_core::program::ProgramEvent`:
//! the first 8 bytes of `sha256("wlez::<EventName>")`.

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::{account::AccountId, program::ProgramEvent};
use risc0_zkvm::sha::{Impl, Sha256 as _};

/// Trait implemented by every event emitted by wLEZ.
pub trait WlezEvent: BorshSerialize {
    const NAME: &'static str;

    #[must_use]
    fn to_program_event(&self) -> ProgramEvent {
        ProgramEvent {
            selector: selector(Self::NAME),
            data: borsh::to_vec(self).expect("borsh serialization is infallible"),
        }
    }
}

/// Computes `sha256("wlez::<name>")[..8]`.
#[must_use]
pub fn selector(name: &str) -> [u8; 8] {
    let digest = Impl::hash_bytes(format!("wlez::{name}").as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest.as_bytes()[..8]);
    out
}

/// Emitted once when `CreateToken` initializes the wLEZ token and settings PDA.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TokenCreated {
    pub settings: AccountId,
    pub vault: AccountId,
    pub definition: AccountId,
    pub burn_holding: AccountId,
    pub token_program: AccountId,
    pub name: String,
}

impl WlezEvent for TokenCreated {
    const NAME: &'static str = "TokenCreated";
}

/// Emitted whenever native LEZ is locked in the vault and wLEZ is minted 1:1.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Wrapped {
    pub from: AccountId,
    pub to_holding: AccountId,
    pub amount: u128,
}

impl WlezEvent for Wrapped {
    const NAME: &'static str = "Wrapped";
}

/// Emitted whenever wLEZ is burned and native LEZ is released 1:1 from the vault.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Unwrapped {
    pub from_holding: AccountId,
    pub to: AccountId,
    pub amount: u128,
}

impl WlezEvent for Unwrapped {
    const NAME: &'static str = "Unwrapped";
}
