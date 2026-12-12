//! The Names app's Swap screen (Names 0.22): Logos's AMM, through the bundled names tool's
//! `names swap quote` and `names swap`. Only tokens the network profile lists (`profile::tokens`)
//! are offered, so every amount is read and shown in whole tokens with the profile's decimals.
//! All amount maths is here, in u128: QML has no BigInt and 18-decimal amounts pass 2^53.

use serde_json::{json, Value};

use crate::profile::KnownToken;
use crate::registry;

/// The slippage a quote's "at least" allows (1%), as the names tool's default.
pub const SLIPPAGE_BPS: u128 = 100;
const BPS: u128 = 10_000;

/// A profile token, by its definition's account ID; refused for any other.
pub fn known<'a>(tokens: &'a [KnownToken], definition: &str) -> Result<&'a KnownToken, String> {
    let id = registry::parse_account(definition.trim()).map_err(|_| "choose a token from the list".to_owned())?;
    let text = registry::account_text(&id);
    tokens
        .iter()
        .find(|token| registry::parse_account(token.definition.trim()).ok().map(|known| registry::account_text(&known)) == Some(text.clone()))
        .ok_or_else(|| "Swap offers only the network's own tokens".to_owned())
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

/// Base units as whole tokens: "1,234.5 TKNA" (integer part grouped, no trailing zeros).
pub fn shown(base: u128, token: &KnownToken) -> String {
    let digits = base.to_string();
    let places = usize::from(token.decimals);
    let (whole, fraction) = if digits.len() > places {
        let (w, f) = digits.split_at(digits.len() - places);
        (w.to_owned(), f.to_owned())
    } else {
        ("0".to_owned(), format!("{digits:0>places$}"))
    };
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let fraction = fraction.trim_end_matches('0');
    let symbol = crate::text::clean_text(&token.symbol, 16);
    if fraction.is_empty() { format!("{grouped} {symbol}") } else { format!("{grouped}.{fraction} {symbol}") }
}

/// The least output a quote allows: `amount_out` less `bps`, floored, at least 1 (as the names
/// tool's `min_amount_out_for_slippage`, without overflow).
pub fn min_out(amount_out: u128, bps: u128) -> u128 {
    let keep = BPS - bps.min(BPS - 1);
    ((amount_out / BPS) * keep + (amount_out % BPS) * keep / BPS).max(1)
}

/// `names swap quote --json` for `base` units of `from` into `to`.
pub fn quote_args(from: &KnownToken, to: &KnownToken, base: u128) -> Result<Vec<String>, String> {
    let (from, to) = pair(from, to)?;
    Ok(vec!["swap".into(), "quote".into(), format!("--from={from}"), format!("--to={to}"), format!("--amount={base}"), "--json".into()])
}

/// `names swap --json` from the account holding `from` (`input`) into `output`, signing exactly the
/// `min` the person saw. An empty `input` pays from the tokens received at the main account's
/// receive address (its ATA): the names tool moves them to the token's own account first.
pub fn swap_args(from: &KnownToken, to: &KnownToken, base: u128, input: &str, output: &str, min: u128) -> Result<Vec<String>, String> {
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

fn pair(from: &KnownToken, to: &KnownToken) -> Result<(String, String), String> {
    let from_id = registry::parse_account(from.definition.trim()).map_err(|_| "the profile's token has no valid ID".to_owned())?;
    let to_id = registry::parse_account(to.definition.trim()).map_err(|_| "the profile's token has no valid ID".to_owned())?;
    if from_id == to_id {
        return Err("choose two different tokens".to_owned());
    }
    Ok((registry::account_text(&from_id), registry::account_text(&to_id)))
}

fn digits(value: &Value) -> Option<u128> {
    value.as_str().filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).and_then(|text| text.parse().ok())
}

/// What the Swap screen shows from the names tool's quote: base strings to send back and display
/// strings to show; `min` is what the swap will sign.
pub fn quote_view(answer: &Value, from: &KnownToken, to: &KnownToken, base: u128) -> Result<Value, String> {
    let out = digits(&answer["amount_out"]).filter(|out| *out > 0).ok_or("the quote gives no output amount")?;
    let fee = digits(&answer["fee"]).unwrap_or(0);
    let min = min_out(out, SLIPPAGE_BPS);
    let impact = answer["price_impact_bps"].as_u64().unwrap_or(0);
    Ok(json!({
        "from": from.definition, "to": to.definition,
        "amount": base.to_string(), "amount_out": out.to_string(), "min_out": min.to_string(),
        "pay_shown": shown(base, from), "get_shown": shown(out, to), "min_shown": shown(min, to),
        "fee_shown": shown(fee, from),
        "impact_shown": format!("{}.{:02}%", impact / 100, impact % 100),
        "impact_high": impact >= 500,
        "slippage_shown": "1%",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(symbol: &str, byte: u8, decimals: u8) -> KnownToken {
        KnownToken { symbol: symbol.into(), name: symbol.into(), definition: registry::account_text(&[byte; 32]), decimals }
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
    fn the_minimum_matches_the_tool_and_never_overflows() {
        assert_eq!(min_out(10_000, 100), 9_900);
        assert_eq!(min_out(1, 100), 1);
        assert_eq!(min_out(u128::MAX, 100), u128::MAX / 10_000 * 9_900 + (u128::MAX % 10_000) * 9_900 / 10_000);
    }

    #[test]
    fn the_tool_is_asked_exactly_what_the_person_saw() {
        let (a, b) = (token("TKNA", 1, 18), token("TKNB", 2, 18));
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
    fn a_quote_is_shown_in_whole_tokens() {
        let (a, b) = (token("TKNA", 1, 18), token("TKNB", 2, 18));
        let answer = json!({ "amount_out": "2000000000000000000", "fee": "3000000000000000", "price_impact_bps": 12 });
        let view = quote_view(&answer, &a, &b, 1_000_000_000_000_000_000).unwrap();
        assert_eq!(view["pay_shown"], "1 TKNA");
        assert_eq!(view["get_shown"], "2 TKNB");
        assert_eq!(view["min_shown"], "1.98 TKNB");
        assert_eq!(view["min_out"], "1980000000000000000");
        assert_eq!(view["fee_shown"], "0.003 TKNA");
        assert_eq!(view["impact_shown"], "0.12%");
        assert!(quote_view(&json!({ "amount_out": "0" }), &a, &b, 1).is_err());
        assert!(known(&[a.clone()], &b.definition).is_err());
        assert_eq!(known(&[a.clone()], &a.definition).unwrap().symbol, "TKNA");
    }
}
