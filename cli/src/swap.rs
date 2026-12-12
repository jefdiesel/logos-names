//! AMM swaps on Logos's official LEZ v0.4.1 AMM (`amm_core`, `twap_oracle_core`, `ata_core`).
//!
//! - `names swap quote --from <def> --to <def> --amount <base units>`: reads the AMM config and
//!   pool PDA, computes expected output, execution/spot price, fee, and price impact using
//!   `amm_core`'s own constant-product math (`swap_exact_in_amounts`, `protocol_fee_amount`,
//!   `price_impact_bps`).
//! - `names swap --from <def> --to <def> --amount <base units> [--slippage-bps 100]`: builds and
//!   executes an automatic multi-step plan (ATA -> input token account when the token account is
//!   short, output token account initialization when missing, then `SwapExactInput` rooted at
//!   `pool@amm`). Every multi-step plan prints its steps before sending and stops at the first
//!   failure.

use anyhow::{Context as _, Result, anyhow, bail};
use clap::{Args, Subcommand};
use common::HashType;
use lee_core::account::AccountId;
use wallet::{AccountIdentity, AccountMention};

use crate::{
    Client, parse_account,
    tokens::{derive_ata, parse_amount, token_account_label},
};

/// Default slippage tolerance for `names swap` (100 bps = 1.00%).
pub const DEFAULT_SLIPPAGE_BPS: u16 = 100;

/// Swap deadline window from current chain time (10 minutes, in milliseconds).
pub const SWAP_DEADLINE_MS: u64 = 10 * 60 * 1_000;

/// Fallback cycle estimate for `SwapExactInput` (AMM + token transfers + TWAP oracle + clock)
/// on bare builds without r0vm.
pub const UNCHECKED_SWAP_CYCLES: u64 = 600_000;

/// Network programs required for AMM quotes and swaps.
#[derive(Debug, Clone, Default)]
pub struct SwapEnv {
    pub amm_program: Option<AccountId>,
    pub amm_config: Option<AccountId>,
    pub ata_program: Option<AccountId>,
    /// Tokens whose scale the network profile lists, to show whole amounts.
    pub amounts: crate::amounts::Amounts,
}

#[derive(Debug, Clone, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct SwapArgs {
    #[command(subcommand)]
    pub action: Option<SwapAction>,

    /// Input token definition account ID.
    #[arg(long, value_parser = parse_account)]
    pub from: Option<AccountId>,

    /// Output token definition account ID.
    #[arg(long, value_parser = parse_account)]
    pub to: Option<AccountId>,

    /// Input amount in base units: whole digits, the smallest unit (with 18 decimals, 1 token is 1000000000000000000). The output shows whole tokens beside it for tokens the network profile lists.
    #[arg(long, value_parser = parse_amount)]
    pub amount: Option<u128>,

    /// Maximum slippage tolerance in basis points (default: 100 = 1.00%).
    #[arg(long)]
    pub slippage_bps: Option<u16>,

    /// Public account that pays transaction fees (defaults to this wallet's setup public account).
    #[arg(long, value_parser = parse_account)]
    pub payer: Option<AccountId>,

    /// The wallet's public account holding the input token (defaults to the token account this
    /// wallet keeps for it). Names 0.22: the Names app passes the account its Assets row shows.
    #[arg(long, value_parser = parse_account)]
    pub input_account: Option<AccountId>,

    /// The wallet's public account that receives the output token (defaults to the token account
    /// this wallet keeps for it, made when missing). Set up first when it holds no token yet.
    #[arg(long, value_parser = parse_account)]
    pub output_account: Option<AccountId>,

    /// The least output, in base units, the person agreed to (from a quote they saw). The swap
    /// signs exactly this minimum and stops before sending anything if a fresh quote is lower.
    #[arg(long, value_parser = parse_amount)]
    pub min_out: Option<u128>,

    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

/// Which accounts a swap uses and the minimum the person agreed to (`--input-account`,
/// `--output-account`, `--min-out`); each None keeps the default.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SwapChoices {
    pub input_account: Option<AccountId>,
    pub output_account: Option<AccountId>,
    pub min_out: Option<u128>,
}

/// The minimum a swap signs: the one the person agreed to (`agreed`), refused when the fresh
/// quote (`expected`) is already below it; otherwise the slippage minimum (`by_slippage`).
pub(crate) fn agreed_min_out(agreed: Option<u128>, expected: u128, by_slippage: u128, show: impl Fn(u128) -> String) -> Result<u128> {
    match agreed {
        None => Ok(by_slippage),
        Some(0) => bail!("--min-out must be more than 0"),
        Some(min) if expected < min => bail!(
            "the price moved: the swap now gives about {}, less than the {} you agreed to; nothing was sent, get a new quote",
            show(expected),
            show(min)
        ),
        Some(min) => Ok(min),
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum SwapAction {
    /// Quote an exact-input swap from live AMM config and pool reserves without sending anything.
    Quote {
        /// Input token definition account ID.
        #[arg(long, value_parser = parse_account)]
        from: AccountId,
        /// Output token definition account ID.
        #[arg(long, value_parser = parse_account)]
        to: AccountId,
        /// Input amount in base units: whole digits, the smallest unit (with 18 decimals, 1 token is 1000000000000000000). The output shows whole tokens beside it for tokens the network profile lists.
        #[arg(long, value_parser = parse_amount)]
        amount: u128,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

/// Pure quote result computed from an AMM pool's reserves and fee parameters using `amm_core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwapQuote {
    pub pool_id: AccountId,
    pub config_id: AccountId,
    pub token_in: AccountId,
    pub token_out: AccountId,
    pub amount_in: u128,
    pub effective_amount_in: u128,
    pub amount_out: u128,
    pub fee: u128,
    pub protocol_fee: u128,
    pub swap_fee_bps: u128,
    pub protocol_fee_bps: u128,
    pub price_impact_bps: u32,
    pub reserve_in: u128,
    pub reserve_out: u128,
}

/// Computes an exact-input swap quote from `pool` using `amm_core`'s own constant-product math
/// (`swap_exact_in_amounts`, `protocol_fee_amount`, `price_impact_bps`).
pub(crate) fn compute_quote(
    pool_id: AccountId,
    pool: &amm_core::PoolDefinition,
    token_in: AccountId,
    token_out: AccountId,
    amount_in: u128,
) -> Result<SwapQuote> {
    if token_in == token_out {
        bail!("cannot swap a token with itself");
    }
    if amount_in == 0 {
        bail!("the swap amount must be more than 0");
    }
    let (reserve_in, reserve_out) =
        if token_in == pool.definition_token_a_id && token_out == pool.definition_token_b_id {
            (pool.reserve_a, pool.reserve_b)
        } else if token_in == pool.definition_token_b_id && token_out == pool.definition_token_a_id {
            (pool.reserve_b, pool.reserve_a)
        } else {
            bail!("pool {pool_id} does not hold the token pair {token_in} / {token_out}");
        };
    if reserve_in == 0 || reserve_out == 0 {
        bail!("pool {pool_id} has zero liquidity");
    }
    let (effective_amount_in, amount_out) =
        amm_core::swap_exact_in_amounts(amount_in, reserve_in, reserve_out, pool.swap_fee_bps);
    if effective_amount_in == 0 || amount_out == 0 {
        bail!(
            "input amount {amount_in} is too small to produce any output after the {} bps swap fee",
            pool.swap_fee_bps
        );
    }
    let fee = amount_in.saturating_sub(effective_amount_in);
    let protocol_fee = amm_core::protocol_fee_amount(fee, pool.protocol_fee_bps);
    let price_impact_bps =
        amm_core::price_impact_bps(amount_in, amount_out, reserve_in, reserve_out);
    Ok(SwapQuote {
        pool_id,
        config_id: pool.config_id,
        token_in,
        token_out,
        amount_in,
        effective_amount_in,
        amount_out,
        fee,
        protocol_fee,
        swap_fee_bps: pool.swap_fee_bps,
        protocol_fee_bps: pool.protocol_fee_bps,
        price_impact_bps,
        reserve_in,
        reserve_out,
    })
}

/// Applies `slippage_bps` to `amount_out` using `amm_core::mul_div_floor` (U256 intermediate).
/// Always returns at least `1` when `amount_out > 0`.
pub(crate) fn min_amount_out_for_slippage(amount_out: u128, slippage_bps: u16) -> Result<u128> {
    if amount_out == 0 {
        bail!("cannot compute minimum output for a zero quote");
    }
    let denom = amm_core::FEE_BPS_DENOMINATOR;
    let bps = u128::from(slippage_bps);
    if bps >= denom {
        bail!("slippage must be below {denom} bps (100%)");
    }
    let floored = amm_core::mul_div_floor(amount_out, denom - bps, denom);
    Ok(floored.max(1))
}

/// Borsh bytes of `amm_core::Message::SwapExactInput`.
pub(crate) fn swap_exact_input_message(
    token_in: AccountId,
    user_input_holding: AccountId,
    user_output_holding: AccountId,
    swap_amount_in: u128,
    min_amount_out: u128,
    deadline: u64,
) -> Vec<u8> {
    borsh::to_vec(&amm_core::Message::SwapExactInput {
        token_in,
        user_input_holding,
        user_output_holding,
        swap_amount_in,
        min_amount_out,
        deadline,
    })
    .expect("SwapExactInput serializes")
}

/// Declared actors for `SwapExactInput` matching the runbook's swap step:
/// root `pool@amm`, `config@amm`, `vault_a@token`, `vault_b@token`,
/// `user_input_holding@token` (signs), `user_output_holding@token`,
/// `current_tick@twap_oracle`, `clock`, and `protocol_fee_holding(config, token_in)@token`.
pub(crate) fn swap_exact_input_mentions(
    amm_program: AccountId,
    pool_id: AccountId,
    pool: &amm_core::PoolDefinition,
    token_in: AccountId,
    user_input_holding: AccountId,
    user_output_holding: AccountId,
) -> Vec<AccountMention> {
    let pool_seed = amm_core::compute_pool_pda_seed(
        pool.config_id,
        pool.definition_token_a_id,
        pool.definition_token_b_id,
    );
    let vault_a_seed = amm_core::compute_vault_pda_seed(pool_id, pool.definition_token_a_id);
    let vault_b_seed = amm_core::compute_vault_pda_seed(pool_id, pool.definition_token_b_id);
    let current_tick_seed = twap_oracle_core::compute_current_tick_account_pda_seed(pool_id);
    let protocol_fee_seed = amm_core::compute_protocol_fee_pda_seed(pool.config_id, token_in);
    let clock = clock_core::clock_actor();

    vec![
        AccountIdentity::PublicPda {
            program: amm_program,
            seed: pool_seed,
        }
        .select_program_actor_state(amm_program),
        AccountIdentity::PublicNoSign(pool.config_id).select_program_actor_state(amm_program),
        AccountIdentity::PublicPda {
            program: amm_program,
            seed: vault_a_seed,
        }
        .select_program_actor_state(pool.token_program_id),
        AccountIdentity::PublicPda {
            program: amm_program,
            seed: vault_b_seed,
        }
        .select_program_actor_state(pool.token_program_id),
        AccountIdentity::Public(user_input_holding)
            .select_program_actor_state(pool.token_program_id),
        AccountIdentity::PublicNoSign(user_output_holding)
            .select_program_actor_state(pool.token_program_id),
        AccountIdentity::PublicPda {
            program: amm_program,
            seed: current_tick_seed,
        }
        .select_program_actor_state(pool.twap_oracle_program_id),
        AccountIdentity::PublicNoSign(clock.account_id)
            .select_program_actor_state(clock.program_account_id),
        AccountIdentity::PublicPda {
            program: amm_program,
            seed: protocol_fee_seed,
        }
        .select_program_actor_state(pool.token_program_id),
    ]
}

/// One transaction step in a swap plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SwapStep {
    /// Initialize this wallet's input token account holding (`initialize-holding`, account signs).
    InitializeInputTokenAccount { definition: AccountId },
    /// Move `amount` from this wallet's ATA into its input token account (`ata_core::Message::Transfer`).
    MoveAtaToTokenAccount { definition: AccountId, amount: u128 },
    /// Initialize this wallet's output token account holding (`initialize-holding`, account signs).
    InitializeOutputTokenAccount { definition: AccountId },
    /// Execute `amm_core::Message::SwapExactInput` at `pool@amm`.
    Swap {
        token_in: AccountId,
        amount_in: u128,
        expected_out: u128,
        min_amount_out: u128,
        deadline: u64,
    },
}

/// Plans an exact-input swap:
/// - If the input token account is short and the wallet's ATA covers the shortfall, moves the
///   shortfall ATA -> input token account first (initializing the input token account if missing).
/// - If the output token account is not yet initialized, initializes it before the swap.
/// - Finally runs `SwapExactInput`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_swap(
    token_in: AccountId,
    token_out: AccountId,
    amount_in: u128,
    expected_out: u128,
    min_amount_out: u128,
    deadline: u64,
    input_ta_initialized: bool,
    input_ta_balance: u128,
    ata_balance: u128,
    output_ta_initialized: bool,
) -> Result<Vec<SwapStep>> {
    if token_in == token_out {
        bail!("cannot swap a token with itself");
    }
    if amount_in == 0 {
        bail!("the swap amount must be more than 0");
    }
    let total = input_ta_balance.saturating_add(ata_balance);
    if total < amount_in {
        bail!(
            "insufficient balance: token account holds {input_ta_balance}, ATA holds {ata_balance}, need {amount_in}"
        );
    }
    let mut steps = Vec::new();
    let shortfall = amount_in.saturating_sub(input_ta_balance);
    if shortfall > 0 {
        if !input_ta_initialized {
            steps.push(SwapStep::InitializeInputTokenAccount {
                definition: token_in,
            });
        }
        steps.push(SwapStep::MoveAtaToTokenAccount {
            definition: token_in,
            amount: shortfall,
        });
    }
    if !output_ta_initialized {
        steps.push(SwapStep::InitializeOutputTokenAccount {
            definition: token_out,
        });
    }
    steps.push(SwapStep::Swap {
        token_in,
        amount_in,
        expected_out,
        min_amount_out,
        deadline,
    });
    Ok(steps)
}

/// Plain error when `amm_core::compute_pool_pda` has no initialized pool account on chain.
pub(crate) fn no_pool_message(from_label: &str, to_label: &str) -> String {
    format!("There's no pool for {from_label} and {to_label} yet.")
}

fn format_bps_pct(bps: u32) -> String {
    format!("{}.{:02}%", bps / 100, bps % 100)
}

fn format_ratio(num: u128, den: u128) -> String {
    if den == 0 || num == 0 {
        return "0".to_owned();
    }
    let v = (num as f64) / (den as f64);
    if !v.is_finite() {
        return "0".to_owned();
    }
    if v < 1e-8 {
        return format!("{v:.6e}");
    }
    let s = format!("{v:.8}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_owned()
}

fn describe_swap_step(
    step: &SwapStep,
    from_name: &str,
    to_name: &str,
    show_in: &dyn Fn(u128) -> String,
    show_out: &dyn Fn(u128) -> String,
    own_ata: Option<AccountId>,
    input_ta: Option<AccountId>,
) -> String {
    match step {
        SwapStep::InitializeInputTokenAccount { definition } => format!(
            "initialize input token account ({}) for {from_name}",
            token_account_label(*definition)
        ),
        SwapStep::MoveAtaToTokenAccount { amount, .. } => {
            let ata_text = own_ata.map_or_else(|| "ATA".to_owned(), |id| format!("ATA ({id})"));
            match input_ta {
                Some(ta) => format!(
                    "move {} from {ata_text} to token account (Public/{ta})",
                    show_in(*amount)
                ),
                None => format!(
                    "move {} from {ata_text} to new token account",
                    show_in(*amount)
                ),
            }
        }
        SwapStep::InitializeOutputTokenAccount { definition } => format!(
            "initialize output token account ({}) for {to_name}",
            token_account_label(*definition)
        ),
        SwapStep::Swap {
            amount_in,
            expected_out,
            min_amount_out,
            deadline,
            ..
        } => format!(
            "swap {} for ~{} (min {}, deadline {})",
            show_in(*amount_in),
            show_out(*expected_out),
            show_out(*min_amount_out),
            crate::readable(*deadline)
        ),
    }
}

impl Client {
    pub async fn swap(&mut self, env: &SwapEnv, args: SwapArgs) -> Result<()> {
        let amm_program = env.amm_program.ok_or_else(|| {
            anyhow!(
                "no AMM program configured: pass --amm-program <account ID> or use a network profile with programs.amm"
            )
        })?;
        let amm_config = env.amm_config.ok_or_else(|| {
            anyhow!(
                "no AMM config configured: pass --amm-config <account ID> or use a network profile with programs.amm_config"
            )
        })?;
        match args.action {
            Some(SwapAction::Quote {
                from,
                to,
                amount,
                json,
            }) => {
                self.swap_quote(amm_program, amm_config, from, to, amount, json, &env.amounts)
                    .await
            }
            None => {
                let from = args.from.ok_or_else(|| {
                    anyhow!(
                        "missing --from <definition> (run `names swap --from <def> --to <def> --amount <n>` or `names swap quote ...`)"
                    )
                })?;
                let to = args.to.ok_or_else(|| {
                    anyhow!("missing --to <definition>")
                })?;
                let amount = args.amount.ok_or_else(|| {
                    anyhow!("missing --amount <base units>")
                })?;
                let slippage_bps = args.slippage_bps.unwrap_or(DEFAULT_SLIPPAGE_BPS);
                self.swap_execute(
                    amm_program,
                    amm_config,
                    env.ata_program,
                    from,
                    to,
                    amount,
                    slippage_bps,
                    args.payer,
                    SwapChoices {
                        input_account: args.input_account,
                        output_account: args.output_account,
                        min_out: args.min_out,
                    },
                    args.json,
                    &env.amounts,
                )
                .await
            }
        }
    }

    async fn read_amm_config(
        &self,
        amm_program: AccountId,
        amm_config: AccountId,
    ) -> Result<amm_core::AmmConfig> {
        let state = self.actor_state_of(amm_config, amm_program).await?;
        if state.is_empty() {
            bail!("AMM config {amm_config} is not initialized under program {amm_program}");
        }
        match borsh::from_slice::<amm_core::AmmState>(&state)
            .context("AMM config actor state did not decode")?
        {
            amm_core::AmmState::Config(config) => Ok(config),
            _ => bail!("{amm_config} is not an AMM config under program {amm_program}"),
        }
    }

    async fn token_label_for(
        &self,
        token_program: AccountId,
        definition: AccountId,
        amounts: &crate::amounts::Amounts,
    ) -> String {
        if let Some(known) = amounts.known(definition) {
            return known.symbol.clone();
        }
        self.official_token_name(token_program, definition)
            .await
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| definition.to_string())
    }

    async fn read_amm_pool(
        &self,
        amm_program: AccountId,
        amm_config: AccountId,
        token_program: AccountId,
        from: AccountId,
        to: AccountId,
        amounts: &crate::amounts::Amounts,
    ) -> Result<(AccountId, amm_core::PoolDefinition)> {
        if from == to {
            bail!("cannot swap a token with itself");
        }
        let pool_id = amm_core::compute_pool_pda(amm_program, amm_config, from, to);
        let state = self.actor_state_of(pool_id, amm_program).await?;
        if state.is_empty() {
            let from_label = self.token_label_for(token_program, from, amounts).await;
            let to_label = self.token_label_for(token_program, to, amounts).await;
            bail!("{}", no_pool_message(&from_label, &to_label));
        }
        match borsh::from_slice::<amm_core::AmmState>(&state)
            .context("AMM pool actor state did not decode")?
        {
            amm_core::AmmState::Pool(pool) => {
                if pool.config_id != amm_config {
                    bail!(
                        "pool {pool_id} belongs to config {}, not {amm_config}",
                        pool.config_id
                    );
                }
                Ok((pool_id, *pool))
            }
            _ => bail!("{pool_id} is not an idle AMM pool under program {amm_program}"),
        }
    }

    async fn official_token_name(
        &self,
        token_program: AccountId,
        definition: AccountId,
    ) -> Option<String> {
        let state = self.actor_state_of(definition, token_program).await.ok()?;
        if state.is_empty() {
            return None;
        }
        match borsh::from_slice::<official_token_core::TokenState>(&state).ok()? {
            official_token_core::TokenState::Definition(def) => Some(def.name),
            official_token_core::TokenState::Holding(_) => None,
        }
    }

    async fn swap_quote(
        &self,
        amm_program: AccountId,
        amm_config: AccountId,
        from: AccountId,
        to: AccountId,
        amount_in: u128,
        json: bool,
        amounts: &crate::amounts::Amounts,
    ) -> Result<()> {
        let config = self.read_amm_config(amm_program, amm_config).await?;
        let (pool_id, pool) = self
            .read_amm_pool(amm_program, amm_config, config.token_program_id, from, to, amounts)
            .await?;
        let quote = compute_quote(pool_id, &pool, from, to, amount_in)?;
        let from_name = self
            .official_token_name(config.token_program_id, from)
            .await;
        let to_name = self
            .official_token_name(config.token_program_id, to)
            .await;
        let exec_price = format_ratio(quote.amount_out, quote.amount_in);
        let spot_price = format_ratio(quote.reserve_out, quote.reserve_in);

        if json {
            println!(
                "{}",
                serde_json::json!({
                    "pool": quote.pool_id.to_string(),
                    "config": quote.config_id.to_string(),
                    "amm_program": amm_program.to_string(),
                    "token_program": config.token_program_id.to_string(),
                    "token_in": quote.token_in.to_string(),
                    "token_in_name": from_name,
                    "token_out": quote.token_out.to_string(),
                    "token_out_name": to_name,
                    "amount_in": quote.amount_in.to_string(),
                    "effective_amount_in": quote.effective_amount_in.to_string(),
                    "amount_out": quote.amount_out.to_string(),
                    "price": exec_price,
                    "spot_price": spot_price,
                    "fee": quote.fee.to_string(),
                    "protocol_fee": quote.protocol_fee.to_string(),
                    "swap_fee_bps": quote.swap_fee_bps.to_string(),
                    "protocol_fee_bps": quote.protocol_fee_bps.to_string(),
                    "price_impact_bps": quote.price_impact_bps,
                    "reserve_in": quote.reserve_in.to_string(),
                    "reserve_out": quote.reserve_out.to_string(),
                    "token_in_scale": amounts.json_scale(from),
                    "token_out_scale": amounts.json_scale(to),
                })
            );
            return Ok(());
        }

        let from_label = from_name.as_deref().unwrap_or("token_in");
        let to_label = to_name.as_deref().unwrap_or("token_out");
        println!("pool          {}", quote.pool_id);
        println!("pair          {from_label} ({from}) -> {to_label} ({to})");
        println!("amount in     {}", amounts.show(from, quote.amount_in, from_label));
        println!("amount out    {}", amounts.show(to, quote.amount_out, to_label));
        println!("price         {exec_price} {to_label} per {from_label} (spot {spot_price})");
        println!(
            "fee           {} ({} bps; protocol fee {} ({} bps of fee))",
            amounts.show(from, quote.fee, from_label),
            quote.swap_fee_bps,
            amounts.show(from, quote.protocol_fee, from_label),
            quote.protocol_fee_bps
        );
        println!(
            "price impact  {} ({} bps)",
            format_bps_pct(quote.price_impact_bps),
            quote.price_impact_bps
        );
        println!(
            "reserves      {} / {}",
            amounts.show(from, quote.reserve_in, from_label),
            amounts.show(to, quote.reserve_out, to_label)
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn swap_execute(
        &mut self,
        amm_program: AccountId,
        amm_config: AccountId,
        ata_program: Option<AccountId>,
        from: AccountId,
        to: AccountId,
        amount_in: u128,
        slippage_bps: u16,
        payer: Option<AccountId>,
        choices: SwapChoices,
        json: bool,
        amounts: &crate::amounts::Amounts,
    ) -> Result<()> {
        for id in [choices.input_account, choices.output_account].into_iter().flatten() {
            if self.wallet.get_account_initial_key(id).is_none() {
                bail!("Public/{id} isn't an account of this wallet");
            }
        }
        if choices.input_account.is_some() && choices.input_account == choices.output_account {
            bail!("the input and output accounts must differ: an account holds only one token");
        }
        let config = self.read_amm_config(amm_program, amm_config).await?;
        let (pool_id, pool) = self
            .read_amm_pool(amm_program, amm_config, config.token_program_id, from, to, amounts)
            .await?;
        let token_program = pool.token_program_id;
        if config.token_program_id != token_program {
            bail!(
                "pool {pool_id} token program ({token_program}) differs from config ({})",
                config.token_program_id
            );
        }
        let quote = compute_quote(pool_id, &pool, from, to, amount_in)?;
        let min_amount_out = agreed_min_out(
            choices.min_out,
            quote.amount_out,
            min_amount_out_for_slippage(quote.amount_out, slippage_bps)?,
            |amount| amounts.show(to, amount, &to.to_string()),
        )?;
        let deadline = self.now().await.saturating_add(SWAP_DEADLINE_MS);

        let owner = self.default_public_account()?;
        let fee_payer = payer.unwrap_or(owner);

        let existing_in_ta = choices.input_account.or_else(|| self.find_token_account(from));
        let (in_ta_initialized, in_ta_balance) = match existing_in_ta {
            Some(ta) => match self.official_holding_state(token_program, ta).await? {
                Some(h) if h.definition_id == from => (true, h.balance),
                Some(h) => bail!(
                    "token account Public/{ta} holds another token ({})",
                    h.definition_id
                ),
                None => (false, 0),
            },
            None => (false, 0),
        };
        let (own_ata, ata_balance) = match ata_program {
            Some(ata_prog) => {
                let (ata_id, _) = derive_ata(ata_prog, token_program, owner, from);
                let bal = match self.official_holding_state(token_program, ata_id).await? {
                    Some(h) if h.definition_id == from => h.balance,
                    _ => 0,
                };
                (Some(ata_id), bal)
            }
            None => (None, 0),
        };

        let existing_out_ta = choices.output_account.or_else(|| self.find_token_account(to));
        let out_ta_initialized = match existing_out_ta {
            Some(ta) => match self.official_holding_state(token_program, ta).await? {
                Some(h) if h.definition_id == to => true,
                Some(h) => bail!(
                    "output token account Public/{ta} holds another token ({})",
                    h.definition_id
                ),
                None => false,
            },
            None => false,
        };

        let steps = plan_swap(
            from,
            to,
            amount_in,
            quote.amount_out,
            min_amount_out,
            deadline,
            in_ta_initialized,
            in_ta_balance,
            ata_balance,
            out_ta_initialized,
        )?;

        let from_name = self
            .official_token_name(token_program, from)
            .await
            .unwrap_or_else(|| from.to_string());
        let to_name = self
            .official_token_name(token_program, to)
            .await
            .unwrap_or_else(|| to.to_string());
        let show_in = |amount: u128| amounts.show(from, amount, &from_name);
        let show_out = |amount: u128| amounts.show(to, amount, &to_name);

        if steps.len() > 1 {
            println!(
                "plan ({} steps) to swap {} for ~{} (min {}, slippage {}):",
                steps.len(),
                show_in(amount_in),
                show_out(quote.amount_out),
                show_out(min_amount_out),
                format_bps_pct(u32::from(slippage_bps))
            );
            for (idx, step) in steps.iter().enumerate() {
                println!(
                    "  {}. {}",
                    idx + 1,
                    describe_swap_step(step, &from_name, &to_name, &show_in, &show_out, own_ata, existing_in_ta)
                );
            }
        } else {
            println!(
                "swapping {} for ~{} (min {}, slippage {})",
                show_in(amount_in),
                show_out(quote.amount_out),
                show_out(min_amount_out),
                format_bps_pct(u32::from(slippage_bps))
            );
        }

        let mut input_ta = existing_in_ta;
        let mut output_ta = existing_out_ta;
        let mut swap_tx: Option<(HashType, u64)> = None;

        for (idx, step) in steps.iter().enumerate() {
            if steps.len() > 1 {
                println!(
                    "step {}/{}: {}",
                    idx + 1,
                    steps.len(),
                    describe_swap_step(step, &from_name, &to_name, &show_in, &show_out, own_ata, input_ta)
                );
            }
            match *step {
                SwapStep::InitializeInputTokenAccount { definition } => {
                    let ta = match choices.input_account {
                        Some(ta) => {
                            self.initialize_official_holding(token_program, ta, definition, fee_payer)
                                .await?;
                            ta
                        }
                        None => self.ensure_token_account(token_program, definition, fee_payer).await?.0,
                    };
                    input_ta = Some(ta);
                }
                SwapStep::MoveAtaToTokenAccount { definition, amount } => {
                    let ata_prog = ata_program.ok_or_else(|| {
                        anyhow!(
                            "no ATA program configured: pass --ata-program <account ID> or use a network profile with programs.ata"
                        )
                    })?;
                    let ta = input_ta.ok_or_else(|| anyhow!("input token account missing"))?;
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
                SwapStep::InitializeOutputTokenAccount { definition } => {
                    let ta = match choices.output_account {
                        Some(ta) => {
                            self.initialize_official_holding(token_program, ta, definition, fee_payer)
                                .await?;
                            ta
                        }
                        None => self.ensure_token_account(token_program, definition, fee_payer).await?.0,
                    };
                    output_ta = Some(ta);
                }
                SwapStep::Swap {
                    token_in,
                    amount_in,
                    min_amount_out,
                    deadline,
                    ..
                } => {
                    let in_holding =
                        input_ta.ok_or_else(|| anyhow!("input token account missing"))?;
                    let out_holding =
                        output_ta.ok_or_else(|| anyhow!("output token account missing"))?;
                    let mentions = swap_exact_input_mentions(
                        amm_program,
                        pool_id,
                        &pool,
                        token_in,
                        in_holding,
                        out_holding,
                    );
                    let clock = clock_core::clock_actor();
                    let programs = if crate::prover::can_run() {
                        vec![
                            (
                                amm_program,
                                self.program_at(
                                    amm_program,
                                    "NAMES_AMM_PROGRAM_ELF",
                                    "lez-amm",
                                    "the AMM program",
                                )
                                .await?,
                            ),
                            (
                                pool.token_program_id,
                                self.program_at(
                                    pool.token_program_id,
                                    "NAMES_TOKEN_PROGRAM_ELF",
                                    "names-token",
                                    "the token program",
                                )
                                .await?,
                            ),
                            (
                                pool.twap_oracle_program_id,
                                self.program_at(
                                    pool.twap_oracle_program_id,
                                    "NAMES_TWAP_ORACLE_PROGRAM_ELF",
                                    "lez-twap-oracle",
                                    "the TWAP oracle program",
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
                    let message = swap_exact_input_message(
                        token_in,
                        in_holding,
                        out_holding,
                        amount_in,
                        min_amount_out,
                        deadline,
                    );
                    let (hash, block) = self
                        .submit_public_program_call(
                            mentions,
                            message,
                            programs,
                            fee_payer,
                            UNCHECKED_SWAP_CYCLES,
                        )
                        .await?;
                    swap_tx = Some((hash, block));
                }
            }
        }

        let (hash, block) = swap_tx.ok_or_else(|| anyhow!("swap plan did not submit a swap"))?;
        let in_holding = input_ta.expect("input token account set");
        let out_holding = output_ta.expect("output token account set");

        if json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "pool": pool_id.to_string(),
                    "token_in": from.to_string(),
                    "token_out": to.to_string(),
                    "amount_in": amount_in.to_string(),
                    "expected_out": quote.amount_out.to_string(),
                    "min_amount_out": min_amount_out.to_string(),
                    "deadline": deadline,
                    "input_account": format!("Public/{in_holding}"),
                    "output_account": format!("Public/{out_holding}"),
                    "steps": steps.len(),
                    "token_in_scale": amounts.json_scale(from),
                    "token_out_scale": amounts.json_scale(to),
                })
            );
        } else {
            println!(
                "swapped {} for {to_name} into Public/{out_holding} (expected ~{}, min {})",
                show_in(amount_in),
                show_out(quote.amount_out),
                show_out(min_amount_out)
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

    fn id(byte: u8) -> AccountId {
        AccountId::new([byte; 32])
    }

    fn fixture_pool(
        amm: AccountId,
        config: AccountId,
        token_prog: AccountId,
        oracle_prog: AccountId,
        def_a: AccountId,
        def_b: AccountId,
        reserve_a: u128,
        reserve_b: u128,
        swap_fee_bps: u128,
        protocol_fee_bps: u128,
    ) -> (AccountId, amm_core::PoolDefinition) {
        let pool_id = amm_core::compute_pool_pda(amm, config, def_a, def_b);
        let pool = amm_core::PoolDefinition {
            config_id: config,
            token_program_id: token_prog,
            twap_oracle_program_id: oracle_prog,
            swap_fee_bps,
            protocol_fee_bps,
            definition_token_a_id: def_a,
            definition_token_b_id: def_b,
            vault_a_id: amm_core::compute_vault_pda(amm, pool_id, def_a),
            vault_b_id: amm_core::compute_vault_pda(amm, pool_id, def_b),
            liquidity_pool_id: amm_core::compute_liquidity_token_pda(amm, pool_id),
            liquidity_pool_supply: 1_000_000,
            reserve_a,
            reserve_b,
        };
        (pool_id, pool)
    }

    #[test]
    fn agreed_min_out_signs_what_the_person_saw() {
        let show = |amount: u128| format!("{amount} units");
        assert_eq!(agreed_min_out(None, 1000, 990, show).unwrap(), 990);
        assert_eq!(agreed_min_out(Some(950), 1000, 990, show).unwrap(), 950);
        assert_eq!(agreed_min_out(Some(1000), 1000, 990, show).unwrap(), 1000);
        let moved = agreed_min_out(Some(1001), 1000, 990, show).unwrap_err().to_string();
        assert!(moved.contains("price moved") && moved.contains("about 1000 units") && moved.contains("the 1001 units"), "{moved}");
        assert!(agreed_min_out(Some(0), 1000, 990, show).is_err());
    }

    #[test]
    fn swap_exact_input_message_matches_amm_core_borsh() {
        let token_in = id(1);
        let user_in = id(2);
        let user_out = id(3);
        let bytes = swap_exact_input_message(token_in, user_in, user_out, 10_000, 19_000, 1_700_000_600_000);
        let expected = borsh::to_vec(&amm_core::Message::SwapExactInput {
            token_in,
            user_input_holding: user_in,
            user_output_holding: user_out,
            swap_amount_in: 10_000,
            min_amount_out: 19_000,
            deadline: 1_700_000_600_000,
        })
        .unwrap();
        assert_eq!(bytes, expected);
        assert_eq!(bytes[0], 5, "SwapExactInput is variant 5 of amm_core::Message");
    }

    #[test]
    fn amm_pdas_and_live_testnet_ids_derive_consistently() {
        let amm = parse_account("G5nxpNTPv63KEjGG91FoE68g3oukpvAMp69AMhrbCYBK").unwrap();
        let config = parse_account("6JjeoMb4F6kcNZtNv5TjNaf5aBgYG889w2jpMWE7Bjxr").unwrap();
        let live_pool = parse_account("3n5gKMY3Qmr6nQZDD7LxjSHSj9ETetTG57FUEagMkHA5").unwrap();
        let oracle = parse_account("8fLumb9URzazXdU4ytRzCcgzyZD9pecB36QgxwLyMqd9").unwrap();
        let def_a = id(10);
        let def_b = id(11);

        // Pool PDA is symmetric in (A, B) and matches for_public_pda(amm, compute_pool_pda_seed).
        let pool_ab = amm_core::compute_pool_pda(amm, config, def_a, def_b);
        let pool_ba = amm_core::compute_pool_pda(amm, config, def_b, def_a);
        assert_eq!(pool_ab, pool_ba);
        assert_eq!(
            pool_ab,
            AccountId::for_public_pda(&amm, &amm_core::compute_pool_pda_seed(config, def_a, def_b))
        );

        // Current-tick account for the live TKNA/TKNB pool matches twap_oracle_core::PriceSource.
        let tick_from_source =
            twap_oracle_core::PriceSource::program(Actor::new(live_pool, amm))
                .current_tick_account_id();
        let tick_from_seed = AccountId::for_public_pda(
            &amm,
            &twap_oracle_core::compute_current_tick_account_pda_seed(live_pool),
        );
        assert_eq!(tick_from_source, tick_from_seed);
        assert_ne!(tick_from_source, live_pool);
        assert_ne!(tick_from_source, oracle);

        // Vault and protocol-fee PDAs are distinct and deterministic.
        let vault_a = amm_core::compute_vault_pda(amm, live_pool, def_a);
        let fee_a = amm_core::compute_protocol_fee_pda(amm, config, def_a);
        assert_ne!(vault_a, fee_a);
        assert_eq!(
            vault_a,
            AccountId::for_public_pda(&amm, &amm_core::compute_vault_pda_seed(live_pool, def_a))
        );
        assert_eq!(
            fee_a,
            AccountId::for_public_pda(
                &amm,
                &amm_core::compute_protocol_fee_pda_seed(config, def_a)
            )
        );
    }

    #[test]
    fn quote_math_matches_amm_core_on_fixture_pool() {
        let amm = parse_account("G5nxpNTPv63KEjGG91FoE68g3oukpvAMp69AMhrbCYBK").unwrap();
        let config = parse_account("6JjeoMb4F6kcNZtNv5TjNaf5aBgYG889w2jpMWE7Bjxr").unwrap();
        let token = parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let oracle = parse_account("8fLumb9URzazXdU4ytRzCcgzyZD9pecB36QgxwLyMqd9").unwrap();
        let def_a = id(1);
        let def_b = id(2);
        let (pool_id, pool) = fixture_pool(
            amm,
            config,
            token,
            oracle,
            def_a,
            def_b,
            1_000_000,
            2_000_000,
            30,
            2_000,
        );

        // A -> B: 10_000 in, 30 bps fee -> effective 9_970, out = floor(2_000_000 * 9_970 / 1_009_970) = 19_743.
        let q = compute_quote(pool_id, &pool, def_a, def_b, 10_000).unwrap();
        assert_eq!(q.effective_amount_in, 9_970);
        assert_eq!(q.fee, 30);
        assert_eq!(q.protocol_fee, 6); // 20% of 30
        assert_eq!(q.amount_out, 19_743);
        assert_eq!(
            q.price_impact_bps,
            amm_core::price_impact_bps(10_000, 19_743, 1_000_000, 2_000_000)
        );
        assert!(q.price_impact_bps > 0 && q.price_impact_bps < 200);

        // Reverse direction B -> A works too.
        let rev = compute_quote(pool_id, &pool, def_b, def_a, 20_000).unwrap();
        let (exp_eff, exp_out) = amm_core::swap_exact_in_amounts(20_000, 2_000_000, 1_000_000, 30);
        assert_eq!(rev.effective_amount_in, exp_eff);
        assert_eq!(rev.amount_out, exp_out);

        // Slippage floor: 100 bps (1%) on 19_743 -> floor(19_743 * 9900 / 10000) = 19_545.
        assert_eq!(min_amount_out_for_slippage(19_743, 100).unwrap(), 19_545);
        assert_eq!(min_amount_out_for_slippage(19_743, 0).unwrap(), 19_743);
        assert_eq!(min_amount_out_for_slippage(1, 100).unwrap(), 1);
        assert!(min_amount_out_for_slippage(19_743, 10_000).is_err());

        // Error cases: same token, zero input, tiny input yielding zero output.
        assert!(compute_quote(pool_id, &pool, def_a, def_a, 10_000).is_err());
        assert!(compute_quote(pool_id, &pool, def_a, def_b, 0).is_err());
        assert!(compute_quote(pool_id, &pool, def_a, def_b, 1).is_err());
    }

    #[test]
    fn swap_plan_orders_ata_topup_before_swap() {
        let def_a = id(1);
        let def_b = id(2);
        let deadline = 1_700_000_600_000;

        // Input token account short (200), ATA covers (400), both token accounts initialized:
        // exactly 2 steps in order: (1) ATA -> token account (300), (2) Swap.
        let ata_first = plan_swap(
            def_a, def_b, 500, 980, 970, deadline, true, 200, 400, true,
        )
        .unwrap();
        assert_eq!(
            ata_first,
            vec![
                SwapStep::MoveAtaToTokenAccount {
                    definition: def_a,
                    amount: 300,
                },
                SwapStep::Swap {
                    token_in: def_a,
                    amount_in: 500,
                    expected_out: 980,
                    min_amount_out: 970,
                    deadline,
                },
            ]
        );

        // Input token account covers + output token account missing -> (1) init output, (2) Swap.
        let init_out = plan_swap(
            def_a, def_b, 500, 980, 970, deadline, true, 500, 0, false,
        )
        .unwrap();
        assert_eq!(
            init_out,
            vec![
                SwapStep::InitializeOutputTokenAccount { definition: def_b },
                SwapStep::Swap {
                    token_in: def_a,
                    amount_in: 500,
                    expected_out: 980,
                    min_amount_out: 970,
                    deadline,
                },
            ]
        );

        // Neither token account initialized, ATA covers all -> 4 steps in exact order.
        let full = plan_swap(
            def_a, def_b, 500, 980, 970, deadline, false, 0, 500, false,
        )
        .unwrap();
        assert_eq!(
            full,
            vec![
                SwapStep::InitializeInputTokenAccount { definition: def_a },
                SwapStep::MoveAtaToTokenAccount {
                    definition: def_a,
                    amount: 500,
                },
                SwapStep::InitializeOutputTokenAccount { definition: def_b },
                SwapStep::Swap {
                    token_in: def_a,
                    amount_in: 500,
                    expected_out: 980,
                    min_amount_out: 970,
                    deadline,
                },
            ]
        );

        // Direct swap when both token accounts exist and input balance suffices -> 1 step.
        let direct = plan_swap(
            def_a, def_b, 500, 980, 970, deadline, true, 500, 0, true,
        )
        .unwrap();
        assert_eq!(direct.len(), 1);
        assert!(matches!(direct[0], SwapStep::Swap { .. }));

        // Short combined balance -> refused.
        assert!(plan_swap(def_a, def_b, 500, 980, 970, deadline, true, 100, 399, true).is_err());
    }

    #[test]
    fn swap_exact_input_mentions_match_runbook_actors_and_single_signer() {
        let amm = parse_account("G5nxpNTPv63KEjGG91FoE68g3oukpvAMp69AMhrbCYBK").unwrap();
        let config = parse_account("6JjeoMb4F6kcNZtNv5TjNaf5aBgYG889w2jpMWE7Bjxr").unwrap();
        let token = parse_account("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y").unwrap();
        let oracle = parse_account("8fLumb9URzazXdU4ytRzCcgzyZD9pecB36QgxwLyMqd9").unwrap();
        let def_a = id(1);
        let def_b = id(2);
        let user_in = id(3);
        let user_out = id(4);
        let (pool_id, pool) =
            fixture_pool(amm, config, token, oracle, def_a, def_b, 1_000, 2_000, 30, 0);

        let mentions = swap_exact_input_mentions(amm, pool_id, &pool, def_a, user_in, user_out);
        let actors: Vec<Actor> = mentions.iter().map(AccountMention::actor).collect();
        let tick_id =
            twap_oracle_core::PriceSource::program(Actor::new(pool_id, amm)).current_tick_account_id();
        let fee_id = amm_core::compute_protocol_fee_pda(amm, config, def_a);

        assert_eq!(
            actors,
            vec![
                Actor::new(pool_id, amm),
                Actor::new(config, amm),
                Actor::new(pool.vault_a_id, token),
                Actor::new(pool.vault_b_id, token),
                Actor::new(user_in, token),
                Actor::new(user_out, token),
                Actor::new(tick_id, oracle),
                clock_core::clock_actor(),
                Actor::new(fee_id, token),
            ]
        );
        // Only user_input_holding signs.
        let signers: Vec<AccountId> = mentions
            .iter()
            .filter(|m| m.authorizes && matches!(m.identity, AccountIdentity::Public(_)))
            .map(|m| m.identity.account_id())
            .collect();
        assert_eq!(signers, vec![user_in]);
    }

    #[test]
    fn cli_parses_both_swap_quote_and_swap_execute() {
        let a = id(1).to_string();
        let b = id(2).to_string();

        let quote = crate::Cli::try_parse_from([
            "names", "swap", "quote", "--from", &a, "--to", &b, "--amount", "10_000",
        ])
        .expect("swap quote parses");
        assert!(matches!(
            quote.command,
            crate::Command::Swap(SwapArgs {
                action: Some(SwapAction::Quote { amount: 10_000, .. }),
                ..
            })
        ));

        let exec = crate::Cli::try_parse_from([
            "names",
            "swap",
            "--from",
            &a,
            "--to",
            &b,
            "--amount",
            "1000",
            "--slippage-bps",
            "50",
        ])
        .expect("swap execute parses");
        assert!(matches!(
            exec.command,
            crate::Command::Swap(SwapArgs {
                action: None,
                from: Some(_),
                to: Some(_),
                amount: Some(1_000),
                slippage_bps: Some(50),
                ..
            })
        ));
    }

    #[test]
    fn ratio_and_bps_formatting_are_clean() {
        assert_eq!(format_bps_pct(0), "0.00%");
        assert_eq!(format_bps_pct(30), "0.30%");
        assert_eq!(format_bps_pct(100), "1.00%");
        assert_eq!(format_bps_pct(1234), "12.34%");
        assert_eq!(format_ratio(2_000_000, 1_000_000), "2");
        assert_eq!(format_ratio(500_000, 1_000_000), "0.5");
        assert_eq!(format_ratio(0, 1_000_000), "0");
        assert_eq!(no_pool_message("TokenA", "TokenB"), "There's no pool for TokenA and TokenB yet.");
    }
}
