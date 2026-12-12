//! The Names app's Swap screen (Names 0.22, extended in 0.23): Logos's AMM, through the bundled
//! names tool's `names swap quote` and `names swap`. Offers the network profile's tokens plus any
//! token the person added with "Add a token" (`tokens-added.json`), each once: symbol, name and
//! decimals come from the profile when listed, else from the on-chain token definition (reusing
//! Assets' cache). Decimals are never guessed: when unknown (`None`), amounts are read and shown
//! in base units and said so. All amount maths is here, in u128: QML has no BigInt and 18-decimal
//! amounts pass 2^53.

use serde_json::{json, Value};

use crate::profile::KnownToken;
use crate::registry;

/// The slippage a quote's "at least" allows (1%), as the names tool's default.
pub const SLIPPAGE_BPS: u128 = 100;
const BPS: u128 = 10_000;

/// A token Swap can trade: either one listed by the network profile (known `decimals`) or one
/// the person added with "Add a token" (`decimals: None` when the chain stores no decimals).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapToken {
    pub symbol: String,
    pub name: String,
    pub definition: String,
    /// Decimal places when known (from the profile, or an explicit definition field); `None`
    /// means decimals can't be read, so amounts stay in base units.
    pub decimals: Option<u8>,
}

impl SwapToken {
    pub fn from_known(token: &KnownToken) -> Self {
        Self {
            symbol: token.symbol.clone(),
            name: token.name.clone(),
            definition: token.definition.clone(),
            decimals: Some(token.decimals),
        }
    }
}

/// A profile token, by its definition's account ID; refused for any other.
pub fn known<'a>(tokens: &'a [KnownToken], definition: &str) -> Result<&'a KnownToken, String> {
    let id = registry::parse_account(definition.trim()).map_err(|_| "choose a token from the list".to_owned())?;
    let text = registry::account_text(&id);
    tokens
        .iter()
        .find(|token| registry::parse_account(token.definition.trim()).ok().map(|known| registry::account_text(&known)) == Some(text.clone()))
        .ok_or_else(|| "Swap offers only the network's own tokens".to_owned())
}

/// Resolves a token for Swap from the network profile's tokens plus the tokens added with "Add a
/// token" (`tokens_added`, current token program only: `older != true`). Profile metadata wins
/// when listed (never duplicated); otherwise uses the added token's definition name (or Assets'
/// cached on-chain name via `cached_name`), with `decimals: None` when unknown.
pub fn resolve(
    profile: &[KnownToken],
    added: &[Value],
    definition: &str,
    cached_name: impl FnOnce(&registry::AccountId) -> Option<String>,
) -> Result<SwapToken, String> {
    let id = registry::parse_account(definition.trim()).map_err(|_| "choose a token from the list".to_owned())?;
    let text = registry::account_text(&id);
    if let Some(token) = profile
        .iter()
        .find(|token| registry::parse_account(token.definition.trim()).ok().map(|known| registry::account_text(&known)) == Some(text.clone()))
    {
        return Ok(SwapToken {
            symbol: token.symbol.clone(),
            name: token.name.clone(),
            definition: text,
            decimals: Some(token.decimals),
        });
    }
    if let Some(entry) = added.iter().find(|entry| {
        entry["older"] != true
            && entry["definition"]
                .as_str()
                .and_then(|d| registry::parse_account(d.trim()).ok())
                .map(|a| registry::account_text(&a))
                == Some(text.clone())
    }) {
        let from_entry = entry["name"].as_str().map(|s| crate::text::clean_remote(s.trim(), 24)).filter(|s| !s.is_empty());
        let from_cache = || cached_name(&id).map(|s| crate::text::clean_remote(s.trim(), 24)).filter(|s| !s.is_empty());
        let label = from_entry.or_else(from_cache).unwrap_or_else(|| format!("token {}", crate::provider::short(&text)));
        let decimals = entry["decimals"].as_u64().filter(|d| *d <= 38).map(|d| d as u8);
        return Ok(SwapToken { symbol: label.clone(), name: label, definition: text, decimals });
    }
    Err("Swap offers the network's tokens and tokens you added with Add a token".to_owned())
}

/// A typed whole amount ("1.5", "1,000", "0.25") in base units with `decimals`. Refuses signs,
/// exponents, more fraction digits than the token has, zero and anything past u128.
pub fn base_units(text: &str, decimals: u8) -> Result<u128, String> {
    let typed: String = text.trim().chars().filter(|c| *c != ',' && *c != '_' && *c != ' ').collect();
    if typed.is_empty() {
        return Err("type an amount".to_owned());
    }
    let (whole, fraction) = typed.split_once('.').unwrap_or((typed.as_str(), ""));
    if whole.is_empty() && fraction.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return Err("an amount is written in digits, like 1.5".to_owned());
    }
    if fraction.len() > usize::from(decimals) {
        return Err(format!("this token has {decimals} decimal places at most"));
    }
    let digits = format!("{whole}{fraction:0<width$}", width = usize::from(decimals));
    let digits = digits.trim_start_matches('0');
    let base = if digits.is_empty() { 0 } else { digits.parse::<u128>().map_err(|_| "that amount is too large".to_owned())? };
    if base == 0 {
        return Err("the amount must be more than 0".to_owned());
    }
    Ok(base)
}

/// A typed Swap amount when `decimals` may be unknown (`None`): uses [`base_units`] when decimals
/// are known, and accepts only whole-integer base units (refusing decimal points) when unknown.
pub fn base_units_opt(text: &str, decimals: Option<u8>) -> Result<u128, String> {
    match decimals {
        Some(places) => base_units(text, places),
        None => {
            let typed: String = text.trim().chars().filter(|c| *c != ',' && *c != '_' && *c != ' ').collect();
            if typed.is_empty() {
                return Err("type an amount in base units".to_owned());
            }
            if typed.contains('.') {
                return Err("enter a whole number of base units: this token's decimals aren't known".to_owned());
            }
            if !typed.bytes().all(|b| b.is_ascii_digit()) {
                return Err("enter a whole number of base units, like 1000".to_owned());
            }
            let digits = typed.trim_start_matches('0');
            let base = if digits.is_empty() { 0 } else { digits.parse::<u128>().map_err(|_| "that amount is too large".to_owned())? };
            if base == 0 {
                return Err("the amount must be more than 0".to_owned());
            }
            Ok(base)
        }
    }
}

fn grouped_digits(whole: &str) -> String {
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped
}

fn token_label(token: &SwapToken) -> String {
    let sym = crate::text::clean_text(&token.symbol, 24);
    if !sym.is_empty() {
        return sym;
    }
    let name = crate::text::clean_text(&token.name, 24);
    if !name.is_empty() {
        return name;
    }
    format!("token {}", crate::provider::short(&token.definition))
}

/// Base units as whole tokens: "1,234.5 TKNA" (integer part grouped, no trailing zeros).
pub fn shown(base: u128, token: &KnownToken) -> String {
    shown_token(base, &SwapToken::from_known(token))
}

/// Base units for a [`SwapToken`]: whole tokens ("1,234.5 TKNA") when `decimals` is known, or
/// grouped base units ("1,234 base units of Pepe") when decimals aren't known.
pub fn shown_token(base: u128, token: &SwapToken) -> String {
    let digits = base.to_string();
    let label = token_label(token);
    let Some(decimals) = token.decimals else {
        let grouped = grouped_digits(&digits);
        let unit = if base == 1 { "base unit" } else { "base units" };
        return format!("{grouped} {unit} of {label}");
    };
    let places = usize::from(decimals);
    let (whole, fraction) = if digits.len() > places {
        let (w, f) = digits.split_at(digits.len() - places);
        (w.to_owned(), f.to_owned())
    } else {
        ("0".to_owned(), format!("{digits:0>places$}"))
    };
    let grouped = grouped_digits(&whole);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() { format!("{grouped} {label}") } else { format!("{grouped}.{fraction} {label}") }
}

/// The least output a quote allows: `amount_out` less `bps`, floored, at least 1 (as the names
/// tool's `min_amount_out_for_slippage`, without overflow).
pub fn min_out(amount_out: u128, bps: u128) -> u128 {
    let keep = BPS - bps.min(BPS - 1);
    ((amount_out / BPS) * keep + (amount_out % BPS) * keep / BPS).max(1)
}

/// `names swap quote --json` for `base` units of `from` into `to`.
pub fn quote_args(from: &SwapToken, to: &SwapToken, base: u128) -> Result<Vec<String>, String> {
    let (from, to) = pair(from, to)?;
    Ok(vec!["swap".into(), "quote".into(), format!("--from={from}"), format!("--to={to}"), format!("--amount={base}"), "--json".into()])
}

/// `names swap --json` from the account holding `from` (`input`) into `output`, signing exactly the
/// `min` the person saw. An empty `input` pays from the tokens received at the main account's
/// receive address (its ATA): the names tool moves them to the token's own account first.
pub fn swap_args(from: &SwapToken, to: &SwapToken, base: u128, input: &str, output: &str, min: u128) -> Result<Vec<String>, String> {
    let (from_id, to_id) = pair(from, to)?;
    let account = |text: &str, what: &str| -> Result<String, String> {
        let text = text.trim();
        if text.starts_with("Private/") {
            return Err(format!("the {what} account is public: swaps run on public accounts"));
        }
        let id = registry::parse_account(text.strip_prefix("Public/").unwrap_or(text)).map_err(|_| format!("the {what} account is written Public/<id>"))?;
        Ok(registry::account_text(&id))
    };
    let input = if input.trim().is_empty() { String::new() } else { account(input, "paying")? };
    let mut args = vec!["swap".into(), format!("--from={from_id}"), format!("--to={to_id}"), format!("--amount={base}")];
    if !input.is_empty() {
        args.push(format!("--input-account={input}"));
    }
    if !output.trim().is_empty() {
        let output = account(output, "receiving")?;
        if output == input {
            return Err("the paying and receiving accounts must differ: an account holds only one token".to_owned());
        }
        args.push(format!("--output-account={output}"));
    }
    if min == 0 {
        return Err("get a quote first".to_owned());
    }
    args.extend([format!("--min-out={min}"), "--json".into()]);
    Ok(args)
}

fn pair(from: &SwapToken, to: &SwapToken) -> Result<(String, String), String> {
    let from_id = registry::parse_account(from.definition.trim()).map_err(|_| "that token has no valid ID".to_owned())?;
    let to_id = registry::parse_account(to.definition.trim()).map_err(|_| "that token has no valid ID".to_owned())?;
    if from_id == to_id {
        return Err("choose two different tokens".to_owned());
    }
    Ok((registry::account_text(&from_id), registry::account_text(&to_id)))
}

/// Plain message when no AMM pool exists for `from` and `to`.
pub fn no_pool_message(from: &SwapToken, to: &SwapToken) -> String {
    format!("There's no pool for {} and {} yet.", token_label(from), token_label(to))
}

/// Maps a `names swap quote` failure: any missing-pool answer becomes
/// `"There's no pool for <A> and <B> yet."`.
pub fn quote_error(err: String, from: &SwapToken, to: &SwapToken) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("no amm pool exists") || lower.contains("there's no pool for ") || lower.contains("no pool for ") || lower.contains("pool does not exist") {
        return no_pool_message(from, to);
    }
    err
}

fn digits(value: &Value) -> Option<u128> {
    value.as_str().filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).and_then(|text| text.parse().ok())
}

fn named_from_answer(token: &SwapToken, answer_name: &Value) -> SwapToken {
    if !token.symbol.starts_with("token ") {
        return token.clone();
    }
    let Some(raw) = answer_name.as_str().map(|s| crate::text::clean_remote(s.trim(), 24)).filter(|s| !s.is_empty()) else {
        return token.clone();
    };
    SwapToken { symbol: raw.clone(), name: raw, ..token.clone() }
}

/// What the Swap screen shows from the names tool's quote: base strings to send back and display
/// strings to show; `min` is what the swap will sign.
pub fn quote_view(answer: &Value, from: &SwapToken, to: &SwapToken, base: u128) -> Result<Value, String> {
    let out = digits(&answer["amount_out"]).filter(|out| *out > 0).ok_or("the quote gives no output amount")?;
    let fee = digits(&answer["fee"]).unwrap_or(0);
    let min = min_out(out, SLIPPAGE_BPS);
    let impact = answer["price_impact_bps"].as_u64().unwrap_or(0);
    let from = named_from_answer(from, &answer["token_in_name"]);
    let to = named_from_answer(to, &answer["token_out_name"]);
    Ok(json!({
        "from": from.definition, "to": to.definition,
        "amount": base.to_string(), "amount_out": out.to_string(), "min_out": min.to_string(),
        "pay_shown": shown_token(base, &from), "get_shown": shown_token(out, &to), "min_shown": shown_token(min, &to),
        "fee_shown": shown_token(fee, &from),
        "impact_shown": format!("{}.{:02}%", impact / 100, impact % 100),
        "impact_high": impact >= 500,
        "slippage_shown": "1%",
        "from_decimals": from.decimals,
        "to_decimals": to.decimals,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(symbol: &str, byte: u8, decimals: u8) -> KnownToken {
        KnownToken { symbol: symbol.into(), name: symbol.into(), definition: registry::account_text(&[byte; 32]), decimals }
    }

    fn swap_tok(symbol: &str, byte: u8, decimals: Option<u8>) -> SwapToken {
        SwapToken { symbol: symbol.into(), name: symbol.into(), definition: registry::account_text(&[byte; 32]), decimals }
    }

    #[test]
    fn whole_amounts_become_base_units_and_back() {
        assert_eq!(base_units("1.5", 18), Ok(1_500_000_000_000_000_000));
        assert_eq!(base_units("1,000", 2), Ok(100_000));
        assert_eq!(base_units(".25", 2), Ok(25));
        assert_eq!(base_units("7", 0), Ok(7));
        for bad in ["", "0", "0.0", "-1", "1e3", "1.2.3", "abc", "1.234"] {
            assert!(base_units(bad, 2).is_err(), "{bad}");
        }
        assert!(base_units("999999999999999999999999", 18).is_err(), "past u128");
        let t = token("TKNA", 1, 18);
        assert_eq!(shown(1_500_000_000_000_000_000, &t), "1.5 TKNA");
        assert_eq!(shown(1_234_000_000_000_000_000_000, &t), "1,234 TKNA");
        assert_eq!(shown(1, &t), "0.000000000000000001 TKNA");
        assert_eq!(shown(5, &token("X", 2, 0)), "5 X");
    }

    #[test]
    fn unknown_decimals_stay_in_base_units_and_never_guess() {
        assert_eq!(base_units_opt("1,500", None), Ok(1_500));
        assert_eq!(base_units_opt("42", None), Ok(42));
        assert!(base_units_opt("1.5", None).unwrap_err().contains("base units"));
        assert!(base_units_opt("0", None).is_err());
        assert!(base_units_opt("", None).is_err());
        assert!(base_units_opt("-5", None).is_err());
        let added = swap_tok("Acorn", 9, None);
        assert_eq!(shown_token(1_500, &added), "1,500 base units of Acorn");
        assert_eq!(shown_token(1, &added), "1 base unit of Acorn");
    }

    #[test]
    fn resolve_merges_profile_and_added_without_duplicates_or_legacy() {
        let a = token("TKNA", 1, 18);
        let added_def = registry::account_text(&[3; 32]);
        let legacy_def = registry::account_text(&[4; 32]);
        let unnamed_def = registry::account_text(&[5; 32]);
        let added = vec![
            json!({ "definition": a.definition, "name": "Ignored", "account": "Public/A", "older": false }),
            json!({ "definition": added_def, "name": "Acorn", "account": "Public/B", "older": false }),
            json!({ "definition": legacy_def, "name": "OldTok", "account": "Public/C", "older": true }),
            json!({ "definition": unnamed_def, "name": null, "account": "Public/D", "older": false }),
        ];
        // Profile wins over added when both list the same definition.
        let r_prof = resolve(&[a.clone()], &added, &a.definition, |_| None).unwrap();
        assert_eq!((r_prof.symbol.as_str(), r_prof.decimals), ("TKNA", Some(18)));
        // Added token resolves with its definition name and unknown decimals (None).
        let r_added = resolve(&[a.clone()], &added, &added_def, |_| None).unwrap();
        assert_eq!((r_added.symbol.as_str(), r_added.decimals), ("Acorn", None));
        // Added token with null name reuses Assets' cached on-chain name.
        let r_cached = resolve(&[a.clone()], &added, &unnamed_def, |_| Some("Mint".into())).unwrap();
        assert_eq!((r_cached.symbol.as_str(), r_cached.decimals), ("Mint", None));
        // Legacy token program entries and unlisted tokens are refused.
        assert!(resolve(&[a.clone()], &added, &legacy_def, |_| None).is_err());
        assert!(resolve(&[a], &added, &registry::account_text(&[6; 32]), |_| None).is_err());
    }

    #[test]
    fn the_minimum_matches_the_tool_and_never_overflows() {
        assert_eq!(min_out(10_000, 100), 9_900);
        assert_eq!(min_out(1, 100), 1);
        assert_eq!(min_out(u128::MAX, 100), u128::MAX / 10_000 * 9_900 + (u128::MAX % 10_000) * 9_900 / 10_000);
    }

    #[test]
    fn the_tool_is_asked_exactly_what_the_person_saw() {
        let (a, b) = (swap_tok("TKNA", 1, Some(18)), swap_tok("TKNB", 2, Some(18)));
        let q = quote_args(&a, &b, 5).unwrap();
        assert_eq!(q[..2], ["swap".to_owned(), "quote".to_owned()]);
        assert!(quote_args(&a, &a, 5).is_err());
        let input = format!("Public/{}", registry::account_text(&[7; 32]));
        let output = format!("Public/{}", registry::account_text(&[8; 32]));
        let args = swap_args(&a, &b, 5, &input, &output, 4).unwrap();
        assert!(args.contains(&"--min-out=4".to_owned()) && args.contains(&"--json".to_owned()));
        assert!(args.iter().any(|arg| arg.starts_with("--output-account=")));
        assert!(swap_args(&a, &b, 5, &input, "", 4).unwrap().iter().all(|arg| !arg.starts_with("--output-account=")));
        assert!(swap_args(&a, &b, 5, &input, &input, 4).is_err());
        assert!(swap_args(&a, &b, 5, "Private/abc", "", 4).unwrap_err().contains("public"));
        assert!(swap_args(&a, &b, 5, &input, "", 0).is_err());
        let from_ata = swap_args(&a, &b, 5, "", &output, 4).unwrap();
        assert!(from_ata.iter().all(|arg| !arg.starts_with("--input-account=")), "the receive address: no input account");
    }

    #[test]
    fn a_quote_is_shown_in_whole_tokens_or_base_units_and_missing_pool_is_plain() {
        let (a, b) = (token("TKNA", 1, 18), token("TKNB", 2, 18));
        let (sa, sb) = (SwapToken::from_known(&a), SwapToken::from_known(&b));
        let answer = json!({ "amount_out": "2000000000000000000", "fee": "3000000000000000", "price_impact_bps": 12 });
        let view = quote_view(&answer, &sa, &sb, 1_000_000_000_000_000_000).unwrap();
        assert_eq!(view["pay_shown"], "1 TKNA");
        assert_eq!(view["get_shown"], "2 TKNB");
        assert_eq!(view["min_shown"], "1.98 TKNB");
        assert_eq!(view["min_out"], "1980000000000000000");
        assert_eq!(view["fee_shown"], "0.003 TKNA");
        assert_eq!(view["impact_shown"], "0.12%");
        assert_eq!(view["from_decimals"], 18);
        assert_eq!(view["to_decimals"], 18);
        assert!(quote_view(&json!({ "amount_out": "0" }), &sa, &sb, 1).is_err());
        assert!(known(&[a.clone()], &b.definition).is_err());
        assert_eq!(known(&[a.clone()], &a.definition).unwrap().symbol, "TKNA");

        // Added tokens with unknown decimals show base units explicitly.
        let (c, d) = (swap_tok("Acorn", 9, None), swap_tok("Mint", 10, None));
        let added_answer = json!({ "amount_out": "2000", "fee": "3", "price_impact_bps": 25 });
        let added_view = quote_view(&added_answer, &c, &d, 1_000).unwrap();
        assert_eq!(added_view["pay_shown"], "1,000 base units of Acorn");
        assert_eq!(added_view["get_shown"], "2,000 base units of Mint");
        assert_eq!(added_view["min_shown"], "1,980 base units of Mint");
        assert_eq!(added_view["fee_shown"], "3 base units of Acorn");
        assert!(added_view["from_decimals"].is_null() && added_view["to_decimals"].is_null());

        // Missing pool translates cleanly to the plain message.
        assert_eq!(
            quote_error("no AMM pool exists for X / Y under config Z (pool P)".into(), &c, &sa),
            "There's no pool for Acorn and TKNA yet."
        );
        assert_eq!(quote_error("pool 9xQ has zero liquidity".into(), &c, &sa), "pool 9xQ has zero liquidity");
    }
}
