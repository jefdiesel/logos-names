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

/// Gas assumed for a pool creation when this computer can't try it first (it opens seven
/// accounts and runs the token and oracle programs: about twice a swap).
pub const UNCHECKED_POOL_CYCLES: u64 = 1_400_000;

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
    /// Names 0.23.3: create a pool for two tokens on Logos's AMM (`NewDefinition`), depositing
    /// both amounts from this wallet's token accounts; a fresh account of this wallet receives
    /// the pool's LP tokens (less the 1000 locked forever). The ratio of the two amounts is the
    /// starting price. Refused when the pool exists already. Anyone may create a pool.
    Pool {
        /// First token's definition account ID.
        #[arg(long, value_parser = parse_account)]
        a: AccountId,
        /// Second token's definition account ID.
        #[arg(long, value_parser = parse_account)]
        b: AccountId,
        /// Deposit of the first token, in base units.
        #[arg(long, value_parser = parse_amount)]
        amount_a: u128,
        /// Deposit of the second token, in base units.
        #[arg(long, value_parser = parse_amount)]
        amount_b: u128,
        /// The wallet's public account holding the first token (defaults to its token account).
        #[arg(long, value_parser = parse_account)]
        account_a: Option<AccountId>,
        /// The wallet's public account holding the second token (defaults to its token account).
        #[arg(long, value_parser = parse_account)]
        account_b: Option<AccountId>,
        /// Check everything and print the plan; send nothing and make no account.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Names 0.23.3: add to an existing pool at its current ratio (`AddLiquidity`). Give the
    /// amount of one token (or both, as maxima); the other is worked out from the pool's
    /// reserves. The LP tokens go to this wallet's LP account for the pool (made when missing).
    Add {
        /// First token's definition account ID.
        #[arg(long, value_parser = parse_account)]
        a: AccountId,
        /// Second token's definition account ID.
        #[arg(long, value_parser = parse_account)]
        b: AccountId,
        /// Most of the first token to add, in base units.
        #[arg(long, value_parser = parse_amount)]
        amount_a: Option<u128>,
        /// Most of the second token to add, in base units.
        #[arg(long, value_parser = parse_amount)]
        amount_b: Option<u128>,
        /// The wallet's public account holding the first token (defaults to its token account).
        #[arg(long, value_parser = parse_account)]
        account_a: Option<AccountId>,
        /// The wallet's public account holding the second token (defaults to its token account).
        #[arg(long, value_parser = parse_account)]
        account_b: Option<AccountId>,
        /// The fewest LP tokens the person agreed to (from a dry run they saw, `agreed.min_lp`):
        /// refused before sending when the pool's price moved below it.
        #[arg(long, value_parser = parse_amount)]
        min_lp: Option<u128>,
        /// Check everything and print the plan; send nothing and make no account.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Names 0.23.3: take liquidity back out of a pool (`RemoveLiquidity`): burns LP tokens from
    /// this wallet's LP account for the pool and pays both tokens to its token accounts.
    Remove {
        /// First token's definition account ID.
        #[arg(long, value_parser = parse_account)]
        a: AccountId,
        /// Second token's definition account ID.
        #[arg(long, value_parser = parse_account)]
        b: AccountId,
        /// LP tokens to burn, in base units (default: all this wallet holds of the pool).
        #[arg(long, value_parser = parse_amount)]
        lp_amount: Option<u128>,
        /// The least of the first token (`--a`) the person agreed to get back (`agreed.min_a`).
        #[arg(long, value_parser = parse_amount)]
        min_a: Option<u128>,
        /// The least of the second token (`--b`) the person agreed to get back (`agreed.min_b`).
        #[arg(long, value_parser = parse_amount)]
        min_b: Option<u128>,
        /// Check everything and print the plan; send nothing and make no account.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Names 0.23.3: which pairs of these tokens have a pool, with reserves and this wallet's
    /// LP share. Read only.
    Pools {
        /// A token definition; repeat for each (every pair among them is checked).
        #[arg(long = "token", value_parser = parse_account)]
        tokens: Vec<AccountId>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

/// Borsh bytes of `amm_core::Message::NewDefinition` (create a pool).
#[allow(clippy::too_many_arguments)]
pub(crate) fn new_pool_message(
    config: AccountId,
    a: AccountId,
    b: AccountId,
    holding_a: AccountId,
    holding_b: AccountId,
    holding_lp: AccountId,
    amount_a: u128,
    amount_b: u128,
    deadline: u64,
) -> Vec<u8> {
    borsh::to_vec(&amm_core::Message::NewDefinition {
        config,
        definition_token_a_id: a,
        definition_token_b_id: b,
        user_holding_a: holding_a,
        user_holding_b: holding_b,
        user_holding_lp: holding_lp,
        token_a_amount: amount_a,
        token_b_amount: amount_b,
        deadline,
    })
    .expect("NewDefinition serializes")
}

/// Declared actors for `NewDefinition`, every account the pool creation reaches: root
/// `config@amm`, the new `pool@amm`, both vaults, both protocol-fee holdings, the LP definition
/// and its permanent lock (token program, PDAs of the AMM), the three signing holdings (both
/// deposits and the fresh LP holding), the pool's `current_tick@twap_oracle`, and the clock (the
/// deadline). Testnet runbook step 6, plus the fee holdings `new_definition::execute` opens.
#[allow(clippy::too_many_arguments)]
pub(crate) fn new_pool_mentions(
    amm_program: AccountId,
    config_id: AccountId,
    token_program: AccountId,
    twap_oracle_program: AccountId,
    a: AccountId,
    b: AccountId,
    holding_a: AccountId,
    holding_b: AccountId,
    holding_lp: AccountId,
) -> Vec<AccountMention> {
    let pool_id = amm_core::compute_pool_pda(amm_program, config_id, a, b);
    let pda = |seed| AccountIdentity::PublicPda { program: amm_program, seed };
    let clock = clock_core::clock_actor();
    vec![
        AccountIdentity::PublicNoSign(config_id).select_program_actor_state(amm_program),
        pda(amm_core::compute_pool_pda_seed(config_id, a, b)).select_program_actor_state(amm_program),
        pda(amm_core::compute_vault_pda_seed(pool_id, a)).select_program_actor_state(token_program),
        pda(amm_core::compute_vault_pda_seed(pool_id, b)).select_program_actor_state(token_program),
        pda(amm_core::compute_protocol_fee_pda_seed(config_id, a)).select_program_actor_state(token_program),
        pda(amm_core::compute_protocol_fee_pda_seed(config_id, b)).select_program_actor_state(token_program),
        pda(amm_core::compute_liquidity_token_pda_seed(pool_id)).select_program_actor_state(token_program),
        pda(amm_core::compute_lp_lock_holding_pda_seed(pool_id)).select_program_actor_state(token_program),
        AccountIdentity::Public(holding_a).select_program_actor_state(token_program),
        AccountIdentity::Public(holding_b).select_program_actor_state(token_program),
        AccountIdentity::Public(holding_lp).select_program_actor_state(token_program),
        // The vault and fee holdings are opened by asking each token's definition (RequestHolding).
        AccountIdentity::PublicNoSign(a).select_program_actor_state(token_program),
        AccountIdentity::PublicNoSign(b).select_program_actor_state(token_program),
        pda(twap_oracle_core::compute_current_tick_account_pda_seed(pool_id)).select_program_actor_state(twap_oracle_program),
        AccountIdentity::PublicNoSign(clock.account_id).select_program_actor_state(clock.program_account_id),
    ]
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

/// Smallest input amount (in base units) that produces at least 1 base unit of output in
/// `amm_core::swap_exact_in_amounts`, or `None` when `reserve_out <= 1` (no finite swap can).
pub(crate) fn min_input_for_output(reserve_in: u128, reserve_out: u128, swap_fee_bps: u128) -> Option<u128> {
    if reserve_in == 0 || reserve_out <= 1 {
        return None;
    }
    let produces = |amount_in: u128| -> bool {
        let (eff, out) = amm_core::swap_exact_in_amounts(amount_in, reserve_in, reserve_out, swap_fee_bps);
        eff > 0 && out >= 1
    };
    if produces(1) {
        return Some(1);
    }
    let mut hi: u128 = 1;
    while !produces(hi) {
        if hi == u128::MAX {
            return None;
        }
        hi = hi.saturating_mul(2);
    }
    let mut lo: u128 = hi / 2;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if produces(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// Formats `amount` of `definition` for a plain user-facing message (no trailing "(N base units)").
fn clean_token_amount(amounts: &crate::amounts::Amounts, definition: AccountId, amount: u128, fallback_name: &str) -> String {
    match amounts.known(definition) {
        Some(token) if token.decimals == 0 => format!("{} {}", crate::chain::grouped(amount), token.symbol),
        Some(token) => {
            let whole = crate::amounts::whole(amount, token.decimals);
            let grouped = match whole.split_once('.') {
                Some((int, frac)) => format!("{}.{frac}", int.parse::<u128>().map(crate::chain::grouped).unwrap_or_else(|_| int.to_owned())),
                None => whole.parse::<u128>().map(crate::chain::grouped).unwrap_or(whole),
            };
            format!("{grouped} {}", token.symbol)
        }
        None => format!("{} base units of {fallback_name}", crate::chain::grouped(amount)),
    }
}

/// Rounds `min_in` up to a clean human-readable number of whole tokens (up to 6 decimal places,
/// or exact integer base units when decimals == 0 or unknown) so "Try at least N" is readable and
/// guaranteed >= `min_in`.
fn min_input_shown(amounts: &crate::amounts::Amounts, definition: AccountId, min_in: u128, fallback_name: &str) -> String {
    match amounts.known(definition) {
        Some(token) if token.decimals > 6 => {
            let step = 10u128.pow(u32::from(token.decimals - 6));
            let rounded = min_in.div_ceil(step).saturating_mul(step);
            clean_token_amount(amounts, definition, rounded, fallback_name)
        }
        _ => clean_token_amount(amounts, definition, min_in, fallback_name),
    }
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
            Some(SwapAction::Pool { a, b, amount_a, amount_b, account_a, account_b, dry_run, json }) => {
                self.pool_create(amm_program, amm_config, env.ata_program, a, b, amount_a, amount_b, account_a, account_b, args.payer, dry_run, json, &env.amounts)
                    .await
            }
            Some(SwapAction::Add { a, b, amount_a, amount_b, account_a, account_b, min_lp, dry_run, json }) => {
                self.pool_add(amm_program, amm_config, env.ata_program, a, b, amount_a, amount_b, account_a, account_b, min_lp, args.payer, dry_run, json, &env.amounts)
                    .await
            }
            Some(SwapAction::Remove { a, b, lp_amount, min_a, min_b, dry_run, json }) => {
                self.pool_remove(amm_program, amm_config, a, b, lp_amount, min_a, min_b, args.payer, dry_run, json, &env.amounts)
                    .await
            }
            Some(SwapAction::Pools { tokens, json }) => self.pools_list(amm_program, amm_config, tokens, json, &env.amounts).await,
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
        let from_name = self
            .official_token_name(config.token_program_id, from)
            .await;
        let to_name = self
            .official_token_name(config.token_program_id, to)
            .await;
        let from_label = from_name.as_deref().unwrap_or("token_in");
        let to_label = to_name.as_deref().unwrap_or("token_out");
        let quote = match compute_quote(pool_id, &pool, from, to, amount_in) {
            Ok(quote) => quote,
            Err(err) if err.to_string().contains("too small to produce any output") => {
                let (reserve_in, reserve_out) = if from == pool.definition_token_a_id {
                    (pool.reserve_a, pool.reserve_b)
                } else {
                    (pool.reserve_b, pool.reserve_a)
                };
                let in_shown = clean_token_amount(amounts, from, amount_in, from_label);
                let one_out = clean_token_amount(amounts, to, 1, to_label);
                let suggestion = min_input_for_output(reserve_in, reserve_out, pool.swap_fee_bps)
                    .map(|m| format!(" Try at least {}.", min_input_shown(amounts, from, m, from_label)))
                    .unwrap_or_default();
                bail!("{in_shown} is too small for this pool: it would get less than {one_out}.{suggestion}");
            }
            Err(err) => return Err(err),
        };
        let exec_price = format_ratio(quote.amount_out, quote.amount_in);
        let spot_price = format_ratio(quote.reserve_out, quote.reserve_in);
        let net_fee = wallet::WalletSequencerClient::get_fee_state(self.wallet.client()).await.ok().map(|fee_quote| {
            let limit = if crate::prover::can_run() {
                crate::gas_limit_for(UNCHECKED_SWAP_CYCLES)
            } else {
                crate::unchecked_limit(UNCHECKED_SWAP_CYCLES)
            };
            crate::fees::public(&fee_quote, UNCHECKED_SWAP_CYCLES, limit, 160)
        });

        if json {
            let mut out = serde_json::json!({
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
            });
            if let Some(est) = net_fee {
                out["network_fee_about"] = serde_json::json!(est.about.to_string());
                out["network_fee_at_most"] = serde_json::json!(est.at_most.to_string());
            }
            println!("{out}");
            return Ok(());
        }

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

/// The least LP supply a new pool may start with (`amm_core::MINIMUM_LIQUIDITY` is locked
/// forever out of it), as the guest checks: `isqrt(a * b) > MINIMUM_LIQUIDITY`.
pub(crate) fn pool_start_checks(amount_a: u128, amount_b: u128) -> Result<u128> {
    if amount_a == 0 || amount_b == 0 {
        bail!("both deposits must be more than 0");
    }
    let supply = amm_core::isqrt_product(amount_a, amount_b);
    if supply <= amm_core::MINIMUM_LIQUIDITY {
        bail!(
            "the deposits are too small for a pool: their product's square root must be over {} (the LP tokens locked forever)",
            amm_core::MINIMUM_LIQUIDITY
        );
    }
    Ok(supply)
}

/// The label of this wallet's LP account for a pool.
pub(crate) fn lp_label(pool_id: AccountId) -> String {
    format!("lp:{}", pool_id.to_string().chars().take(8).collect::<String>())
}

/// What an add deposits at the pool's ratio, as the guest computes it (`add::execute`): from the
/// two maxima (`None` = worked out from the other at the pool's ratio, rounded up), the amounts
/// moved and the LP tokens minted. Reserves and supply are the pool's, in its own A/B order.
pub(crate) fn add_amounts(
    reserve_a: u128,
    reserve_b: u128,
    supply: u128,
    max_a: Option<u128>,
    max_b: Option<u128>,
) -> Result<(u128, u128, u128, u128, u128)> {
    if reserve_a == 0 || reserve_b == 0 {
        bail!("the pool is empty, so it has no price to add at");
    }
    let (max_a, max_b) = match (max_a, max_b) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) => (a, amm_core::mul_div_ceil(reserve_b, a, reserve_a)),
        (None, Some(b)) => (amm_core::mul_div_ceil(reserve_a, b, reserve_b), b),
        (None, None) => bail!("give an amount of one of the two tokens"),
    };
    if max_a == 0 || max_b == 0 {
        bail!("the amounts must be more than 0");
    }
    let amount_a = max_a.min(amm_core::mul_div_floor(reserve_a, max_b, reserve_b));
    let amount_b = max_b.min(amm_core::mul_div_floor(reserve_b, max_a, reserve_a));
    if amount_a == 0 || amount_b == 0 {
        bail!("the deposit rounds to zero at this pool's price: add more");
    }
    let liquidity = amm_core::mul_div_floor(supply, amount_a, reserve_a)
        .min(amm_core::mul_div_floor(supply, amount_b, reserve_b));
    if liquidity == 0 {
        bail!("the deposit is too small to mint any LP tokens: add more");
    }
    Ok((max_a, max_b, amount_a, amount_b, liquidity))
}

/// The pool's own (A, B) order for a pair given either way round, with a flag for "swapped".
fn pool_order(pool: &amm_core::PoolDefinition, a: AccountId) -> bool {
    pool.definition_token_a_id != a
}

/// Declared actors for `AddLiquidity` / `RemoveLiquidity` (rooted at `pool@amm`, like a swap):
/// the pool, its config, both vaults and the LP definition (PDAs of the AMM under the token
/// program), the two token holdings and the LP holding, and the clock (the deadline). `adding`:
/// both token holdings sign (they pay); otherwise the LP holding signs (it burns).
#[allow(clippy::too_many_arguments)]
pub(crate) fn liquidity_mentions(
    amm_program: AccountId,
    pool_id: AccountId,
    pool: &amm_core::PoolDefinition,
    holding_a: AccountId,
    holding_b: AccountId,
    holding_lp: AccountId,
    adding: bool,
) -> Vec<AccountMention> {
    let token = pool.token_program_id;
    let pda = |seed| AccountIdentity::PublicPda { program: amm_program, seed };
    let clock = clock_core::clock_actor();
    let user = |id: AccountId, signs: bool| if signs { AccountIdentity::Public(id) } else { AccountIdentity::PublicNoSign(id) };
    vec![
        pda(amm_core::compute_pool_pda_seed(pool.config_id, pool.definition_token_a_id, pool.definition_token_b_id))
            .select_program_actor_state(amm_program),
        AccountIdentity::PublicNoSign(pool.config_id).select_program_actor_state(amm_program),
        pda(amm_core::compute_vault_pda_seed(pool_id, pool.definition_token_a_id)).select_program_actor_state(token),
        pda(amm_core::compute_vault_pda_seed(pool_id, pool.definition_token_b_id)).select_program_actor_state(token),
        pda(amm_core::compute_liquidity_token_pda_seed(pool_id)).select_program_actor_state(token),
        user(holding_a, adding).select_program_actor_state(token),
        user(holding_b, adding).select_program_actor_state(token),
        user(holding_lp, !adding).select_program_actor_state(token),
        // A liquidity change records the pool's price tick, like a swap.
        pda(twap_oracle_core::compute_current_tick_account_pda_seed(pool_id)).select_program_actor_state(pool.twap_oracle_program_id),
        AccountIdentity::PublicNoSign(clock.account_id).select_program_actor_state(clock.program_account_id),
    ]
}

/// Borsh bytes of `AddLiquidity`.
pub(crate) fn add_message(holding_a: AccountId, holding_b: AccountId, holding_lp: AccountId, min_lp: u128, max_a: u128, max_b: u128, deadline: u64) -> Vec<u8> {
    borsh::to_vec(&amm_core::Message::AddLiquidity {
        user_holding_a: holding_a,
        user_holding_b: holding_b,
        user_holding_lp: holding_lp,
        min_amount_liquidity: min_lp,
        max_amount_to_add_token_a: max_a,
        max_amount_to_add_token_b: max_b,
        deadline,
    })
    .expect("AddLiquidity serializes")
}

/// Borsh bytes of `RemoveLiquidity`.
pub(crate) fn remove_message(holding_a: AccountId, holding_b: AccountId, holding_lp: AccountId, lp: u128, min_a: u128, min_b: u128, deadline: u64) -> Vec<u8> {
    borsh::to_vec(&amm_core::Message::RemoveLiquidity {
        user_holding_a: holding_a,
        user_holding_b: holding_b,
        user_holding_lp: holding_lp,
        remove_liquidity_amount: lp,
        min_amount_to_remove_token_a: min_a,
        min_amount_to_remove_token_b: min_b,
        deadline,
    })
    .expect("RemoveLiquidity serializes")
}

/// 1% below `amount`, at least 1: the least an add or a removal accepts after the price moved.
fn one_percent_less(amount: u128) -> u128 {
    amount.saturating_sub(amount / 100).max(1)
}

/// Where a pool deposit comes from: the wallet account paying it (None: the token account the
/// tool makes on send) and how much first moves there from the receive address (ATA).
#[derive(Debug, Clone, Copy)]
struct Deposit {
    holding: Option<AccountId>,
    from_ata: u128,
    needs_init: bool,
}

impl Deposit {
    fn prep_steps(&self) -> usize {
        if self.from_ata == 0 {
            0
        } else {
            1 + usize::from(self.needs_init)
        }
    }
}

/// Estimated network fee and peak LEZ hold required in `fee_payer` before step 1 of a pool
/// operation (`create`/`add`/`remove`), so every preparing step and the final pool call pass
/// `check_payer`.
pub(crate) fn pool_fee_need(
    quote: &sequencer_service_rpc::FeeStateQuote,
    prep_steps: usize,
    msg_bytes: usize,
    checked: bool,
) -> (u128, u128) {
    let pool_limit = if checked {
        crate::gas_limit_for(UNCHECKED_POOL_CYCLES)
    } else {
        crate::unchecked_limit(UNCHECKED_POOL_CYCLES)
    };
    let pool_est = crate::fees::public(quote, UNCHECKED_POOL_CYCLES, pool_limit, msg_bytes);
    let step_limit = if checked {
        crate::gas_limit_for(crate::tokens::TOKEN_STEP_PAID_CYCLES)
    } else {
        crate::unchecked_limit(crate::tokens::UNCHECKED_TOKEN_CYCLES)
    };
    let prep_paid = crate::fees::public(quote, crate::tokens::TOKEN_STEP_PAID_CYCLES, step_limit, 128).about;
    let prep_total = prep_paid.saturating_mul(prep_steps as u128);
    let about = pool_est.about.saturating_add(prep_total);
    let hold = pool_est.at_most.saturating_add(prep_total);
    (about, hold)
}

struct PoolFeePlan {
    about: u128,
    hold: u128,
    balance: u128,
    covered: bool,
    prep_steps: usize,
}

impl PoolFeePlan {
    fn refusal(&self, fee_payer: AccountId) -> Option<String> {
        if self.covered {
            return None;
        }
        Some(format!(
            "Public/{fee_payer} holds {} LEZ; needs about {} LEZ held for fees while this runs; nothing was sent",
            crate::chain::grouped(self.balance),
            crate::chain::grouped(self.hold),
        ))
    }
}

impl Client {
    /// This wallet's accounts labelled as its LP account for `pool_id`.
    fn lp_accounts(&self, pool_id: AccountId) -> Vec<AccountId> {
        let want = lp_label(pool_id);
        crate::load_defaults()
            .labels
            .iter()
            .filter(|(_, label)| **label == want)
            .filter_map(|(key, _)| key.strip_prefix("Public/").and_then(|id| crate::parse_account(id).ok()))
            .filter(|id| self.wallet.get_account_initial_key(*id).is_some())
            .collect()
    }

    /// A new public account of this wallet, labelled as its LP account for `pool_id`.
    fn new_lp_account(&mut self, pool_id: AccountId) -> Result<AccountId> {
        let id = crate::new_account_saved(&mut self.wallet, false)?;
        let mut defaults = crate::load_defaults();
        defaults.labels.insert(format!("Public/{id}"), lp_label(pool_id));
        crate::save_defaults(&defaults)?;
        Ok(id)
    }

    /// The LP account for a pool: one already holding its LP token (with its balance), else an
    /// unused one left by an earlier try (balance None), else None (make one). With `scan`, an
    /// unlabelled public account of this wallet holding the LP token is found too (after a restore
    /// from the recovery phrase the labels are gone, the LP tokens are not); at most 64 are read.
    async fn find_lp_account(&self, token_program: AccountId, pool_id: AccountId, lp_definition: AccountId, scan: bool) -> Result<Option<(AccountId, Option<u128>)>> {
        let mut spare = None;
        let labelled = self.lp_accounts(pool_id);
        for id in &labelled {
            match self.official_holding_state(token_program, *id).await? {
                Some(h) if h.definition_id == lp_definition => return Ok(Some((*id, Some(h.balance)))),
                Some(_) => {}
                None => spare = spare.or(Some(*id)),
            }
        }
        if scan {
            let others: Vec<AccountId> = self
                .wallet
                .storage()
                .key_chain()
                .public_account_ids()
                .map(|(id, _)| id)
                .filter(|id| !labelled.contains(id))
                .take(64)
                .collect();
            for id in others {
                if let Some(h) = self.official_holding_state(token_program, id).await.ok().flatten() {
                    if h.definition_id == lp_definition {
                        return Ok(Some((id, Some(h.balance))));
                    }
                }
            }
        }
        Ok(spare.map(|id| (id, None)))
    }

    /// The pool's LP supply as the AMM program counts it: the LP token's own total supply (it
    /// replaces the pool's stored figure before an add or a removal), else the stored figure.
    async fn real_lp_supply(&self, token_program: AccountId, pool: &amm_core::PoolDefinition) -> u128 {
        let state = self.actor_state_of(pool.liquidity_pool_id, token_program).await.unwrap_or_default();
        match borsh::from_slice::<official_token_core::TokenState>(&state) {
            Ok(official_token_core::TokenState::Definition(def)) => def.total_supply,
            _ => pool.liquidity_pool_supply,
        }
    }

    /// Plans a deposit of `amount` of `definition`: from `given` (it must hold it all), else
    /// from the token account this wallet keeps for it, topped up from the receive address.
    #[allow(clippy::too_many_arguments)]
    async fn plan_deposit(
        &self,
        ata_program: Option<AccountId>,
        token_program: AccountId,
        definition: AccountId,
        given: Option<AccountId>,
        amount: u128,
        name: &str,
        amounts: &crate::amounts::Amounts,
    ) -> Result<Deposit> {
        let held_in = |state: Option<official_token_core::TokenHolding>, id: AccountId| -> Result<u128> {
            match state {
                Some(h) if h.definition_id == definition => Ok(h.balance),
                Some(h) => bail!("Public/{id} holds another token ({})", h.definition_id),
                None => Ok(0),
            }
        };
        let own = self.find_token_account(definition);
        if let Some(id) = given.filter(|id| Some(*id) != own) {
            if self.wallet.get_account_initial_key(id).is_none() {
                bail!("Public/{id} isn't an account of this wallet");
            }
            let held = held_in(self.official_holding_state(token_program, id).await?, id)?;
            if held < amount {
                bail!(
                    "Public/{id} holds {}; this takes {} (nothing was sent)",
                    amounts.show(definition, held, name),
                    amounts.show(definition, amount, name)
                );
            }
            return Ok(Deposit { holding: Some(id), from_ata: 0, needs_init: false });
        }
        // The token's own account (given or not) is topped up from the receive address when short.
        let ta = own;
        let (held, needs_init) = match ta {
            Some(id) => {
                let state = self.official_holding_state(token_program, id).await?;
                let uninit = state.is_none();
                (held_in(state, id)?, uninit)
            }
            None => (0, true),
        };
        if held >= amount {
            return Ok(Deposit { holding: ta, from_ata: 0, needs_init: false });
        }
        let short = amount - held;
        let at_ata = match ata_program {
            Some(ata) => {
                let (ata_id, _) = derive_ata(ata, token_program, self.default_public_account()?, definition);
                match self.official_holding_state(token_program, ata_id).await? {
                    Some(h) if h.definition_id == definition => h.balance,
                    _ => 0,
                }
            }
            None => 0,
        };
        if at_ata < short {
            bail!(
                "this wallet holds {} of {name}; this takes {} (nothing was sent)",
                amounts.show(definition, held.saturating_add(at_ata), name),
                amounts.show(definition, amount, name)
            );
        }
        Ok(Deposit { holding: ta, from_ata: short, needs_init })
    }

    /// Carries out a planned deposit's top-up from the receive address; returns the paying account.
    async fn make_deposit(&mut self, ata_program: Option<AccountId>, token_program: AccountId, definition: AccountId, deposit: Deposit, fee_payer: AccountId) -> Result<AccountId> {
        if deposit.from_ata == 0 {
            return deposit.holding.ok_or_else(|| anyhow!("no token account to pay from"));
        }
        let ata = ata_program.ok_or_else(|| anyhow!("no ATA program configured: use a network profile with programs.ata"))?;
        let (ta, _) = self.ensure_token_account(token_program, definition, fee_payer).await?;
        println!("moving {} from the receive address to Public/{ta} first", crate::chain::grouped(deposit.from_ata));
        let owner = self.default_public_account()?;
        self.move_ata_to_token_account(ata, token_program, owner, definition, ta, deposit.from_ata, fee_payer).await?;
        Ok(ta)
    }

    /// The program images a pool call runs (empty when this computer can't try it first).
    async fn pool_programs(&self, amm_program: AccountId, token_program: AccountId, oracle_program: Option<AccountId>) -> Result<Vec<(AccountId, lee::program::Program)>> {
        if !crate::prover::can_run() {
            return Ok(Vec::new());
        }
        let clock = clock_core::clock_actor();
        let mut programs = vec![
            (amm_program, self.program_at(amm_program, "NAMES_AMM_PROGRAM_ELF", "lez-amm", "the AMM program").await?),
            (token_program, self.program_at(token_program, "NAMES_TOKEN_PROGRAM_ELF", "names-token", "the token program").await?),
        ];
        if let Some(oracle) = oracle_program {
            programs.push((oracle, self.program_at(oracle, "NAMES_TWAP_ORACLE_PROGRAM_ELF", "lez-twap-oracle", "the TWAP oracle program").await?));
        }
        programs.push((clock.program_account_id, self.program_at(clock.program_account_id, "LOGOS_NAMES_CLOCK_ELF", "lez-clock", "the network clock").await?));
        Ok(programs)
    }

    async fn pool_fee_plan(&self, fee_payer: AccountId, prep_steps: usize, msg_bytes: usize) -> Option<PoolFeePlan> {
        let quote = wallet::WalletSequencerClient::get_fee_state(self.wallet.client()).await.ok()?;
        let balance = self.wallet.get_account_balance(fee_payer).await.ok()?;
        let (about, hold) = pool_fee_need(&quote, prep_steps, msg_bytes, crate::prover::can_run());
        Some(PoolFeePlan { about, hold, balance, covered: balance >= hold, prep_steps })
    }

    fn checked_payer(&self, payer: Option<AccountId>) -> Result<AccountId> {
        let fee_payer = match payer {
            Some(p) => p,
            None => self.default_public_account()?,
        };
        if self.wallet.get_account_initial_key(fee_payer).is_none() {
            bail!("Public/{fee_payer} isn't a public account of this wallet");
        }
        Ok(fee_payer)
    }

    /// `names swap pool`: see [`SwapAction::Pool`].
    #[allow(clippy::too_many_arguments)]
    async fn pool_create(
        &mut self,
        amm_program: AccountId,
        amm_config: AccountId,
        ata_program: Option<AccountId>,
        a: AccountId,
        b: AccountId,
        amount_a: u128,
        amount_b: u128,
        account_a: Option<AccountId>,
        account_b: Option<AccountId>,
        payer: Option<AccountId>,
        dry_run: bool,
        json: bool,
        amounts: &crate::amounts::Amounts,
    ) -> Result<()> {
        if a == b {
            bail!("a pool needs two different tokens");
        }
        let supply = pool_start_checks(amount_a, amount_b)?;
        let config = self.read_amm_config(amm_program, amm_config).await?;
        let token_program = config.token_program_id;
        let pool_id = amm_core::compute_pool_pda(amm_program, amm_config, a, b);
        let name_a = self.token_label_for(token_program, a, amounts).await;
        let name_b = self.token_label_for(token_program, b, amounts).await;
        if !self.actor_state_of(pool_id, amm_program).await?.is_empty() {
            bail!("a {name_a}/{name_b} pool exists already: add to it instead (names swap add)");
        }
        let fee_payer = self.checked_payer(payer)?;
        let dep_a = self.plan_deposit(ata_program, token_program, a, account_a, amount_a, &name_a, amounts).await?;
        let dep_b = self.plan_deposit(ata_program, token_program, b, account_b, amount_b, &name_b, amounts).await?;
        let lp_yours = supply - amm_core::MINIMUM_LIQUIDITY;
        let show_a = amounts.show(a, amount_a, &name_a);
        let show_b = amounts.show(b, amount_b, &name_b);
        // An unused LP account left by an earlier try is reused (the pool doesn't exist yet).
        let spare = self.lp_accounts(pool_id).into_iter().next();
        let prep_steps = dep_a.prep_steps() + dep_b.prep_steps();
        let fee_plan = self.pool_fee_plan(fee_payer, prep_steps, 192).await;
        if dry_run {
            if json {
                let mut out = serde_json::json!({
                    "dry_run": true,
                    "pool": pool_id.to_string(),
                    "a": a.to_string(),
                    "b": b.to_string(),
                    "name_a": name_a,
                    "name_b": name_b,
                    "amount_a": amount_a.to_string(),
                    "amount_b": amount_b.to_string(),
                    "shown_a": show_a,
                    "shown_b": show_b,
                    "account_a": dep_a.holding.map(|id| format!("Public/{id}")),
                    "account_b": dep_b.holding.map(|id| format!("Public/{id}")),
                    "from_receive_a": dep_a.from_ata.to_string(),
                    "from_receive_b": dep_b.from_ata.to_string(),
                    "lp_supply": supply.to_string(),
                    "lp_yours": lp_yours.to_string(),
                    "lp_locked": amm_core::MINIMUM_LIQUIDITY.to_string(),
                    "swap_fee_bps": config.swap_fee_bps.to_string(),
                    "fee_payer": format!("Public/{fee_payer}"),
                });
                if let Some(fp) = &fee_plan {
                    out["fee_about"] = serde_json::json!(fp.about.to_string());
                    out["fee_hold"] = serde_json::json!(fp.hold.to_string());
                    out["fee_payer_balance"] = serde_json::json!(fp.balance.to_string());
                    out["fee_covered"] = serde_json::json!(fp.covered);
                    out["prep_steps"] = serde_json::json!(fp.prep_steps);
                }
                println!("{out}");
            } else {
                println!("dry run: create the {name_a}/{name_b} pool {pool_id} with {show_a} and {show_b}");
                println!("  you get {lp_yours} LP tokens ({} locked forever)", amm_core::MINIMUM_LIQUIDITY);
                println!("  swap fee {}; fees paid from Public/{fee_payer}", format_bps_pct(u32::try_from(config.swap_fee_bps).unwrap_or(u32::MAX)));
                if let Some(fp) = &fee_plan {
                    println!("  network fee: about {} LEZ (holds about {} LEZ; Public/{fee_payer} has {} LEZ)", crate::chain::grouped(fp.about), crate::chain::grouped(fp.hold), crate::chain::grouped(fp.balance));
                }
            }
            return Ok(());
        }
        if let Some(reason) = fee_plan.as_ref().and_then(|fp| fp.refusal(fee_payer)) {
            bail!("{reason}");
        }
        let holding_a = self.make_deposit(ata_program, token_program, a, dep_a, fee_payer).await?;
        let holding_b = self.make_deposit(ata_program, token_program, b, dep_b, fee_payer).await?;
        // The LP definition is made in this same transaction, so its first holder is a fresh
        // account of this wallet that signs (runbook: never an ATA).
        let holding_lp = match spare {
            Some(id) => id,
            None => self.new_lp_account(pool_id)?,
        };
        println!("creating the {name_a}/{name_b} pool {pool_id} with {show_a} and {show_b}; LP tokens go to Public/{holding_lp}");
        let deadline = self.now().await.saturating_add(SWAP_DEADLINE_MS);
        let mentions = new_pool_mentions(amm_program, amm_config, token_program, config.twap_oracle_program_id, a, b, holding_a, holding_b, holding_lp);
        let message = new_pool_message(amm_config, a, b, holding_a, holding_b, holding_lp, amount_a, amount_b, deadline);
        let programs = self.pool_programs(amm_program, token_program, Some(config.twap_oracle_program_id)).await?;
        let (hash, block) = self
            .submit_public_program_call(mentions, message, programs, fee_payer, UNCHECKED_POOL_CYCLES)
            .await?;
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "pool": pool_id.to_string(),
                    "a": a.to_string(),
                    "b": b.to_string(),
                    "amount_a": amount_a.to_string(),
                    "amount_b": amount_b.to_string(),
                    "lp_account": format!("Public/{holding_lp}"),
                    "lp_yours": lp_yours.to_string(),
                })
            );
        } else {
            println!("pool {pool_id} created in block {block}; {lp_yours} LP tokens in Public/{holding_lp}");
        }
        Ok(())
    }

    /// `names swap add`: see [`SwapAction::Add`].
    #[allow(clippy::too_many_arguments)]
    async fn pool_add(
        &mut self,
        amm_program: AccountId,
        amm_config: AccountId,
        ata_program: Option<AccountId>,
        a: AccountId,
        b: AccountId,
        amount_a: Option<u128>,
        amount_b: Option<u128>,
        account_a: Option<AccountId>,
        account_b: Option<AccountId>,
        agreed_min_lp: Option<u128>,
        payer: Option<AccountId>,
        dry_run: bool,
        json: bool,
        amounts: &crate::amounts::Amounts,
    ) -> Result<()> {
        let config = self.read_amm_config(amm_program, amm_config).await?;
        let token_program = config.token_program_id;
        let (pool_id, mut pool) = self.read_amm_pool(amm_program, amm_config, token_program, a, b, amounts).await?;
        pool.liquidity_pool_supply = self.real_lp_supply(token_program, &pool).await;
        // Everything below is in the pool's own A/B order.
        let swapped = pool_order(&pool, a);
        let (pa, pb) = (pool.definition_token_a_id, pool.definition_token_b_id);
        let (max_a, max_b, acc_a, acc_b) = if swapped { (amount_b, amount_a, account_b, account_a) } else { (amount_a, amount_b, account_a, account_b) };
        let (max_a, max_b, put_a, put_b, liquidity) = add_amounts(pool.reserve_a, pool.reserve_b, pool.liquidity_pool_supply, max_a, max_b)?;
        // The minimum the person agreed to (from the plan they saw), refused when already missed.
        let min_lp = match agreed_min_lp {
            None => one_percent_less(liquidity),
            Some(0) => bail!("--min-lp must be more than 0"),
            Some(min) if liquidity < min => bail!(
                "the pool's price moved: this add now gives about {liquidity} LP tokens, less than the {min} you agreed to; nothing was sent, check again"
            ),
            Some(min) => min,
        };
        let name_a = self.token_label_for(token_program, pa, amounts).await;
        let name_b = self.token_label_for(token_program, pb, amounts).await;
        let fee_payer = self.checked_payer(payer)?;
        let dep_a = self.plan_deposit(ata_program, token_program, pa, acc_a, max_a, &name_a, amounts).await?;
        let dep_b = self.plan_deposit(ata_program, token_program, pb, acc_b, max_b, &name_b, amounts).await?;
        let lp = self.find_lp_account(token_program, pool_id, pool.liquidity_pool_id, true).await?;
        let show_a = amounts.show(pa, put_a, &name_a);
        let show_b = amounts.show(pb, put_b, &name_b);
        let share_after = format_bps_pct(u32::try_from(amm_core::mul_div_floor(10_000, liquidity, pool.liquidity_pool_supply + liquidity)).unwrap_or(10_000));
        let lp_needs_init = !matches!(lp, Some((_, Some(_))));
        let prep_steps = dep_a.prep_steps() + dep_b.prep_steps() + usize::from(lp_needs_init);
        let fee_plan = self.pool_fee_plan(fee_payer, prep_steps, 153).await;
        if dry_run {
            if json {
                let mut out = serde_json::json!({
                    "dry_run": true,
                    "pool": pool_id.to_string(),
                    "a": pa.to_string(),
                    "b": pb.to_string(),
                    "name_a": name_a,
                    "name_b": name_b,
                    "amount_a": put_a.to_string(),
                    "amount_b": put_b.to_string(),
                    "max_a": max_a.to_string(),
                    "max_b": max_b.to_string(),
                    "shown_a": show_a,
                    "shown_b": show_b,
                    "lp_minted": liquidity.to_string(),
                    "lp_min": min_lp.to_string(),
                    "from_receive_a": dep_a.from_ata.to_string(),
                    "from_receive_b": dep_b.from_ata.to_string(),
                    // What to send back to agree to this plan, in the caller's --a/--b order.
                    "agreed": {
                        "max_a": (if swapped { max_b } else { max_a }).to_string(),
                        "max_b": (if swapped { max_a } else { max_b }).to_string(),
                        "min_lp": min_lp.to_string(),
                    },
                    "share_of_new": share_after,
                    "lp_account": lp.map(|(id, _)| format!("Public/{id}")),
                    "fee_payer": format!("Public/{fee_payer}"),
                });
                if let Some(fp) = &fee_plan {
                    out["fee_about"] = serde_json::json!(fp.about.to_string());
                    out["fee_hold"] = serde_json::json!(fp.hold.to_string());
                    out["fee_payer_balance"] = serde_json::json!(fp.balance.to_string());
                    out["fee_covered"] = serde_json::json!(fp.covered);
                    out["prep_steps"] = serde_json::json!(fp.prep_steps);
                }
                println!("{out}");
            } else {
                println!("dry run: add {show_a} and {show_b} to the {name_a}/{name_b} pool {pool_id}");
                println!("  you get about {liquidity} LP tokens ({share_after} of the pool's LP tokens)");
                if let Some(fp) = &fee_plan {
                    println!("  network fee: about {} LEZ (holds about {} LEZ; Public/{fee_payer} has {} LEZ)", crate::chain::grouped(fp.about), crate::chain::grouped(fp.hold), crate::chain::grouped(fp.balance));
                }
            }
            return Ok(());
        }
        if let Some(reason) = fee_plan.as_ref().and_then(|fp| fp.refusal(fee_payer)) {
            bail!("{reason}");
        }
        let holding_a = self.make_deposit(ata_program, token_program, pa, dep_a, fee_payer).await?;
        let holding_b = self.make_deposit(ata_program, token_program, pb, dep_b, fee_payer).await?;
        let holding_lp = match lp {
            Some((id, Some(_))) => id,
            Some((id, None)) => {
                self.initialize_official_holding(token_program, id, pool.liquidity_pool_id, fee_payer).await?;
                id
            }
            None => {
                let id = self.new_lp_account(pool_id)?;
                println!("opening LP account Public/{id} for the pool");
                self.initialize_official_holding(token_program, id, pool.liquidity_pool_id, fee_payer).await?;
                id
            }
        };
        println!("adding {show_a} and {show_b} to the {name_a}/{name_b} pool {pool_id}");
        let deadline = self.now().await.saturating_add(SWAP_DEADLINE_MS);
        let mentions = liquidity_mentions(amm_program, pool_id, &pool, holding_a, holding_b, holding_lp, true);
        let message = add_message(holding_a, holding_b, holding_lp, min_lp, max_a, max_b, deadline);
        let programs = self.pool_programs(amm_program, token_program, Some(pool.twap_oracle_program_id)).await?;
        let (hash, block) = self
            .submit_public_program_call(mentions, message, programs, fee_payer, UNCHECKED_POOL_CYCLES)
            .await?;
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "pool": pool_id.to_string(),
                    "amount_a": put_a.to_string(),
                    "amount_b": put_b.to_string(),
                    "lp_account": format!("Public/{holding_lp}"),
                    "lp_minted": liquidity.to_string(),
                })
            );
        } else {
            println!("added in block {block}; about {liquidity} LP tokens in Public/{holding_lp}");
        }
        Ok(())
    }

    /// `names swap remove`: see [`SwapAction::Remove`].
    #[allow(clippy::too_many_arguments)]
    async fn pool_remove(
        &mut self,
        amm_program: AccountId,
        amm_config: AccountId,
        a: AccountId,
        b: AccountId,
        lp_amount: Option<u128>,
        agreed_min_a: Option<u128>,
        agreed_min_b: Option<u128>,
        payer: Option<AccountId>,
        dry_run: bool,
        json: bool,
        amounts: &crate::amounts::Amounts,
    ) -> Result<()> {
        let config = self.read_amm_config(amm_program, amm_config).await?;
        let token_program = config.token_program_id;
        let (pool_id, mut pool) = self.read_amm_pool(amm_program, amm_config, token_program, a, b, amounts).await?;
        pool.liquidity_pool_supply = self.real_lp_supply(token_program, &pool).await;
        let (pa, pb) = (pool.definition_token_a_id, pool.definition_token_b_id);
        let name_a = self.token_label_for(token_program, pa, amounts).await;
        let name_b = self.token_label_for(token_program, pb, amounts).await;
        let (holding_lp, held) = match self.find_lp_account(token_program, pool_id, pool.liquidity_pool_id, true).await? {
            Some((id, Some(held))) if held > 0 => (id, held),
            _ => bail!("this wallet holds no LP tokens of the {name_a}/{name_b} pool"),
        };
        let lp = lp_amount.unwrap_or(held);
        if lp == 0 || lp > held {
            bail!("this wallet holds {held} LP tokens of the {name_a}/{name_b} pool; asked to remove {lp}");
        }
        let unlocked = pool.liquidity_pool_supply.saturating_sub(amm_core::MINIMUM_LIQUIDITY);
        if lp > unlocked {
            bail!("only {unlocked} LP tokens can leave the pool ({} stay locked forever)", amm_core::MINIMUM_LIQUIDITY);
        }
        let out_a = amm_core::mul_div_floor(pool.reserve_a, lp, pool.liquidity_pool_supply);
        let out_b = amm_core::mul_div_floor(pool.reserve_b, lp, pool.liquidity_pool_supply);
        if out_a == 0 || out_b == 0 {
            bail!("that many LP tokens give back nothing of one token: remove more");
        }
        // The minimums the person agreed to (given in their --a/--b order), refused when missed.
        let swapped = pool_order(&pool, a);
        let (agreed_a, agreed_b) = if swapped { (agreed_min_b, agreed_min_a) } else { (agreed_min_a, agreed_min_b) };
        let pick = |agreed: Option<u128>, out: u128, name: &str| -> Result<u128> {
            match agreed {
                None => Ok(one_percent_less(out)),
                Some(0) => bail!("the agreed minimums must be more than 0"),
                Some(min) if out < min => bail!("the pool's price moved: this now gives back {out} base units of {name}, less than the {min} you agreed to; nothing was sent, check again"),
                Some(min) => Ok(min),
            }
        };
        let min_a = pick(agreed_a, out_a, &name_a)?;
        let min_b = pick(agreed_b, out_b, &name_b)?;
        let show_a = amounts.show(pa, out_a, &name_a);
        let show_b = amounts.show(pb, out_b, &name_b);
        let fee_payer = self.checked_payer(payer)?;
        let init_a = match self.find_token_account(pa) {
            Some(id) => self.official_holding_state(token_program, id).await?.is_none(),
            None => true,
        };
        let init_b = match self.find_token_account(pb) {
            Some(id) => self.official_holding_state(token_program, id).await?.is_none(),
            None => true,
        };
        let prep_steps = usize::from(init_a) + usize::from(init_b);
        let fee_plan = self.pool_fee_plan(fee_payer, prep_steps, 153).await;
        if dry_run {
            if json {
                let mut out = serde_json::json!({
                    "dry_run": true,
                    "pool": pool_id.to_string(),
                    "a": pa.to_string(),
                    "b": pb.to_string(),
                    "name_a": name_a,
                    "name_b": name_b,
                    "lp": lp.to_string(),
                    "lp_held": held.to_string(),
                    // What to send back to agree to this plan, in the caller's --a/--b order.
                    "agreed": {
                        "lp": lp.to_string(),
                        "min_a": (if swapped { min_b } else { min_a }).to_string(),
                        "min_b": (if swapped { min_a } else { min_b }).to_string(),
                    },
                    "amount_a": out_a.to_string(),
                    "amount_b": out_b.to_string(),
                    "shown_a": show_a,
                    "shown_b": show_b,
                    "lp_account": format!("Public/{holding_lp}"),
                    "fee_payer": format!("Public/{fee_payer}"),
                });
                if let Some(fp) = &fee_plan {
                    out["fee_about"] = serde_json::json!(fp.about.to_string());
                    out["fee_hold"] = serde_json::json!(fp.hold.to_string());
                    out["fee_payer_balance"] = serde_json::json!(fp.balance.to_string());
                    out["fee_covered"] = serde_json::json!(fp.covered);
                    out["prep_steps"] = serde_json::json!(fp.prep_steps);
                }
                println!("{out}");
            } else {
                println!("dry run: burn {lp} of your {held} LP tokens for about {show_a} and {show_b}");
                if let Some(fp) = &fee_plan {
                    println!("  network fee: about {} LEZ (holds about {} LEZ; Public/{fee_payer} has {} LEZ)", crate::chain::grouped(fp.about), crate::chain::grouped(fp.hold), crate::chain::grouped(fp.balance));
                }
            }
            return Ok(());
        }
        if let Some(reason) = fee_plan.as_ref().and_then(|fp| fp.refusal(fee_payer)) {
            bail!("{reason}");
        }
        let (holding_a, _) = self.ensure_token_account(token_program, pa, fee_payer).await?;
        let (holding_b, _) = self.ensure_token_account(token_program, pb, fee_payer).await?;
        println!("removing {lp} LP tokens from the {name_a}/{name_b} pool {pool_id}");
        let deadline = self.now().await.saturating_add(SWAP_DEADLINE_MS);
        let mentions = liquidity_mentions(amm_program, pool_id, &pool, holding_a, holding_b, holding_lp, false);
        let message = remove_message(holding_a, holding_b, holding_lp, lp, min_a, min_b, deadline);
        let programs = self.pool_programs(amm_program, token_program, Some(pool.twap_oracle_program_id)).await?;
        let (hash, block) = self
            .submit_public_program_call(mentions, message, programs, fee_payer, UNCHECKED_POOL_CYCLES)
            .await?;
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "tx": hash.to_string(),
                    "block": block,
                    "pool": pool_id.to_string(),
                    "lp": lp.to_string(),
                    "amount_a": out_a.to_string(),
                    "amount_b": out_b.to_string(),
                })
            );
        } else {
            println!("removed in block {block}: about {show_a} and {show_b} back");
        }
        Ok(())
    }

    /// `names swap pools`: see [`SwapAction::Pools`].
    async fn pools_list(&self, amm_program: AccountId, amm_config: AccountId, tokens: Vec<AccountId>, json: bool, amounts: &crate::amounts::Amounts) -> Result<()> {
        let mut tokens = tokens;
        tokens.dedup();
        if tokens.len() > 24 {
            bail!("at most 24 tokens at a time");
        }
        let config = self.read_amm_config(amm_program, amm_config).await?;
        let token_program = config.token_program_id;
        let mut found = Vec::new();
        for (i, a) in tokens.iter().enumerate() {
            for b in tokens.iter().skip(i + 1) {
                if a == b {
                    continue;
                }
                let pool_id = amm_core::compute_pool_pda(amm_program, amm_config, *a, *b);
                let state = self.actor_state_of(pool_id, amm_program).await?;
                if state.is_empty() {
                    continue;
                }
                let Ok(amm_core::AmmState::Pool(mut pool)) = borsh::from_slice::<amm_core::AmmState>(&state) else {
                    continue;
                };
                if pool.config_id != amm_config {
                    continue;
                }
                pool.liquidity_pool_supply = self.real_lp_supply(token_program, &pool).await;
                let mine = match self.find_lp_account(token_program, pool_id, pool.liquidity_pool_id, false).await? {
                    Some((id, Some(held))) => Some((id, held)),
                    _ => None,
                };
                found.push((pool_id, pool, mine));
            }
        }
        if json {
            let rows: Vec<serde_json::Value> = found
                .iter()
                .map(|(pool_id, pool, mine)| {
                    serde_json::json!({
                        "pool": pool_id.to_string(),
                        "a": pool.definition_token_a_id.to_string(),
                        "b": pool.definition_token_b_id.to_string(),
                        "reserve_a": pool.reserve_a.to_string(),
                        "reserve_b": pool.reserve_b.to_string(),
                        "lp_definition": pool.liquidity_pool_id.to_string(),
                        "lp_supply": pool.liquidity_pool_supply.to_string(),
                        "swap_fee_bps": pool.swap_fee_bps.to_string(),
                        "lp_account": mine.map(|(id, _)| format!("Public/{id}")),
                        "lp_held": mine.map(|(_, held)| held.to_string()),
                    })
                })
                .collect();
            println!("{}", serde_json::json!({ "pools": rows }));
            return Ok(());
        }
        if found.is_empty() {
            println!("no pools among these tokens");
        }
        for (pool_id, pool, mine) in &found {
            let (a, b) = (pool.definition_token_a_id, pool.definition_token_b_id);
            let name_a = self.token_label_for(token_program, a, amounts).await;
            let name_b = self.token_label_for(token_program, b, amounts).await;
            println!(
                "{name_a}/{name_b}  {pool_id}  reserves {} / {}{}",
                amounts.show(a, pool.reserve_a, &name_a),
                amounts.show(b, pool.reserve_b, &name_b),
                mine.map(|(_, held)| format!("  yours: {held} of {} LP", pool.liquidity_pool_supply)).unwrap_or_default()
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

    // Names 0.23.3: pool creation.
    #[test]
    fn pool_start_needs_two_deposits_over_the_lock() {
        assert!(pool_start_checks(0, 5_000).is_err());
        assert!(pool_start_checks(1_000, 1_000).is_err(), "isqrt(1000*1000) = 1000 is not over the lock");
        assert_eq!(pool_start_checks(10_000, 10_000).unwrap(), 10_000);
        assert_eq!(pool_start_checks(10_000, 10_000_000_000_000_000_000_000).unwrap(), amm_core::isqrt_product(10_000, 10_000_000_000_000_000_000_000));
    }

    #[test]
    fn new_pool_message_round_trips_and_mentions_every_account() {
        let (amm, config, token, oracle) = (id(1), id(2), id(3), id(4));
        let (a, b, ha, hb, hlp) = (id(5), id(6), id(7), id(8), id(9));
        let bytes = new_pool_message(config, a, b, ha, hb, hlp, 10_000, 20_000, 77);
        match borsh::from_slice::<amm_core::Message>(&bytes).unwrap() {
            amm_core::Message::NewDefinition { config: c, definition_token_a_id, definition_token_b_id, user_holding_a, user_holding_b, user_holding_lp, token_a_amount, token_b_amount, deadline } => {
                assert_eq!((c, definition_token_a_id, definition_token_b_id), (config, a, b));
                assert_eq!((user_holding_a, user_holding_b, user_holding_lp), (ha, hb, hlp));
                assert_eq!((token_a_amount, token_b_amount, deadline), (10_000, 20_000, 77));
            }
            other => panic!("not NewDefinition: {other:?}"),
        }
        let mentions = new_pool_mentions(amm, config, token, oracle, a, b, ha, hb, hlp);
        assert_eq!(mentions.len(), 15);
        let pool = amm_core::compute_pool_pda(amm, config, a, b);
        let ids: Vec<AccountId> = mentions.iter().map(|m| m.identity.account_id()).collect();
        assert_eq!(ids[0], config, "rooted at config@amm");
        assert_eq!(ids[1], pool);
        for want in [
            amm_core::compute_vault_pda(amm, pool, a),
            amm_core::compute_vault_pda(amm, pool, b),
            amm_core::compute_protocol_fee_pda(amm, config, a),
            amm_core::compute_protocol_fee_pda(amm, config, b),
            amm_core::compute_liquidity_token_pda(amm, pool),
            amm_core::compute_lp_lock_holding_pda(amm, pool),
            ha,
            hb,
            hlp,
            a,
            b,
        ] {
            assert!(ids.contains(&want), "missing {want}");
        }
        let signers: Vec<AccountId> = mentions.iter().filter(|m| m.authorizes && m.identity.public_account_id().is_some() && !matches!(m.identity, AccountIdentity::PublicPda { .. })).map(|m| m.identity.account_id()).collect();
        assert_eq!(signers, vec![ha, hb, hlp], "the two deposits and the fresh LP holding sign");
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

    #[test]
    fn pool_fee_need_computes_unchecked_hold_and_refusal_formats_with_commas() {
        let quote = sequencer_service_rpc::FeeStateQuote {
            height: 16150,
            base_fee_exec: 8,
            base_fee_stor: 8,
            next_base_fee_exec_floor: 8,
            next_base_fee_exec_ceiling: 9,
            next_base_fee_stor_floor: 8,
            next_base_fee_stor_ceiling: 9,
            max_gas_exec: fee_core::market::MAX_GAS_EXEC,
            max_gas_stor: fee_core::market::MAX_GAS_STOR,
        };
        let (_, hold0) = pool_fee_need(&quote, 0, 153, false);
        assert_eq!(hold0, 37_810_377);
        let (about1, hold1) = pool_fee_need(&quote, 1, 153, false);
        assert!(hold1 > hold0 && about1 < hold1);
        let plan = PoolFeePlan { about: about1, hold: hold1, balance: 35_007_011, covered: false, prep_steps: 1 };
        let msg = plan.refusal(AccountId::new([1; 32])).expect("refusal");
        assert!(msg.contains("35,007,011 LEZ") && msg.contains("nothing was sent"), "{msg}");
    }

    #[test]
    fn min_input_for_output_finds_exact_minimum_and_formats_in_tokens() {
        let reserve_in: u128 = 100_000_000_000_000_000_000; // 100 TKNB (18 dec)
        let reserve_out: u128 = 50; // 50 wLEZ (0 dec)
        let min_in = min_input_for_output(reserve_in, reserve_out, 30).expect("min_in");
        assert_eq!(amm_core::swap_exact_in_amounts(min_in - 1, reserve_in, reserve_out, 30).1, 0);
        assert!(amm_core::swap_exact_in_amounts(min_in, reserve_in, reserve_out, 30).1 >= 1);
        let tknb = AccountId::new([1; 32]);
        let wlez = AccountId::new([2; 32]);
        let amounts = crate::amounts::Amounts::new(vec![
            crate::network::KnownToken { symbol: "TKNB".into(), name: "Token B".into(), definition: tknb.to_string(), decimals: 18 },
            crate::network::KnownToken { symbol: "wLEZ".into(), name: "wLEZ".into(), definition: wlez.to_string(), decimals: 0 },
        ]);
        assert_eq!(clean_token_amount(&amounts, tknb, 1_000_000_000_000_000_000, "TKNB"), "1 TKNB");
        assert_eq!(clean_token_amount(&amounts, wlez, 1, "wLEZ"), "1 wLEZ");
        assert!(min_input_shown(&amounts, tknb, min_in, "TKNB").ends_with(" TKNB"));
    }
}
