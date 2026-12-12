//! Privacy-preserving transactions on the engine test's state: private accounts known by their
//! keys, run through LEZ's privacy-preserving circuit by `lee::execute_and_prove` and settled
//! with `V03State::transition_from_privacy_preserving_transaction`.
//!
//! The circuit and every program in it really execute; under `RISC0_DEV_MODE=1` the proof is
//! a fake receipt that only a dev-mode verifier accepts, so this checks everything but the
//! cryptography of the proof. Adapted from lez-programs 1a549ea
//! `programs/integration_tests/src/private.rs` (MIT OR Apache-2.0), with real block times
//! (the registry's validity windows need them) and this test's public signers.

use std::{borrow::Cow, collections::BTreeSet};

use lee::{
    PrivacyPreservingTransaction, PublicAccountEvidence, ProvingInput, PublicExecutionContext,
    RootCall, SenderPresentation, Simulation, TransactionEntry, V03State,
    error::LeeError,
    execute_and_prove, simulate_privacy_preserving_transaction,
    privacy_preserving_transaction::{circuit::ProgramCatalog, message::Message, witness_set::WitnessSet},
    program::Program,
    signature::{INITIAL_KEY_TYPE, Signer},
    test_utils::{TestPrivateKeys, no_seal, signed_by},
};
use lee_core::{
    AuthorizationSecretKey, Commitment, DUMMY_COMMITMENT_HASH, MembershipProof, NullifierWitness,
    PrivateWitness, RegularKey, WitnessKind,
    account::{Account, AccountId, Actor, Nonce},
};

use super::Who;

/// A private account: its keys and the account the chain committed to last, if any.
pub struct PrivateAccount {
    keys: TestPrivateKeys,
    account: Option<Account>,
}

impl PrivateAccount {
    /// A fresh private account; `byte` picks its keys.
    pub fn new(byte: u8) -> Self {
        Self {
            keys: TestPrivateKeys {
                ask: AuthorizationSecretKey([byte; 32]),
                d: [byte.wrapping_add(1); 32],
                z: [byte.wrapping_add(2); 32],
            },
            account: None,
        }
    }

    pub fn id(&self) -> AccountId {
        self.keys.account_id()
    }

    /// Records that the last transaction left `actor_state` on this account under `program`
    /// (and nothing else changed), checked against the commitment the transaction added.
    pub fn settle(&mut self, state: &V03State, program: AccountId, actor_state: Vec<u8>) {
        let previous = self.account.clone().unwrap_or_default();
        let account = Account {
            nonce: previous.nonce.private_account_nonce_increment(&self.keys.nsk()),
            data: previous.data.with_actor_state(program, actor_state.into()),
        };
        assert!(
            self.membership_proof(state, &account).is_some(),
            "the transaction committed another state for private account {}",
            self.id()
        );
        self.account = Some(account);
    }

    /// With its authorization key (`authorized`), granting its actors under `programs` at the
    /// root, else with its nullifier key only: it can be credited, not debited.
    fn witness(&self, state: &V03State, authorized: bool, programs: &BTreeSet<AccountId>) -> PrivateWitness {
        let kind = if authorized {
            RegularKey::Authorized(self.keys.ask)
        } else {
            RegularKey::Nullifying(self.keys.nsk())
        };
        let nullifier = match &self.account {
            None => NullifierWitness::Init { commitment_root: DUMMY_COMMITMENT_HASH },
            Some(account) => NullifierWitness::Update {
                account: account.clone(),
                membership_proof: self.membership_proof(state, account).expect("a private account's last state is committed"),
            },
        };
        PrivateWitness {
            vpk: self.keys.vpk(),
            random_seed: [0; 32],
            kind: WitnessKind::Regular(kind),
            nullifier,
            address_openings: BTreeSet::new(),
            signer_programs: if authorized { programs.clone() } else { BTreeSet::new() },
        }
    }

    fn membership_proof(&self, state: &V03State, account: &Account) -> Option<MembershipProof> {
        state.get_proof_for_commitment(&Commitment::new(&self.id(), account))
    }
}

/// A privacy-preserving transaction, built up and then sent with [`PrivateCall::submit`].
pub struct PrivateCall<'a> {
    root: Actor,
    message: Vec<u8>,
    private: Vec<(&'a PrivateAccount, bool)>,
    public: Vec<Actor>,
    signers: Vec<(AccountId, Signer)>,
    promoted: Vec<AccountId>,
    presentation: SenderPresentation,
    evidence: Vec<PublicAccountEvidence>,
}

impl<'a> PrivateCall<'a> {
    /// A call sending `message` to `root`, showing private senders to public actors under a
    /// blinded alias (as the wallet does), not their id.
    pub fn to(root: Actor, message: &impl borsh::BorshSerialize) -> Self {
        Self {
            root,
            message: borsh::to_vec(message).expect("borsh serialization is infallible"),
            private: Vec::new(),
            public: Vec::new(),
            signers: Vec::new(),
            promoted: Vec::new(),
            presentation: SenderPresentation::Blinded([9; 32]),
            evidence: Vec::new(),
        }
    }

    /// The accounts of the actors run publicly.
    pub fn public_accounts(&self) -> BTreeSet<AccountId> {
        self.public.iter().map(|actor| actor.account_id).collect()
    }

    /// Shows that these new accounts are public PDAs, as a public transaction's evidence does.
    pub fn evidence(mut self, evidence: Vec<PublicAccountEvidence>) -> Self {
        self.evidence = evidence;
        self
    }

    /// Takes part with its authorization key, the private counterpart of a signature.
    pub fn authorized(mut self, account: &'a PrivateAccount) -> Self {
        self.private.push((account, true));
        self
    }

    /// Takes part with its nullifier key only: it can be credited, not debited.
    pub fn witnessed(mut self, account: &'a PrivateAccount) -> Self {
        self.private.push((account, false));
        self
    }

    /// Runs these actors publicly.
    pub fn public(mut self, actors: impl IntoIterator<Item = Actor>) -> Self {
        self.public.extend(actors);
        self
    }

    /// Signs with `who` at its current nonce, authorizing its declared public actors.
    pub fn signer(mut self, who: &Who) -> Self {
        let key = Signer::new(&who.secret, Nonce(who.nonce), INITIAL_KEY_TYPE, INITIAL_KEY_TYPE);
        self.signers.push((who.id, key));
        self
    }

    /// Runs async messages to `account`, which takes part in the call, in this transaction.
    pub fn promote(mut self, account: &PrivateAccount) -> Self {
        self.promoted.push(account.id());
        self
    }

    /// Proves the call against `state` and settles it there in block `block` at `now`; returns
    /// the transaction as the chain received it and the cycles its public part metered (what the
    /// fee is priced on).
    pub fn submit(
        self,
        state: &mut V03State,
        programs: &[(AccountId, &'static [u8])],
        block: u64,
        now: u64,
    ) -> Result<(PrivacyPreservingTransaction, u64), LeeError> {
        let Self { root, message, private, public, signers, promoted, presentation, evidence } = self;
        let mut seen = BTreeSet::new();
        let public: Vec<Actor> = public.into_iter().filter(|actor| seen.insert(*actor)).collect();
        let catalog: ProgramCatalog = programs
            .iter()
            .map(|(id, elf)| (*id, Program::new(Cow::Borrowed(*elf)).expect("the guest loads")))
            .collect();
        let simulation = Simulation {
            public_actor_states: public
                .iter()
                .map(|actor| {
                    let account = state.get_account_by_id(actor.account_id);
                    (*actor, account.data.actor_state(actor.program_account_id).clone())
                })
                .collect(),
            admitted_accounts: None,
        };
        let signer_ids: Vec<AccountId> = signers.iter().map(|(id, _)| *id).collect();
        let program_ids: BTreeSet<AccountId> = programs.iter().map(|(id, _)| *id).collect();
        let mut public_context = PublicExecutionContext::new(
            signed_by(public.iter().copied(), signer_ids.iter().copied()),
            signer_ids.iter().copied(),
        );
        // A public root holds an authorized private account's grants under its canonical address.
        if public_context.runs_publicly(root) {
            public_context.private_signers = private
                .iter()
                .filter(|(_, authorized)| *authorized)
                .flat_map(|(account, _)| program_ids.iter().map(move |program| Actor::new(account.id(), *program)))
                .collect();
        }
        let input = ProvingInput {
            claims: Vec::new(),
            root: TransactionEntry::Sync(RootCall { to: root, message }),
            public_context,
            private_witnesses: private
                .iter()
                .map(|(account, authorized)| account.witness(state, *authorized, &program_ids))
                .collect(),
            dummy_inputs: Vec::new(),
            ciphertext_padding: None,
            recoveries: Vec::new(),
            private_promotions: BTreeSet::new(),
            fee: None,
        };
        let cycles = simulate_privacy_preserving_transaction(
            &input,
            &simulation,
            &catalog,
            |_| presentation,
            |_, body: &lee::MessageBody| promoted.contains(&body.to.account_id),
        )?;
        let (output, proof) = execute_and_prove(
            input,
            &simulation,
            &catalog,
            |_| presentation,
            |_, body: &lee::MessageBody| promoted.contains(&body.to.account_id),
            no_seal,
        )?;
        let nonces = signer_ids.iter().map(|id| (*id, state.get_account_by_id(*id).nonce)).collect();
        let mut message = Message::from_circuit_output(nonces, output);
        message.admission_evidence = evidence;
        let keys: Vec<Signer> = signers.into_iter().map(|(_, key)| key).collect();
        let witness = WitnessSet::sign(&message, proof, &state.zone(), &keys);
        let tx = PrivacyPreservingTransaction::new(message, witness);
        state.transition_from_privacy_preserving_transaction(&tx, block, now)?;
        Ok((tx, cycles))
    }
}

/// Whether `needle` occurs anywhere in `haystack`.
pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}
