//! Token amounts for people. Logos's token program stores no decimals: an amount is a whole
//! number of base units, and `1000000000000000000` is one token only if everyone agrees on 18.
//! The network profile's `tokens` list (Logos's AMM registry shape) gives that scale for the
//! tokens it knows; for those, amounts are shown as whole tokens with the base units beside them
//! ("1.5 TKNA (1500000000000000000 base units)"), so a slip by a factor of 10^18 is visible.
//! Amounts are still typed in base units: the meaning of a command line never depends on a list.

use lee_core::account::AccountId;

use crate::network::KnownToken;

/// `amount` base units as whole tokens at `decimals`, without trailing zeros: `1.5`, `0.000001`, `42`.
pub fn whole(amount: u128, decimals: u8) -> String {
    let digits = amount.to_string();
    let decimals = usize::from(decimals);
    if decimals == 0 {
        return digits;
    }
    let (int, fraction) = if digits.len() > decimals {
        let (int, fraction) = digits.split_at(digits.len() - decimals);
        (int.to_owned(), fraction.to_owned())
    } else {
        ("0".to_owned(), format!("{digits:0>decimals$}"))
    };
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() { int } else { format!("{int}.{fraction}") }
}

/// Like [`whole`], with thousands separators on the integer part: `10000` -> `10,000`, `1234.5` -> `1,234.5`.
pub fn whole_grouped(amount: u128, decimals: u8) -> String {
    let raw = whole(amount, decimals);
    match raw.split_once('.') {
        Some((int, frac)) => format!("{}.{frac}", crate::chain::grouped(int.parse::<u128>().unwrap_or(0))),
        None => crate::chain::grouped(raw.parse::<u128>().unwrap_or(0)),
    }
}

/// The tokens this command knows the scale of.
#[derive(Debug, Clone, Default)]
pub struct Amounts {
    known: Vec<KnownToken>,
}

impl Amounts {
    pub fn new(known: Vec<KnownToken>) -> Self {
        Self { known }
    }

    /// The profile's entry for `definition`, if it lists one.
    pub fn known(&self, definition: AccountId) -> Option<&KnownToken> {
        let definition = definition.to_string();
        self.known.iter().find(|token| token.definition == definition)
    }

    /// `amount` of the token `definition` (called `name` when the profile doesn't list it):
    /// "1.5 TKNA (1500000000000000000 base units)", or "1500 base units of Token A".
    pub fn show(&self, definition: AccountId, amount: u128, name: &str) -> String {
        match self.known(definition) {
            Some(token) if token.decimals == 0 => format!("{} {}", crate::chain::grouped(amount), token.symbol),
            Some(token) => format!("{} {} ({amount} base units)", whole_grouped(amount, token.decimals), token.symbol),
            None => format!("{amount} base units of {name}"),
        }
    }

    /// User-facing amount with thousands separators and no `(N base units)` tail:
    /// "999,800 NAMES", "1,000.5 TKNA", or "1,500 base units of Token B".
    pub fn show_plain(&self, definition: AccountId, amount: u128, name: &str) -> String {
        match self.known(definition) {
            Some(token) if token.decimals == 0 => format!("{} {}", crate::chain::grouped(amount), token.symbol),
            Some(token) => format!("{} {}", whole_grouped(amount, token.decimals), token.symbol),
            None => format!("{} base units of {name}", crate::chain::grouped(amount)),
        }
    }

    /// Numeric amount with thousands separators (whole tokens when known, else base units), without a unit suffix.
    pub fn show_number(&self, definition: AccountId, amount: u128) -> String {
        match self.known(definition) {
            Some(token) if token.decimals == 0 => crate::chain::grouped(amount),
            Some(token) => whole_grouped(amount, token.decimals),
            None => crate::chain::grouped(amount),
        }
    }

    /// The JSON fields a client needs to show an amount the same way: `symbol` and `decimals`
    /// for a listed token, nothing otherwise.
    pub fn json_scale(&self, definition: AccountId) -> serde_json::Value {
        match self.known(definition) {
            Some(token) => serde_json::json!({ "symbol": token.symbol, "decimals": token.decimals }),
            None => serde_json::Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(definition: AccountId, decimals: u8) -> KnownToken {
        KnownToken { symbol: "TKNA".to_owned(), name: "Token A".to_owned(), definition: definition.to_string(), decimals }
    }

    #[test]
    fn whole_tokens_from_base_units() {
        assert_eq!(whole(1_500_000_000_000_000_000, 18), "1.5");
        assert_eq!(whole(1_000_000_000_000_000_000, 18), "1");
        assert_eq!(whole(993_040_382_903_138_338, 18), "0.993040382903138338");
        assert_eq!(whole(1, 18), "0.000000000000000001");
        assert_eq!(whole(0, 18), "0");
        assert_eq!(whole(10_000_000_000_000_000_000_000, 18), "10000");
        assert_eq!(whole(1234, 0), "1234");
        assert_eq!(whole(u128::MAX, 38), "3.40282366920938463463374607431768211455");
    }

    #[test]
    fn a_listed_token_shows_whole_tokens_beside_base_units() {
        let listed = AccountId::new([1; 32]);
        let unlisted = AccountId::new([2; 32]);
        let amounts = Amounts::new(vec![token(listed, 18)]);
        assert_eq!(amounts.show(listed, 1_500_000_000_000_000_000, "ignored"), "1.5 TKNA (1500000000000000000 base units)");
        assert_eq!(amounts.show(unlisted, 1500, "Token B"), "1500 base units of Token B");
        let wlez = AccountId::new([3; 32]);
        let with_wlez = Amounts::new(vec![KnownToken { symbol: "wLEZ".to_owned(), name: "wLEZ".to_owned(), definition: wlez.to_string(), decimals: 0 }]);
        assert_eq!(with_wlez.show(wlez, 1, "wLEZ"), "1 wLEZ");
        assert_eq!(with_wlez.show(wlez, 1234, "wLEZ"), "1,234 wLEZ");
        assert_eq!(whole_grouped(10_000_500_000_000_000_000_000, 18), "10,000.5");
        assert_eq!(amounts.show_plain(listed, 10_000_500_000_000_000_000_000, "ignored"), "10,000.5 TKNA");
        assert_eq!(amounts.show_plain(unlisted, 999_800, "Token B"), "999,800 base units of Token B");
        assert_eq!(amounts.show_number(listed, 10_000_500_000_000_000_000_000), "10,000.5");
        assert_eq!(with_wlez.show_number(wlez, 999_800), "999,800");
        assert_eq!(amounts.json_scale(listed), serde_json::json!({ "symbol": "TKNA", "decimals": 18 }));
        assert!(amounts.json_scale(unlisted).is_null());
    }
}
