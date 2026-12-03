//! LEZ v0.4.1 payment addresses and shared recipient parsing.
//!
//! On LEZ v0.4.1 a public account's ID is derived from its initial public key
//! (`SigningKeyState`: 1-byte key type `0x00` for Schnorr followed by the 32-byte
//! key commitment, 33 bytes / 66 lowercase hex chars). An account the chain has
//! never seen can only be credited if the sender supplies that initial key
//! (`--to-initial-key` on `wallet auth-transfer send`).
//!
//! A payment address carries both the account ID and its initial key in one
//! copy-safe, self-checking string:
//!
//! ```text
//! lezpay:<base58-account-id>+<66-lowercase-hex-initial-key>
//! ```
//!
//! Parsing checks that the key has type `0x00` and hashes to `<base58-account-id>`
//! via LEZ's `for_initial_key` derivation, refusing any mismatch.
//!
//! Shared as one file between the Basecamp module and the `names` CLI (and mirrored
//! in `basecamp/qml/logic.mjs`) so every send path uses the same recipient rules.

use sha2::{Digest, Sha256};

/// Prefix of a self-checking LEZ payment address.
pub const PREFIX: &str = "lezpay:";

/// Standard LNS profile text key storing a name's initial key (legacy `lezpay:` values still read).
pub const PAY_TEXT_KEY: &str = "pay";

/// Plain refusal shown before simulating a transfer to a bare unseen public account.
pub const UNSEEN_ACCOUNT_MSG: &str =
    "This account is new on LEZ: ask for its initial key (66 characters starting 00) and paste that instead.";

/// LEZ v0.4.1 `AccountId::for_initial_key` domain separators (`lee_core`).
const PUBLIC_KEY_PREFIX: &[u8; 32] = b"/LEE/v0.3/AccountId/Public/\x00\x00\x00\x00\x00";
const SCHNORR_KEY_PREFIX: &[u8; 32] = b"/LEE/v0.3/AccountId/Public/Schn/";
const SCHNORR_KEY_TYPE: u8 = 0;

const BASE58_ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Whether `key` has a `KeyType` tag LEZ v0.4.1 accepts (`0x00`, Schnorr).
pub fn valid_initial_key(key: &[u8; 33]) -> bool {
    key[0] == SCHNORR_KEY_TYPE
}

/// The LEZ v0.4.1 public account ID derived from a 33-byte `SigningKeyState`
/// (`AccountId::for_initial_key`).
pub fn key_account(key: &[u8; 33]) -> [u8; 32] {
    let key_hash: [u8; 32] = Sha256::new()
        .chain_update(SCHNORR_KEY_PREFIX)
        .chain_update(&key[1..])
        .finalize()
        .into();
    Sha256::new()
        .chain_update(PUBLIC_KEY_PREFIX)
        .chain_update(key_hash)
        .finalize()
        .into()
}

/// Encodes a 32-byte account ID in canonical Bitcoin/LEZ base58.
pub fn encode_base58_32(input: &[u8; 32]) -> String {
    let zeros = input.iter().take_while(|&&b| b == 0).count();
    let mut digits = [0u8; 45];
    let mut len = 0usize;
    for &byte in &input[zeros..] {
        let mut carry = u32::from(byte);
        for d in digits[..len].iter_mut() {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits[len] = (carry % 58) as u8;
            len += 1;
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + len);
    for _ in 0..zeros {
        out.push('1');
    }
    for &d in digits[..len].iter().rev() {
        out.push(BASE58_ALPHABET[usize::from(d)] as char);
    }
    out
}

/// Decodes a canonical 32-byte base58 account ID.
pub fn decode_base58_32(text: &str) -> Option<[u8; 32]> {
    if text.is_empty() || text.len() > 44 {
        return None;
    }
    let zeros = text.bytes().take_while(|&b| b == b'1').count();
    if zeros > 32 {
        return None;
    }
    let mut bytes = [0u8; 32];
    let mut len = 0usize;
    for b in text.bytes().skip(zeros) {
        let digit = BASE58_ALPHABET.iter().position(|&c| c == b)? as u32;
        let mut carry = digit;
        for slot in bytes[..len].iter_mut() {
            carry += u32::from(*slot) * 58;
            *slot = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            if len >= 32 {
                return None;
            }
            bytes[len] = (carry & 0xff) as u8;
            len += 1;
            carry >>= 8;
        }
    }
    if zeros + len != 32 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, &byte) in bytes[..len].iter().rev().enumerate() {
        out[zeros + i] = byte;
    }
    Some(out)
}

/// Encodes bytes as lowercase hex.
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[usize::from(b >> 4)] as char);
        out.push(HEX[usize::from(b & 0x0f)] as char);
    }
    out
}

/// Decodes 66 hex characters (33 bytes) into an initial key (`SigningKeyState`).
pub fn decode_hex_33(text: &str) -> Option<[u8; 33]> {
    let bytes = text.as_bytes();
    if bytes.len() != 66 {
        return None;
    }
    let nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 33];
    for (slot, pair) in out.iter_mut().zip(bytes.chunks_exact(2)) {
        *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

/// A validated LEZ v0.4.1 payment address: an account ID and the matching 33-byte initial key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayAddress {
    pub account: [u8; 32],
    pub initial_key: [u8; 33],
}

impl PayAddress {
    /// Builds a payment address from a 33-byte initial key, deriving its account ID.
    pub fn from_initial_key(initial_key: [u8; 33]) -> Result<Self, String> {
        if !valid_initial_key(&initial_key) {
            return Err("invalid initial key: key type isn't supported by LEZ (expected 0x00)".to_owned());
        }
        Ok(Self { account: key_account(&initial_key), initial_key })
    }

    /// Builds a payment address from `(account, initial_key)`, refusing any mismatch.
    pub fn new(account: [u8; 32], initial_key: [u8; 33]) -> Result<Self, String> {
        let derived = Self::from_initial_key(initial_key)?;
        if derived.account != account {
            return Err(format!(
                "payment address mismatch: Public/{} does not match its initial key (which derives Public/{})",
                encode_base58_32(&account),
                encode_base58_32(&derived.account),
            ));
        }
        Ok(derived)
    }

    /// Base58 account ID without `Public/`.
    pub fn account_id_text(&self) -> String {
        encode_base58_32(&self.account)
    }

    /// Short display form `Public/<base58-id>`.
    pub fn public_account(&self) -> String {
        format!("Public/{}", self.account_id_text())
    }

    /// Lowercase 66-char hex initial key (value for `--to-initial-key`).
    pub fn initial_key_hex(&self) -> String {
        encode_hex(&self.initial_key)
    }

    /// Canonical copy-safe text form `lezpay:<id>+<66-hex>`.
    pub fn encode(&self) -> String {
        format!("{PREFIX}{}+{}", self.account_id_text(), self.initial_key_hex())
    }
}

/// Encodes `(account, initial_key)` as a self-checked `lezpay:<id>+<66-hex>` payment address.
pub fn encode(account: &[u8; 32], initial_key: &[u8; 33]) -> Result<String, String> {
    PayAddress::new(*account, *initial_key).map(|addr| addr.encode())
}

/// Encodes a 33-byte initial key as `lezpay:<derived-id>+<66-hex>`.
pub fn encode_from_key(initial_key: &[u8; 33]) -> Result<String, String> {
    PayAddress::from_initial_key(*initial_key).map(|addr| addr.encode())
}

/// Encodes a 66-hex initial key string as `lezpay:<derived-id>+<66-hex>`, checking it
/// matches `expected_account` when supplied.
pub fn encode_from_key_hex(key_hex: &str, expected_account: Option<&[u8; 32]>) -> Result<String, String> {
    let key = decode_hex_33(key_hex.trim())
        .ok_or_else(|| "invalid initial key: expected 66 hex characters (33 bytes)".to_owned())?;
    let addr = match expected_account {
        Some(account) => PayAddress::new(*account, key)?,
        None => PayAddress::from_initial_key(key)?,
    };
    Ok(addr.encode())
}

/// Parses and self-checks a `lezpay:<base58-id>+<66-hex>` payment address.
pub fn parse(input: &str) -> Result<PayAddress, String> {
    let text = input.trim();
    let body = text
        .strip_prefix(PREFIX)
        .ok_or_else(|| format!("a payment address starts with {PREFIX}"))?;
    let (id_part, key_part) = body
        .split_once('+')
        .ok_or_else(|| format!("invalid payment address: expected {PREFIX}<account-id>+<initial-key-hex>"))?;
    if id_part.contains(char::is_whitespace)
        || key_part.contains(char::is_whitespace)
        || id_part.contains('/')
        || key_part.contains('+')
    {
        return Err(format!("invalid payment address: expected {PREFIX}<account-id>+<initial-key-hex>"));
    }
    let account = decode_base58_32(id_part)
        .ok_or_else(|| "invalid payment address: account ID is not a valid 32-byte base58 ID".to_owned())?;
    let initial_key = decode_hex_33(key_part)
        .ok_or_else(|| "invalid payment address: initial key must be 66 hex characters (33 bytes)".to_owned())?;
    PayAddress::new(account, initial_key)
}

/// Parses a bare 66-hex LEZ initial key (33 bytes, first byte `0x00`) and derives its account ID.
pub fn parse_initial_key(input: &str) -> Result<PayAddress, String> {
    let text = input.trim();
    let initial_key = decode_hex_33(text)
        .ok_or_else(|| "invalid initial key: expected 66 hex characters (33 bytes)".to_owned())?;
    PayAddress::from_initial_key(initial_key)
}

/// Reads a profile's `pay` text entry and returns the parsed key/account only if it
/// validates and matches `expected` (the name's public account).
/// Accepts both a bare 66-hex initial key and a legacy `lezpay:<id>+<key>` value.
pub fn pay_address_for_account(text: &str, expected: &[u8; 32]) -> Option<PayAddress> {
    let parsed = parse_initial_key(text).or_else(|_| parse(text)).ok()?;
    (&parsed.account == expected).then_some(parsed)
}

/// A parsed payment recipient: a bare initial key, a legacy `lezpay:` address, a bare public
/// account, or an LNS name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recipient {
    InitialKey(PayAddress),
    PayAddress(PayAddress),
    PublicAccount([u8; 32]),
    Name(String),
}

impl Recipient {
    /// Returns the base58 ID if this recipient is an initial key, legacy payment address, or public account.
    pub fn public_account_id(&self) -> Option<String> {
        match self {
            Self::InitialKey(addr) | Self::PayAddress(addr) => Some(addr.account_id_text()),
            Self::PublicAccount(id) => Some(encode_base58_32(id)),
            Self::Name(_) => None,
        }
    }
}

/// Shared recipient parser used by the CLI, Basecamp module, and send screens.
///
/// Accepts:
/// - a bare 66-hex initial key (first byte `00`; derives its account ID via `for_initial_key`),
/// - legacy `lezpay:<id>+<66-hex>` (self-checked; refuses mismatch or invalid key type),
/// - `Public/<id>` (bare public account ID),
/// - an LNS name (`alice`, `@alice`, `alice.lez`, `lns:alice`, `blog.alice`).
///
/// Refuses `Private/<id>` and bare unprefixed account IDs with plain guidance.
pub fn parse_recipient(input: &str) -> Result<Recipient, String> {
    let text = input.trim();
    if text.starts_with(PREFIX) {
        return parse(text).map(Recipient::PayAddress);
    }
    if let Some(id) = text.strip_prefix("Public/") {
        return decode_base58_32(id)
            .filter(|_| !id.contains('/') && !id.contains(char::is_whitespace))
            .map(Recipient::PublicAccount)
            .ok_or_else(|| "that isn't a public account; it's Public/ and then the account ID, letters and digits".to_owned());
    }
    if text.starts_with("Private/") {
        return Err(format!("{text} is a private account, which can't be paid by its ID; pay its name instead, or ask for a public account."));
    }
    if let Some(key) = decode_hex_33(text) {
        return PayAddress::from_initial_key(key).map(Recipient::InitialKey);
    }
    if decode_base58_32(text).is_some() {
        return Err("to pay an account, write it as Public/ and then its ID, or paste its initial key (66 characters starting 00)".to_owned());
    }
    parse_name(text).map(Recipient::Name)
}

/// Normalises and validates an LNS name (SPEC.md §2), matching `names_core` and `registry`.
fn parse_name(input: &str) -> Result<String, String> {
    let mut name = input.trim().to_ascii_lowercase();
    if let Some(rest) = name.strip_prefix("lns://") {
        name = rest.to_owned();
    } else if let Some(rest) = name.strip_prefix("lns:") {
        name = rest.to_owned();
    }
    if let Some(rest) = name.strip_prefix('@') {
        name = rest.to_owned();
    }
    if let Some(rest) = name.strip_suffix(".lez") {
        name = rest.to_owned();
    }
    if name.contains('.') {
        let Some((label, parent)) = name.split_once('.') else {
            return Err("name is empty".to_owned());
        };
        if parent.contains('.') {
            return Err("subnames may only have one level (label.parent)".to_owned());
        }
        if name.len() > 62 {
            return Err("subname must be at most 62 characters".to_owned());
        }
        validate_label(label)?;
        validate_label(parent)?;
    } else {
        validate_label(&name)?;
    }
    if decode_base58_32(&name).is_some() {
        return Err(format!("{name} is also an account ID, so it can't be a name"));
    }
    Ok(name)
}

fn validate_label(label: &str) -> Result<(), String> {
    if label.is_empty() {
        return Err("name is empty".to_owned());
    }
    if label.len() > 32 {
        return Err("name must be at most 32 characters".to_owned());
    }
    if label.starts_with('-') || label.ends_with('-') {
        return Err("name cannot start or end with a hyphen".to_owned());
    }
    if label.contains("--") {
        return Err("name cannot contain consecutive hyphens (--)".to_owned());
    }
    if !label.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-')) {
        return Err("name may only use letters a-z, digits 0-9, and hyphens".to_owned());
    }
    Ok(())
}

/// The recipient arguments of LEZ v0.4.1's `wallet auth-transfer send` (`--to` and
/// `--to-initial-key` conflict there): an account the chain has not seen yet is named by its
/// initial key ALONE (the wallet derives the ID from it); any other by `--to=Public/<id>`.
/// `initial_key_hex` is given only for an unseen account paid by its payment address.
pub fn transfer_recipient_args(account_b58: &str, initial_key_hex: Option<&str>) -> Vec<String> {
    match initial_key_hex {
        Some(key) => vec![format!("--to-initial-key={key}")],
        None => vec![format!("--to=Public/{account_b58}")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_key(fill: u8) -> [u8; 33] {
        let mut key = [fill; 33];
        key[0] = 0;
        key
    }

    #[test]
    fn round_trip_encode_and_parse_matches_lez_v041_derivation() {
        let key7 = sample_key(7);
        let account = key_account(&key7);
        assert_eq!(encode_base58_32(&account), "N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE");

        let encoded = encode(&account, &key7).expect("encode");
        assert!(encoded.starts_with(PREFIX));
        assert_eq!(
            encoded,
            format!("lezpay:N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE+00{}", "07".repeat(32))
        );

        let parsed = parse(&encoded).expect("parse");
        assert_eq!(parsed.account, account);
        assert_eq!(parsed.initial_key, key7);
        assert_eq!(parsed.public_account(), "Public/N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE");
        assert_eq!(parsed.initial_key_hex(), format!("00{}", "07".repeat(32)));
        assert_eq!(parsed.encode(), encoded);

        // Whitespace around and uppercase hex in the key part normalize cleanly.
        let noisy = format!("  {}  ", encoded.replace("+00", "+00").replace('a', "a"));
        assert_eq!(parse(&noisy).unwrap(), parsed);
        let upper_key = format!("lezpay:{}+{}", encode_base58_32(&account), encode_hex(&key7).to_ascii_uppercase());
        assert_eq!(parse(&upper_key).unwrap(), parsed);
    }

    #[test]
    fn mismatch_and_bad_key_type_are_refused() {
        let key7 = sample_key(7);
        let key8 = sample_key(8);
        let acc7 = key_account(&key7);
        let acc8 = key_account(&key8);
        assert_ne!(acc7, acc8);

        let mismatched = format!("lezpay:{}+{}", encode_base58_32(&acc7), encode_hex(&key8));
        let err = parse(&mismatched).unwrap_err();
        assert!(err.contains("mismatch"), "{err}");
        assert!(encode(&acc7, &key8).unwrap_err().contains("mismatch"));

        // Non-Schnorr key type tag (0x01) is refused.
        let mut bad_tag = [7u8; 33];
        bad_tag[0] = 1;
        assert!(encode_from_key(&bad_tag).is_err());
        let bad_addr = format!("lezpay:{}+{}", encode_base58_32(&acc7), encode_hex(&bad_tag));
        assert!(parse(&bad_addr).is_err());

        // Malformed forms are refused.
        for bad in [
            "",
            "lezpay:",
            "lezpay:N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE",
            "lezpay:N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE+00",
            "lezpay:notbase58+000707070707070707070707070707070707070707070707070707070707070707",
            "Public/N2k68narJVM21VGmt8V6nM5o9E38ASXxAwvLZzt7XjE+000707070707070707070707070707070707070707070707070707070707070707",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn parse_recipient_handles_initial_key_pay_address_public_account_and_name() {
        let key7 = sample_key(7);
        let acc7 = key_account(&key7);
        let id7 = encode_base58_32(&acc7);
        let key7_hex = encode_hex(&key7);
        let pay_addr = encode(&acc7, &key7).unwrap();

        assert_eq!(parse_recipient(&key7_hex).unwrap(), Recipient::InitialKey(PayAddress { account: acc7, initial_key: key7 }));
        assert_eq!(parse_recipient(&format!("  {}  ", key7_hex.to_ascii_uppercase())).unwrap(), Recipient::InitialKey(PayAddress { account: acc7, initial_key: key7 }));
        assert_eq!(parse_recipient(&pay_addr).unwrap(), Recipient::PayAddress(PayAddress { account: acc7, initial_key: key7 }));
        assert_eq!(parse_recipient(&format!("Public/{id7}")).unwrap(), Recipient::PublicAccount(acc7));
        assert_eq!(parse_recipient("Alice.LEZ").unwrap(), Recipient::Name("alice".to_owned()));
        assert_eq!(parse_recipient("lns://Blog.Alice").unwrap(), Recipient::Name("blog.alice".to_owned()));
        assert_eq!(parse_recipient("@jef").unwrap(), Recipient::Name("jef".to_owned()));

        // Bare 66-hex key with non-0x00 tag is refused as an invalid initial key.
        let bad_tag_hex = format!("01{}", "07".repeat(32));
        let bad_tag_err = parse_recipient(&bad_tag_hex).unwrap_err();
        assert!(bad_tag_err.contains("initial key"), "{bad_tag_err}");

        let priv_err = parse_recipient(&format!("Private/{id7}")).unwrap_err();
        assert!(priv_err.contains("is a private account") && !priv_err.contains("auth-transfer"), "{priv_err}");
        let bare_err = parse_recipient(&id7).unwrap_err();
        assert!(bare_err.contains("Public/") && bare_err.contains("initial key"), "{bare_err}");
        assert!(parse_recipient("Public/not-an-id").is_err());
        assert!(parse_recipient("bad--name").is_err());
        assert!(parse_recipient("a.b.c").is_err());
    }

    #[test]
    fn bare_initial_key_test_vectors_derive_expected_accounts() {
        let vectors = [
            (
                "00c3b6b9fdc006ef7f069b42b876fdea0dd30acfbc5d004097bf8606bc05c25392",
                "7tMze4k9NfRgHEqoUhDrPKX8p2Lw7HYhZPYCZuCwQXTo",
            ),
            (
                "0076aff540f4779a07f12786512bdab028d484115a002317a4aab8638cae6b5cd2",
                "Gs7xQVtzpgkbGRAxFatQKH8AHJX9uqLJJX3jDMTwzkNA",
            ),
        ];
        for (key_hex, want_id) in vectors {
            let parsed = parse_initial_key(key_hex).expect("valid initial key");
            assert_eq!(parsed.account_id_text(), want_id);
            assert_eq!(parsed.initial_key_hex(), key_hex);
            let recipient = parse_recipient(key_hex).expect("recipient parses bare key");
            assert_eq!(recipient, Recipient::InitialKey(parsed.clone()));
            assert_eq!(recipient.public_account_id().as_deref(), Some(want_id));
            // Uppercase also parses and normalizes to lowercase.
            let upper = parse_recipient(&key_hex.to_ascii_uppercase()).expect("uppercase key");
            assert_eq!(upper, Recipient::InitialKey(parsed));
        }
    }

    #[test]
    fn pay_address_for_account_requires_matching_account() {
        let key7 = sample_key(7);
        let key8 = sample_key(8);
        let acc7 = key_account(&key7);
        let acc8 = key_account(&key8);
        let key7_hex = encode_hex(&key7);
        let addr7 = encode(&acc7, &key7).unwrap();

        // Bare 66-hex key (0.19.8+) and legacy lezpay: both accepted when account matches.
        assert_eq!(pay_address_for_account(&key7_hex, &acc7).map(|a| a.initial_key), Some(key7));
        assert_eq!(pay_address_for_account(&key7_hex, &acc8), None);
        assert_eq!(pay_address_for_account(&addr7, &acc7).map(|a| a.initial_key), Some(key7));
        assert_eq!(pay_address_for_account(&addr7, &acc8), None);
        assert_eq!(pay_address_for_account("garbage", &acc7), None);
    }

    #[test]
    fn base58_handles_leading_zeros_and_overflow() {
        assert_eq!(encode_base58_32(&[0u8; 32]), "11111111111111111111111111111111");
        assert_eq!(decode_base58_32("11111111111111111111111111111111"), Some([0u8; 32]));
        assert_eq!(decode_base58_32(&"1".repeat(33)), None);
        assert_eq!(decode_base58_32(&"z".repeat(44)), None);
        let max = [0xffu8; 32];
        let encoded = encode_base58_32(&max);
        assert_eq!(decode_base58_32(&encoded), Some(max));
    }

    /// 0.19.5: LEZ v0.4.1 refuses `--to` with `--to-initial-key`: exactly one of them.
    #[test]
    fn a_transfer_names_its_recipient_one_way_only() {
        let key = format!("00{}", "07".repeat(32));
        assert_eq!(transfer_recipient_args("AcC", Some(&key)), vec![format!("--to-initial-key={key}")]);
        assert_eq!(transfer_recipient_args("AcC", None), vec!["--to=Public/AcC".to_owned()]);
    }
}
