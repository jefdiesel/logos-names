//! Wrap native LEZ into wLEZ and unwrap wLEZ back into native LEZ (1:1 in base units).
//!
//! Uses the immutable wLEZ program (`wlez_core`, vendored in `vendor/wlez_core/`):
//! - `names wrap --amount <LEZ> [--to-account <holding>] [--from <public>] [--dry-run] [--json]`
//! - `names unwrap --amount <wLEZ> [--to <public>] [--from-account <holding>] [--dry-run] [--json]`
//!
//! The wLEZ holding is a normal key-signed public account under the existing per-token account
//! rules (`token:<first 8 of definition>`), auto-initialized on first wrap in the same
//! transaction by signing `(to_holding, token_program)`.

use anyhow::{Context as _, Result, anyhow, bail};
use clap::Args;
use common::HashType;
use lee_core::account::AccountId;
use wallet::{AccountIdentity, AccountMention};

use crate::{
    Client, parse_account,
    tokens::{derive_ata, parse_amount, token_account_label},
};

/// Fallback cycle estimate for `Wrap` / `Unwrap` on bare builds without r0vm.
pub const UNCHECKED_WRAP_CYCLES: u64 = 400_000;

/// Network programs required for wrapping / unwrapping LEZ <-> wLEZ.
#[derive(Debug, Clone, Default)]
pub struct WrapEnv {
    pub wlez_program: Option<AccountId>,
    pub wlez_definition: Option<AccountId>,
    pub wlez_symbol: String,
    pub token_program: Option<AccountId>,
    pub ata_program: Option<AccountId>,
}

#[derive(Debug, Clone, Args)]
pub struct WrapArgs {
    /// Amount of native LEZ to wrap (1:1 in base units, above zero).
    #[arg(long, value_parser = parse_amount)]
    pub amount: u128,

    /// Public account providing the native LEZ (defaults to this wallet's default public account).
    #[arg(long, value_parser = parse_account)]
    pub from: Option<AccountId>,

    /// Public holding account that receives the minted wLEZ (defaults to this wallet's per-token
    /// wLEZ account, created and initialized on first wrap in the same transaction).
    #[arg(long, value_parser = parse_account)]
    pub to_account: Option<AccountId>,

    /// Public account that pays transaction fees (defaults to `--from`).
    #[arg(long, value_parser = parse_account)]
    pub payer: Option<AccountId>,

    /// Validate and print the wrap plan and instruction without creating accounts or sending.
    #[arg(long)]
    pub dry_run: bool,

    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Args)]
pub struct UnwrapArgs {
    /// Amount of wLEZ to unwrap into native LEZ (1:1 in base units, above zero).
    #[arg(long, value_parser = parse_amount)]
    pub amount: u128,

    /// Public holding account holding the wLEZ to burn (defaults to this wallet's per-token wLEZ
    /// account; moves from the main account's receive address first if needed).
    #[arg(long, value_parser = parse_account)]
    pub from_account: Option<AccountId>,

    /// Public account that receives the released native LEZ (defaults to this wallet's default
    /// public account).
    #[arg(long, value_parser = parse_account)]
    pub to: Option<AccountId>,

    /// Public account that pays transaction fees (defaults to this wallet's default public account).
    #[arg(long, value_parser = parse_account)]
    pub payer: Option<AccountId>,

    /// Validate and print the unwrap plan and instruction without sending.
    #[arg(long)]
    pub dry_run: bool,

    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

/// Borsh bytes of `wlez_core::Instruction::Wrap`.
pub(crate) fn wrap_message(from: AccountId, to_holding: AccountId, amount: u128) -> Vec<u8> {
    borsh::to_vec(&wlez_core::Instruction::Wrap {
        from,
        to_holding,
        amount,
    })
    .expect("wlez Wrap instruction serializes")
}

/// Borsh bytes of `wlez_core::Instruction::Unwrap`.
pub(crate) fn unwrap_message(from_holding: AccountId, to: AccountId, amount: u128) -> Vec<u8> {
    borsh::to_vec(&wlez_core::Instruction::Unwrap {
        from_holding,
        to,
        amount,
    })
    .expect("wlez Unwrap instruction serializes")
}

/// Declared actors for `Instruction::Wrap`, in the exact order of `wlez_core::wrap_actors`:
/// root `(settings_pda, wlez_program)`, `(from, NATIVE)` (signs), `(vault_pda, NATIVE)`,
/// `(definition_pda, token_program)`, `(to_holding, token_program)` (signs when initializing).
pub(crate) fn wrap_mentions(
    wlez_program: AccountId,
    token_program: AccountId,
    from: AccountId,
    to_holding: AccountId,
    initialize_holding: bool,
) -> Vec<AccountMention> {
    let to_id = if initialize_holding {
        AccountIdentity::Public(to_holding)
    } else {
        AccountIdentity::PublicNoSign(to_holding)
    };
    vec![
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::settings_seed(),
        }
        .select_program_actor_state(wlez_program),
        AccountIdentity::Public(from).balance(),
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::vault_seed(),
        }
        .balance(),
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::definition_seed(),
        }
        .select_program_actor_state(token_program),
        to_id.select_program_actor_state(token_program),
    ]
}

/// Declared actors for `Instruction::Unwrap`, in the exact order of `wlez_core::unwrap_actors`:
/// root `(settings_pda, wlez_program)`, `(from_holding, token_program)` (signs),
/// `(burn_holding_pda, token_program)`, `(definition_pda, token_program)`,
/// `(vault_pda, NATIVE)`, `(to, NATIVE)`.
pub(crate) fn unwrap_mentions(
    wlez_program: AccountId,
    token_program: AccountId,
    from_holding: AccountId,
    to: AccountId,
) -> Vec<AccountMention> {
    vec![
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::settings_seed(),
        }
        .select_program_actor_state(wlez_program),
        AccountIdentity::Public(from_holding).select_program_actor_state(token_program),
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::burn_holding_seed(),
        }
        .select_program_actor_state(token_program),
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::definition_seed(),
        }
        .select_program_actor_state(token_program),
        AccountIdentity::PublicPda {
            program: wlez_program,
            seed: wlez_core::vault_seed(),
        }
        .balance(),
        AccountIdentity::PublicNoSign(to).balance(),
    ]
}

/// Checks that an optional profile-configured `definition` matches the program's derived
/// `definition_pda` (never allowing a look-alike or mismatched definition).
pub(crate) fn check_wrapped_definition(
    wlez_program: AccountId,
    profile_definition: Option<AccountId>,
) -> Result<wlez_core::Pdas> {
    let pdas = wlez_core::Pdas::derive(&wlez_program);
    if let Some(expected) = profile_definition {
        if expected != pdas.definition {
            bail!(
                "the network profile's wrapped_native.definition ({expected}) does not match the wLEZ program's derived definition ({}); nothing was sent",
                pdas.definition
            );
        }
    }
    Ok(pdas)
}

/// One step in an unwrap plan (same ATA top-up pattern as `names swap`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UnwrapStep {
    InitializeHolding { definition: AccountId },
    MoveAtaToHolding { definition: AccountId, amount: u128 },
    Unwrap { amount: u128 },
}

pub(crate) fn plan_unwrap(
    definition: AccountId,
    amount: u128,
    holding_initialized: bool,
    holding_balance: u128,
    ata_balance: u128,
) -> Result<Vec<UnwrapStep>> {
    if amount == 0 {
        bail!("the unwrap amount must be more than 0");
    }
    let total = holding_balance.saturating_add(ata_balance);
    if total < amount {
        bail!(
            "insufficient wLEZ balance: holding has {holding_balance}, receive address (ATA) has {ata_balance}, need {amount}"
        );
    }
    let mut steps = Vec::new();
    let shortfall = amount.saturating_sub(holding_balance);
    if shortfall > 0 {
        if !holding_initialized {
            steps.push(UnwrapStep::InitializeHolding { definition });
        }
        steps.push(UnwrapStep::MoveAtaToHolding {
            definition,
            amount: shortfall,
        });
    }
    steps.push(UnwrapStep::Unwrap { amount });
    Ok(steps)
}

impl Client {
    async fn read_wlez_settings(&self, wlez_program: AccountId) -> Result<wlez_core::Settings> {
        let pdas = wlez_core::Pdas::derive(&wlez_program);
        let state = self.actor_state_of(pdas.settings, wlez_program).await?;
        if state.is_empty() {
            bail!(
                "wLEZ program {wlez_program} is not initialized yet (settings PDA {} is empty)",
                pdas.settings
            );
        }
        match borsh::from_slice::<wlez_core::WlezState>(&state)
            .context("wLEZ settings actor state did not decode")?
        {
            wlez_core::WlezState::Settings(settings) => {
                if settings.definition != pdas.definition {
                    bail!(
                        "wLEZ settings definition ({}) does not match derived definition ({})",
                        settings.definition,
                        pdas.definition
                    );
                }
                Ok(settings)
            }
            wlez_core::WlezState::Vault => {
                bail!("{} is a vault marker, not wLEZ settings", pdas.settings)
            }
        }
    }

    pub async fn wrap(&mut self, env: &WrapEnv, args: WrapArgs) -> Result<()> {
        let wlez_program = env.wlez_program.ok_or_else(|| {
            anyhow!(
                "no wLEZ program configured: pass --wlez-program <account ID> or use a network profile with wrapped_native"
            )
        })?;
        let pdas = check_wrapped_definition(wlez_program, env.wlez_definition)?;
        let symbol = if env.wlez_symbol.trim().is_empty() {
            wlez_core::DEFAULT_TOKEN_NAME
        } else {
            env.wlez_symbol.trim()
        };

        let from = match args.from {
            Some(id) => id,
            None => self.default_public_account()?,
        };
        if self.wallet.get_account_initial_key(from).is_none() {
            bail!("Public/{from} isn't a public account of this wallet");
        }
        let fee_payer = args.payer.unwrap_or(from);
        if self.wallet.get_account_initial_key(fee_payer).is_none() {
            bail!("Public/{fee_payer} isn't a public account of this wallet");
        }

        let settings = self.read_wlez_settings(wlez_program).await?;
        let token_program = settings.token_program;
        if let Some(expected_tok) = env.token_program {
            if expected_tok != token_program {
                bail!(
                    "wLEZ program {wlez_program} uses token program {token_program}, not this network's {expected_tok}"
                );
            }
        }

        let existing_holding = args
            .to_account
            .or_else(|| self.find_token_account(pdas.definition));

        let (to_holding_opt, initialize_holding) = match existing_holding {
            Some(id) => match self.official_holding_state(token_program, id).await? {
                Some(h) if h.definition_id == pdas.definition => (Some(id), false),
                Some(h) => bail!(
                    "account Public/{id} already holds another token ({}); an account can hold only one token",
                    h.definition_id
                ),
                None => {
                    if self.wallet.get_account_initial_key(id).is_none() {
                        bail!(
                            "Public/{id} is uninitialized and isn't a public account of this wallet, so it cannot be initialized during wrap"
                        );
                    }
                    (Some(id), true)
                }
            },
            None => (None, true),
        };

        if args.dry_run {
            let preview_holding = to_holding_opt.unwrap_or(from);
            wlez_core::validate_wrap(wlez_program, &settings, from, preview_holding, args.amount)
                .map_err(|e| anyhow!("{e}"))?;
            let message = to_holding_opt.map(|to| wrap_message(from, to, args.amount));
            if args.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "dry_run": true,
                        "action": "wrap",
                        "symbol": symbol,
                        "wlez_program": wlez_program.to_string(),
                        "token_program": token_program.to_string(),
                        "definition": pdas.definition.to_string(),
                        "settings_pda": pdas.settings.to_string(),
                        "vault_pda": pdas.vault.to_string(),
                        "from": format!("Public/{from}"),
                        "to_account": to_holding_opt.map(|id| format!("Public/{id}")),
                        "will_create_account": to_holding_opt.is_none(),
                        "initialize_holding": initialize_holding,
                        "fee_payer": format!("Public/{fee_payer}"),
                        "amount": args.amount.to_string(),
                        "amount_out": args.amount.to_string(),
                        "rate": "1:1",
                        "instruction": message.as_deref().map(hex::encode),
                    })
                );
            } else {
                let dest = match to_holding_opt {
                    Some(id) if initialize_holding => format!("Public/{id} (initialized in the same transaction)"),
                    Some(id) => format!("Public/{id}"),
                    None => format!(
                        "new token account ({}, created and initialized on first wrap)",
                        token_account_label(pdas.definition)
                    ),
                };
                println!("dry run: Wrap {} LEZ into {} {symbol} (1:1)", args.amount, args.amount);
                println!("  from         Public/{from}");
                println!("  to holding   {dest}");
                println!("  wLEZ program {wlez_program}");
                println!("  definition   {}", pdas.definition);
                println!("  vault        {}", pdas.vault);
            }
            return Ok(());
        }

        let to_holding = match to_holding_opt {
            Some(id) => id,
            None => self.ensure_token_account_key(pdas.definition)?.0,
        };
        wlez_core::validate_wrap(wlez_program, &settings, from, to_holding, args.amount)
            .map_err(|e| anyhow!("{e}"))?;

        let mentions = wrap_mentions(
            wlez_program,
            token_program,
            from,
            to_holding,
            initialize_holding,
        );
        let programs = if crate::prover::can_run() {
            vec![
                (
                    wlez_program,
                    self.program_at(
                        wlez_program,
                        "NAMES_WLEZ_PROGRAM_ELF",
                        "lez-wlez",
                        "the wLEZ program",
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

        let message = wrap_message(from, to_holding, args.amount);
        let spent = if fee_payer == from { args.amount } else { 0 };
        if fee_payer != from {
            let bal = self.wallet.get_account_balance(from).await?;
            if bal < args.amount {
                bail!("Public/{from} holds {bal} LEZ; need {} LEZ to wrap", args.amount);
            }
        }
        println!(
            "wrapping {} LEZ from Public/{from} into {} {symbol} at Public/{to_holding}{}",
            args.amount,
            args.amount,
            if initialize_holding { " (initializing holding in the same transaction)" } else { "" }
        );
        let (hash, block) = self
            .submit_public_program_call_with_spent(
                mentions,
                message,
                programs,
                fee_payer,
                spent,
                UNCHECKED_WRAP_CYCLES,
            )
            .await?;

        if args.json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "action": "wrap",
                    "symbol": symbol,
                    "wlez_program": wlez_program.to_string(),
                    "definition": pdas.definition.to_string(),
                    "from": format!("Public/{from}"),
                    "to_account": format!("Public/{to_holding}"),
                    "initialized_holding": initialize_holding,
                    "amount": args.amount.to_string(),
                    "amount_out": args.amount.to_string(),
                })
            );
        } else {
            println!(
                "wrapped {} LEZ into {} {symbol} at Public/{to_holding}",
                args.amount, args.amount
            );
        }
        Ok(())
    }

    pub async fn unwrap(&mut self, env: &WrapEnv, args: UnwrapArgs) -> Result<()> {
        let wlez_program = env.wlez_program.ok_or_else(|| {
            anyhow!(
                "no wLEZ program configured: pass --wlez-program <account ID> or use a network profile with wrapped_native"
            )
        })?;
        let pdas = check_wrapped_definition(wlez_program, env.wlez_definition)?;
        let symbol = if env.wlez_symbol.trim().is_empty() {
            wlez_core::DEFAULT_TOKEN_NAME
        } else {
            env.wlez_symbol.trim()
        };

        let owner = self.default_public_account()?;
        let to = args.to.unwrap_or(owner);
        let fee_payer = args.payer.unwrap_or(owner);
        if self.wallet.get_account_initial_key(fee_payer).is_none() {
            bail!("Public/{fee_payer} isn't a public account of this wallet");
        }
        if let Some(id) = args.from_account {
            if self.wallet.get_account_initial_key(id).is_none() {
                bail!("Public/{id} isn't a public account of this wallet");
            }
        }

        let settings = self.read_wlez_settings(wlez_program).await?;
        let token_program = settings.token_program;
        if let Some(expected_tok) = env.token_program {
            if expected_tok != token_program {
                bail!(
                    "wLEZ program {wlez_program} uses token program {token_program}, not this network's {expected_tok}"
                );
            }
        }

        let existing_holding = args
            .from_account
            .or_else(|| self.find_token_account(pdas.definition));
        let (holding_initialized, holding_balance) = match existing_holding {
            Some(id) => match self.official_holding_state(token_program, id).await? {
                Some(h) if h.definition_id == pdas.definition => (true, h.balance),
                Some(h) => bail!(
                    "account Public/{id} holds another token ({}), not {symbol}",
                    h.definition_id
                ),
                None => (false, 0),
            },
            None => (false, 0),
        };
        let ata_balance = if args.from_account.is_none() {
            match env.ata_program {
                Some(ata_prog) => {
                    let (ata_id, _) = derive_ata(ata_prog, token_program, owner, pdas.definition);
                    match self.official_holding_state(token_program, ata_id).await? {
                        Some(h) if h.definition_id == pdas.definition => h.balance,
                        _ => 0,
                    }
                }
                None => 0,
            }
        } else {
            0
        };

        let steps = plan_unwrap(
            pdas.definition,
            args.amount,
            holding_initialized,
            holding_balance,
            ata_balance,
        )?;

        if args.dry_run {
            let preview_from = existing_holding.unwrap_or(owner);
            wlez_core::validate_unwrap(wlez_program, &settings, preview_from, to, args.amount)
                .map_err(|e| anyhow!("{e}"))?;
            let message = existing_holding.map(|from| unwrap_message(from, to, args.amount));
            if args.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "dry_run": true,
                        "action": "unwrap",
                        "symbol": symbol,
                        "wlez_program": wlez_program.to_string(),
                        "token_program": token_program.to_string(),
                        "definition": pdas.definition.to_string(),
                        "settings_pda": pdas.settings.to_string(),
                        "vault_pda": pdas.vault.to_string(),
                        "burn_holding_pda": pdas.burn_holding.to_string(),
                        "from_account": existing_holding.map(|id| format!("Public/{id}")),
                        "to": format!("Public/{to}"),
                        "fee_payer": format!("Public/{fee_payer}"),
                        "amount": args.amount.to_string(),
                        "amount_out": args.amount.to_string(),
                        "steps": steps.len(),
                        "rate": "1:1",
                        "instruction": message.as_deref().map(hex::encode),
                    })
                );
            } else {
                println!("dry run: Unwrap {} {symbol} into {} LEZ (1:1)", args.amount, args.amount);
                println!(
                    "  from holding {}",
                    existing_holding.map_or_else(|| "new token account (from receive address)".to_owned(), |id| format!("Public/{id}"))
                );
                println!("  to           Public/{to}");
                println!("  steps        {}", steps.len());
                println!("  wLEZ program {wlez_program}");
                println!("  definition   {}", pdas.definition);
            }
            return Ok(());
        }

        let mut from_holding = existing_holding;
        let mut unwrap_tx: Option<(HashType, u64)> = None;

        for step in &steps {
            match *step {
                UnwrapStep::InitializeHolding { definition } => {
                    let ta = match args.from_account {
                        Some(id) => {
                            self.initialize_official_holding(token_program, id, definition, fee_payer)
                                .await?;
                            id
                        }
                        None => {
                            self.ensure_token_account(token_program, definition, fee_payer)
                                .await?
                                .0
                        }
                    };
                    from_holding = Some(ta);
                }
                UnwrapStep::MoveAtaToHolding { definition, amount } => {
                    let ata_prog = env.ata_program.ok_or_else(|| {
                        anyhow!(
                            "no ATA program configured: pass --ata-program <account ID> or use a network profile with programs.ata"
                        )
                    })?;
                    let ta = from_holding.ok_or_else(|| anyhow!("wLEZ holding account missing"))?;
                    self.move_ata_to_token_account(
                        ata_prog,
                        token_program,
                        owner,
                        definition,
                        ta,
                        amount,
                        fee_payer,
                    )
                    .await?;
                }
                UnwrapStep::Unwrap { amount } => {
                    let holding =
                        from_holding.ok_or_else(|| anyhow!("wLEZ holding account missing"))?;
                    wlez_core::validate_unwrap(wlez_program, &settings, holding, to, amount)
                        .map_err(|e| anyhow!("{e}"))?;
                    let mentions = unwrap_mentions(wlez_program, token_program, holding, to);
                    let programs = if crate::prover::can_run() {
                        vec![
                            (
                                wlez_program,
                                self.program_at(
                                    wlez_program,
                                    "NAMES_WLEZ_PROGRAM_ELF",
                                    "lez-wlez",
                                    "the wLEZ program",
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
                    let message = unwrap_message(holding, to, amount);
                    println!(
                        "unwrapping {amount} {symbol} from Public/{holding} into {amount} LEZ at Public/{to}"
                    );
                    let (hash, block) = self
                        .submit_public_program_call_with_spent(
                            mentions,
                            message,
                            programs,
                            fee_payer,
                            0,
                            UNCHECKED_WRAP_CYCLES,
                        )
                        .await?;
                    unwrap_tx = Some((hash, block));
                }
            }
        }

        let (hash, block) = unwrap_tx.ok_or_else(|| anyhow!("unwrap plan did not submit"))?;
        let holding = from_holding.expect("holding set");

        if args.json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "action": "unwrap",
                    "symbol": symbol,
                    "wlez_program": wlez_program.to_string(),
                    "definition": pdas.definition.to_string(),
                    "from_account": format!("Public/{holding}"),
                    "to": format!("Public/{to}"),
                    "amount": args.amount.to_string(),
                    "amount_out": args.amount.to_string(),
                    "steps": steps.len(),
                })
            );
        } else {
            println!(
                "unwrapped {} {symbol} into {} LEZ at Public/{to}",
                args.amount, args.amount
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;
    use lee_core::account::Actor;

    const PROGRAM: AccountId = AccountId::new([0x11; 32]);
    const TOKEN_PROGRAM: AccountId = AccountId::new([0x33; 32]);
    const ALICE: AccountId = AccountId::new([0x44; 32]);
    const BOB: AccountId = AccountId::new([0x55; 32]);

    #[test]
    fn wrap_and_unwrap_instruction_bytes_match_fixed_vectors() {
        let wrap = wrap_message(ALICE, BOB, 5);
        assert_eq!(wrap.len(), 81);
        assert_eq!(
            hex::encode(&wrap),
            "014444444444444444444444444444444444444444444444444444444444444444555555555555555555555555555555555555555555555555555555555555555505000000000000000000000000000000"
        );
        assert_eq!(
            borsh::from_slice::<wlez_core::Instruction>(&wrap).unwrap(),
            wlez_core::Instruction::Wrap {
                from: ALICE,
                to_holding: BOB,
                amount: 5,
            }
        );

        let unwrap = unwrap_message(ALICE, BOB, 5);
        assert_eq!(unwrap.len(), 81);
        assert_eq!(
            hex::encode(&unwrap),
            "024444444444444444444444444444444444444444444444444444444444444444555555555555555555555555555555555555555555555555555555555555555505000000000000000000000000000000"
        );
        assert_eq!(
            borsh::from_slice::<wlez_core::Instruction>(&unwrap).unwrap(),
            wlez_core::Instruction::Unwrap {
                from_holding: ALICE,
                to: BOB,
                amount: 5,
            }
        );
    }

    #[test]
    fn pdas_match_fixed_vectors_and_profile_definition_is_checked() {
        let pdas = check_wrapped_definition(PROGRAM, None).unwrap();
        assert_eq!(
            hex::encode(pdas.settings.value()),
            "b7627f2e0b5a09eb2274c7754dfe55c76d6949f8373cb348adb1fbaeb41a9f4f"
        );
        assert_eq!(
            hex::encode(pdas.vault.value()),
            "b128c05337c79f3f08c22a95767c5df84ac113711fa5c08bfd5545e10435f49b"
        );
        assert_eq!(
            hex::encode(pdas.definition.value()),
            "e817fa671800265c4f16143012ac1d4acd4a6be0ca68b00d1897cf2a5a6bc906"
        );
        assert_eq!(
            hex::encode(pdas.burn_holding.value()),
            "8ab5178f34ddfd75473eb6d70ea9feca42f4012c76b6e682ca87680bc1d7fed0"
        );
        assert_eq!(
            check_wrapped_definition(PROGRAM, Some(pdas.definition)).unwrap(),
            pdas
        );
        assert!(
            check_wrapped_definition(PROGRAM, Some(ALICE))
                .unwrap_err()
                .to_string()
                .contains("does not match")
        );
    }

    #[test]
    fn wrap_and_unwrap_mentions_match_wlez_core_actors_and_signers() {
        let existing = wrap_mentions(PROGRAM, TOKEN_PROGRAM, ALICE, BOB, false);
        let existing_actors: Vec<Actor> = existing.iter().map(AccountMention::actor).collect();
        assert_eq!(
            existing_actors,
            wlez_core::wrap_actors(PROGRAM, TOKEN_PROGRAM, ALICE, BOB)
        );
        let existing_signers: Vec<AccountId> = existing
            .iter()
            .filter(|m| m.authorizes && matches!(m.identity, AccountIdentity::Public(_)))
            .map(|m| m.identity.account_id())
            .collect();
        assert_eq!(existing_signers, vec![ALICE]);

        let first_wrap = wrap_mentions(PROGRAM, TOKEN_PROGRAM, ALICE, BOB, true);
        let first_actors: Vec<Actor> = first_wrap.iter().map(AccountMention::actor).collect();
        assert_eq!(
            first_actors,
            wlez_core::wrap_actors(PROGRAM, TOKEN_PROGRAM, ALICE, BOB)
        );
        let first_signers: Vec<AccountId> = first_wrap
            .iter()
            .filter(|m| m.authorizes && matches!(m.identity, AccountIdentity::Public(_)))
            .map(|m| m.identity.account_id())
            .collect();
        assert_eq!(first_signers, vec![ALICE, BOB]);

        let unwrap = unwrap_mentions(PROGRAM, TOKEN_PROGRAM, BOB, ALICE);
        let unwrap_actors: Vec<Actor> = unwrap.iter().map(AccountMention::actor).collect();
        assert_eq!(
            unwrap_actors,
            wlez_core::unwrap_actors(PROGRAM, TOKEN_PROGRAM, BOB, ALICE)
        );
        let unwrap_signers: Vec<AccountId> = unwrap
            .iter()
            .filter(|m| m.authorizes && matches!(m.identity, AccountIdentity::Public(_)))
            .map(|m| m.identity.account_id())
            .collect();
        assert_eq!(unwrap_signers, vec![BOB]);
    }

    #[test]
    fn unwrap_plan_handles_direct_and_ata_topup() {
        let def = wlez_core::definition_address(&PROGRAM);
        assert_eq!(
            plan_unwrap(def, 5, true, 10, 0).unwrap(),
            vec![UnwrapStep::Unwrap { amount: 5 }]
        );
        assert_eq!(
            plan_unwrap(def, 5, true, 2, 10).unwrap(),
            vec![
                UnwrapStep::MoveAtaToHolding {
                    definition: def,
                    amount: 3,
                },
                UnwrapStep::Unwrap { amount: 5 },
            ]
        );
        assert_eq!(
            plan_unwrap(def, 5, false, 0, 5).unwrap(),
            vec![
                UnwrapStep::InitializeHolding { definition: def },
                UnwrapStep::MoveAtaToHolding {
                    definition: def,
                    amount: 5,
                },
                UnwrapStep::Unwrap { amount: 5 },
            ]
        );
        assert!(plan_unwrap(def, 5, true, 2, 2).is_err());
        assert!(plan_unwrap(def, 0, true, 10, 0).is_err());
    }

    #[test]
    fn cli_parses_wrap_and_unwrap_with_dry_run() {
        let to = BOB.to_string();
        let wrap = crate::Cli::try_parse_from([
            "names",
            "wrap",
            "--amount",
            "5",
            "--to-account",
            &to,
            "--dry-run",
            "--json",
        ])
        .expect("wrap parses");
        assert!(matches!(
            wrap.command,
            crate::Command::Wrap(WrapArgs {
                amount: 5,
                to_account: Some(id),
                dry_run: true,
                json: true,
                ..
            }) if id == BOB
        ));

        let unwrap = crate::Cli::try_parse_from([
            "names",
            "unwrap",
            "--amount",
            "1,000",
            "--to",
            &to,
            "--dry-run",
        ])
        .expect("unwrap parses");
        assert!(matches!(
            unwrap.command,
            crate::Command::Unwrap(UnwrapArgs {
                amount: 1_000,
                to: Some(id),
                dry_run: true,
                json: false,
                ..
            }) if id == BOB
        ));

        // Zero amount refused by parse_amount.
        assert!(crate::Cli::try_parse_from(["names", "wrap", "--amount", "0"]).is_err());
        assert!(crate::Cli::try_parse_from(["names", "unwrap", "--amount", "0"]).is_err());
    }
}
