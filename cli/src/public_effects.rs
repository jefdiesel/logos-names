//! What a public program call does to the accounts of the network's token program (Names 0.21,
//! `call_reaches_tokens`): `names module estimate` reports it for the approval sheet, and
//! `names module send` checks it again right before it signs (`token_limits`).
//!
//! The same open replay as a private call's plan (`private_call.rs`, step 2): the root call run
//! by LEE's own public executor (`ValidatedStateDiff::from_fee_settlement_invocation`, which takes
//! an authorization set instead of signatures) on a scratch state holding the call's programs and
//! the public accounts it declares, as the chain has them now. An asynchronous message to a
//! declared actor runs in the same transaction (LEZ v0.4.1 promotes it), so a transfer's credit
//! shows in the recipient's after-state; one to an actor the call doesn't declare stays a
//! publication and is reported as credited later.
//!
//! The token state is read in the canonical token program's layout (`token_core::TokenState` of
//! logos-blockchain/lez-programs, the copy Vest vendors: Borsh `Definition { name, total_supply,
//! authority }` is tag 0, `Holding { definition_id, balance }` tag 1), decoded by hand here: the
//! CLI's own `token_core` is the prototype program's (`wallet-tokens/`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context as _, Result, anyhow, bail};
use lee::{Account, Authority, GenesisBuilder, ValidatedStateDiff, program::Program};
use lee_core::{
    EncryptedNote, RecoveryBinding,
    account::{AccountId, Actor},
    program::Publication,
};
use wallet::AccountMention;

use crate::Client;

/// A canonical holding: `TokenState::Holding(TokenHolding { definition_id, balance })`, Borsh
/// tag 1, the definition's 32 bytes, the balance as a little-endian u128 (49 bytes).
pub(crate) fn canonical_holding(data: &[u8]) -> Option<(AccountId, u128)> {
    if data.len() != 49 || data[0] != 1 {
        return None;
    }
    let definition = <[u8; 32]>::try_from(&data[1..33]).ok()?;
    let balance = u128::from_le_bytes(<[u8; 16]>::try_from(&data[33..49]).ok()?);
    Some((AccountId::new(definition), balance))
}

/// A canonical definition's name and supply: `TokenState::Definition(TokenDefinition { name,
/// total_supply, authority })`, Borsh tag 0, the name (u32 length, UTF-8), the supply (u128) and
/// the authority (`Option<AccountId>`: 1 or 33 bytes). The name is the maker's text: control
/// characters are dropped.
pub(crate) fn canonical_definition(data: &[u8]) -> Option<(String, u128)> {
    if data.len() < 1 + 4 + 16 + 1 || data[0] != 0 {
        return None;
    }
    let len = usize::try_from(u32::from_le_bytes(<[u8; 4]>::try_from(&data[1..5]).ok()?)).ok()?;
    let end = 5_usize.checked_add(len)?;
    let name = std::str::from_utf8(data.get(5..end)?).ok()?;
    let rest = data.get(end..)?;
    match (rest.len(), rest.get(16).copied()) {
        (17, Some(0)) | (49, Some(1)) => {}
        _ => return None,
    }
    let supply = u128::from_le_bytes(<[u8; 16]>::try_from(&rest[..16]).ok()?);
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    Some((name.trim().to_owned(), supply))
}

/// `token_core::Internal::IncreaseBalance { definition, amount }`: the credit a holding sends the
/// recipient of a transfer (Borsh tag 0, 32 bytes, u128).
pub(crate) fn increase_balance(message: &[u8]) -> Option<(AccountId, u128)> {
    if message.len() != 49 || message[0] != 0 {
        return None;
    }
    let definition = <[u8; 32]>::try_from(&message[1..33]).ok()?;
    let amount = u128::from_le_bytes(<[u8; 16]>::try_from(&message[33..49]).ok()?);
    Some((AccountId::new(definition), amount))
}

/// Refuses a call whose replay (`Client::public_token_changes`) takes more from a holding than
/// the approval sheet showed: `limits` are `(account, most)`, `most` the base units that account's
/// holding may lose (what the trial run the person approved showed). A change the wallet can't
/// read is refused too.
pub(crate) fn check_token_limits(found: &serde_json::Value, limits: &[(String, u128)]) -> Result<()> {
    if let Some(first) = found["unreadable"].as_array().and_then(|list| list.first()) {
        bail!("this call changes token state the wallet can't read (on Public/{}); nothing was sent", first.as_str().unwrap_or_default());
    }
    let number = |value: &serde_json::Value| value.as_str().and_then(|text| text.parse::<u128>().ok());
    for (account, most) in limits {
        let mut taken: u128 = 0;
        for row in found["changes"].as_array().map(Vec::as_slice).unwrap_or_default() {
            if row["account"].as_str() != Some(account.as_str()) || row["kind"] == "definition" {
                continue;
            }
            let (Some(before), Some(after)) = (number(&row["before"]), number(&row["after"])) else {
                bail!("this call gives Public/{account} a token balance the wallet can't read; nothing was sent");
            };
            taken = taken.saturating_add(before.saturating_sub(after));
        }
        if taken > *most {
            bail!("this call would now take {taken} tokens from Public/{account}, more than the {most} the approval showed; nothing was sent");
        }
    }
    Ok(())
}

impl Client {
    /// The token holdings a public call over `mentions` (the root first) changes under
    /// `token_program`, by an open replay of it (see the module docs):
    ///
    /// ```json
    /// {"token_program": "<b58>",
    ///  "changes": [{"account", "definition", "name", "before", "after", "new"?: true},
    ///              {"account", "definition", "name", "before", "after", "kind": "definition"}],
    ///  "later": [{"account", "definition", "name", "amount"}],
    ///  "unreadable": ["<b58>"]}
    /// ```
    ///
    /// Amounts are base units as decimal text; `new` marks a holding set up by the call. A replay
    /// that fails is an error (the call would fail too).
    pub(crate) async fn public_token_changes(
        &self,
        mentions: &[AccountMention],
        message: &[u8],
        programs: &[(AccountId, Program)],
        token_program: AccountId,
    ) -> Result<serde_json::Value> {
        let root = mentions.first().map(AccountMention::actor).ok_or_else(|| anyhow!("a call needs a root actor"))?;
        // The public accounts the call declares, as the chain has them now.
        let mut accounts: BTreeMap<AccountId, lee_core::account::AccountData> = BTreeMap::new();
        for mention in mentions {
            let actor = mention.actor();
            let state = self.actor_state_of(actor.account_id, actor.program_account_id).await?;
            accounts.entry(actor.account_id).or_default().set_actor_state(actor.program_account_id, state.into());
        }
        // Signed as `simulate` signs it: the authorizing public accounts this wallet holds keys for.
        let signers: HashSet<AccountId> = mentions
            .iter()
            .filter(|mention| mention.authorizes)
            .filter_map(|mention| mention.identity.public_account_id())
            .filter(|account| self.wallet.get_account_initial_key(*account).is_some())
            .collect();
        let mut public_actors: BTreeMap<Actor, Authority> = BTreeMap::new();
        for mention in mentions {
            let signs = mention.authorizes && signers.contains(&mention.identity.account_id());
            let authority = public_actors.entry(mention.actor()).or_insert(Authority::None);
            if signs {
                *authority = Authority::Signer;
            }
        }
        let public_accounts: Vec<(AccountId, Account)> =
            accounts.iter().map(|(id, data)| (*id, Account { data: data.clone(), ..Account::default() })).collect();
        let mut state = GenesisBuilder::new()
            .with_public_accounts(public_accounts)
            .with_programs_at(programs.iter().map(|(id, program)| (*id, program.clone(), false)))
            .build()
            .with_recovery_bindings(accounts.keys().copied().map(|address| RecoveryBinding { address, note: EncryptedNote::default() }));
        let block = self.wallet.get_last_block_id().await.context("could not read the chain's height")?;
        let now = u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis()).unwrap_or(u64::MAX);
        let replay = ValidatedStateDiff::from_fee_settlement_invocation(root, message, public_actors, &signers, &state, block + 1, now)
            .and_then(|diff| state.apply_state_diff(diff));
        if let Err(error) = replay {
            bail!("replaying it fails ({error})");
        }

        // Every declared actor of the token program: its state before and after.
        let token_accounts: BTreeSet<AccountId> = mentions
            .iter()
            .map(AccountMention::actor)
            .filter(|actor| actor.program_account_id == token_program)
            .map(|actor| actor.account_id)
            .collect();
        let mut names: BTreeMap<AccountId, Option<String>> = BTreeMap::new();
        let mut changes: Vec<serde_json::Value> = Vec::new();
        let mut unreadable: BTreeSet<AccountId> = BTreeSet::new();
        for id in &token_accounts {
            let before = accounts.get(id).map(|data| data.actor_state(token_program).to_vec()).unwrap_or_default();
            let after = state.get_account_by_id(*id).data.actor_state(token_program).to_vec();
            if let Some((name, _)) = canonical_definition(&after).or_else(|| canonical_definition(&before)) {
                names.insert(*id, (!name.is_empty()).then_some(name));
            }
            if before == after {
                continue;
            }
            match (canonical_holding(&before), canonical_holding(&after), canonical_definition(&before), canonical_definition(&after)) {
                (_, Some((definition, balance)), _, _) if before.is_empty() => changes.push(serde_json::json!({
                    "account": id.to_string(), "definition": definition.to_string(),
                    "before": "0", "after": balance.to_string(), "new": true,
                })),
                (Some((was, b)), Some((now_held, a)), _, _) if was == now_held => changes.push(serde_json::json!({
                    "account": id.to_string(), "definition": was.to_string(),
                    "before": b.to_string(), "after": a.to_string(),
                })),
                (_, _, Some((_, b)), Some((_, a))) => changes.push(serde_json::json!({
                    "account": id.to_string(), "definition": id.to_string(),
                    "before": b.to_string(), "after": a.to_string(), "kind": "definition",
                })),
                _ => {
                    unreadable.insert(*id);
                }
            }
        }
        // Credits sent to token actors the call doesn't declare: taken in later.
        let mut later: Vec<serde_json::Value> = Vec::new();
        for (_, publication) in state.publications_from(0) {
            let Publication::Clear(body) = publication else { continue };
            if body.to.program_account_id != token_program {
                continue;
            }
            match increase_balance(&body.message) {
                Some((definition, amount)) => later.push(serde_json::json!({
                    "account": body.to.account_id.to_string(), "definition": definition.to_string(), "amount": amount.to_string(),
                })),
                None => {
                    unreadable.insert(body.to.account_id);
                }
            }
        }
        // Each token's name, as its definition gives it.
        for row in changes.iter_mut().chain(later.iter_mut()) {
            let Some(definition) = row["definition"].as_str().and_then(|text| crate::parse_account(text).ok()) else { continue };
            if !names.contains_key(&definition) {
                let read = self.actor_state_of(definition, token_program).await.ok();
                let name = read.as_deref().and_then(canonical_definition).map(|(name, _)| name).filter(|name| !name.is_empty());
                names.insert(definition, name);
            }
            row["name"] = serde_json::json!(names.get(&definition).cloned().flatten());
        }
        Ok(serde_json::json!({
            "token_program": token_program.to_string(),
            "changes": changes,
            "later": later,
            "unreadable": unreadable.iter().map(ToString::to_string).collect::<Vec<_>>(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(definition: [u8; 32], balance: u128) -> Vec<u8> {
        let mut out = vec![1];
        out.extend_from_slice(&definition);
        out.extend_from_slice(&balance.to_le_bytes());
        out
    }

    fn definition(name: &str, supply: u128, authority: Option<[u8; 32]>) -> Vec<u8> {
        let mut out = vec![0];
        out.extend_from_slice(&u32::try_from(name.len()).unwrap().to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&supply.to_le_bytes());
        match authority {
            None => out.push(0),
            Some(id) => {
                out.push(1);
                out.extend_from_slice(&id);
            }
        }
        out
    }

    /// The canonical token program's state, as Vest's vendored `token_core` writes it.
    #[test]
    fn canonical_token_state_reads() {
        assert_eq!(canonical_holding(&holding([7; 32], 32_581_543)), Some((AccountId::new([7; 32]), 32_581_543)));
        assert_eq!(canonical_holding(&[]), None);
        assert_eq!(canonical_holding(&definition("VESTTEST", 5, None)), None);
        assert_eq!(canonical_definition(&definition("VESTTEST", 1_000_000_000, None)), Some(("VESTTEST".to_owned(), 1_000_000_000)));
        assert_eq!(canonical_definition(&definition("A\u{202E}B", 9, Some([3; 32]))), Some(("A\u{202E}B".to_owned(), 9)), "only control characters are dropped here; the module cleans the rest");
        assert_eq!(canonical_definition(&definition("A\nB", 9, None)), Some(("AB".to_owned(), 9)));
        assert_eq!(canonical_definition(&holding([7; 32], 1)), None);
        let mut long = definition("X", 1, None);
        long.push(0);
        assert_eq!(canonical_definition(&long), None, "trailing bytes are not a definition");
        let mut credit = vec![0];
        credit.extend_from_slice(&[4; 32]);
        credit.extend_from_slice(&6_u128.to_le_bytes());
        assert_eq!(increase_balance(&credit), Some((AccountId::new([4; 32]), 6)));
        assert_eq!(increase_balance(&credit[..48]), None);
    }

    /// The send refuses a call that would take more from a holding than the sheet showed.
    #[test]
    fn a_send_takes_no_more_tokens_than_the_sheet_showed() {
        let me = AccountId::new([2; 32]).to_string();
        let found = |before: &str, after: &str| {
            serde_json::json!({ "changes": [
                { "account": me, "definition": "d", "before": before, "after": after },
                { "account": "other", "definition": "d", "before": "0", "after": "500" },
            ], "unreadable": [] })
        };
        assert!(check_token_limits(&found("1000", "500"), &[(me.clone(), 500)]).is_ok());
        assert!(check_token_limits(&found("1000", "900"), &[(me.clone(), 500)]).is_ok(), "less is fine");
        assert!(check_token_limits(&found("5", "105"), &[(me.clone(), 0)]).is_ok(), "receiving is fine");
        let refused = check_token_limits(&found("1000", "400"), &[(me.clone(), 500)]).unwrap_err().to_string();
        assert!(refused.contains("more than the 500 the approval showed") && refused.contains("nothing was sent"), "{refused}");
        assert!(check_token_limits(&found("x", "1"), &[(me.clone(), 500)]).is_err());
        let unread = serde_json::json!({ "changes": [], "unreadable": [me.clone()] });
        assert!(check_token_limits(&unread, &[(me, 500)]).unwrap_err().to_string().contains("can't read"));
    }
}
