//! The `lez-lns-holder` auth vector's producer half: the bytes the holder of an LNS name signs to
//! ask an RLN membership allocator for a free messaging pass, and the payload sent with it.
//!
//! Must match the verifier `lns_holder` (logos/rln `lns-holder-module`, `verify`) byte for byte:
//!
//! ```text
//! digest  = sha256("logos/auth/" ‖ domain ‖ "/lez-lns-holder" ‖ action(32) ‖ u8 len(audience) ‖ audience
//!                  ‖ account(32) ‖ slot_id(32) ‖ device(1))
//! payload = pk(32, BIP-340 x-only) ‖ sig(64) ‖ account(32) ‖ slot_id(32) ‖ device(1)      (161 bytes)
//! ```
//!
//! The signature is by the account's current key (LEZ v0.4.1 rotates it every nonce), which the
//! verifier checks against the key the chain stores for the account.

use sha2::{Digest, Sha256};

pub const AUTH_TYPE: &str = "lez-lns-holder";
pub const PAYLOAD_LEN: usize = 161;

/// 32 bytes from 64 hex characters (an optional `0x` prefix is accepted).
pub fn hex32(text: &str) -> Result<[u8; 32], String> {
    let text = text.trim();
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    let bytes = hex::decode(digits).map_err(|e| format!("not hex: {e}"))?;
    bytes.try_into().map_err(|b: Vec<u8>| format!("want 32 bytes, got {}", b.len()))
}

/// The auth-vector domain rule: 1 to 64 bytes of `[a-z0-9-]`.
fn domain_ok(domain: &str) -> bool {
    (1..=64).contains(&domain.len()) && domain.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// What the holder signs.
pub fn digest(
    domain: &str,
    action: &[u8; 32],
    audience: &str,
    account: &[u8; 32],
    slot_id: &[u8; 32],
    device: u8,
) -> Result<[u8; 32], String> {
    if !domain_ok(domain) {
        return Err(format!("domain \"{domain}\": expected 1 to 64 bytes of [a-z0-9-]"));
    }
    let audience_len = u8::try_from(audience.len()).map_err(|_| "audience: at most 255 bytes".to_owned())?;
    let mut h = Sha256::new();
    h.update(format!("logos/auth/{domain}/{AUTH_TYPE}"));
    h.update(action);
    h.update([audience_len]);
    h.update(audience.as_bytes());
    h.update(account);
    h.update(slot_id);
    h.update([device]);
    Ok(h.finalize().into())
}

/// The payload the allocator verifies.
pub fn payload(pk: &[u8; 32], sig: &[u8; 64], account: &[u8; 32], slot_id: &[u8; 32], device: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(PAYLOAD_LEN);
    out.extend_from_slice(pk);
    out.extend_from_slice(sig);
    out.extend_from_slice(account);
    out.extend_from_slice(slot_id);
    out.push(device);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Known answers from the verifier's own tool (`lns-holder digest`, 2026-12-11).
    #[test]
    fn digest_matches_the_verifier() {
        let d = digest("rln-membership", &[0xab; 32], "", &[0x77; 32], &[0x5a; 32], 1).unwrap();
        assert_eq!(hex::encode(d), "f6cb44f0d533c924533ea1fc8bca1a1eaa0745901bd1d85b10a3a372d57916d3");
        let d = digest("rln-membership", &[0xab; 32], "lns-mini", &[0x77; 32], &[0x5a; 32], 0).unwrap();
        assert_eq!(hex::encode(d), "fae8e96c7f8c415fea0975263077d9396d94fe234273049c85f32cff2d4e5ce9");
    }

    #[test]
    fn bad_domains_and_actions_are_refused() {
        assert!(digest("RLN", &[0; 32], "", &[0; 32], &[0; 32], 0).is_err());
        assert!(digest("", &[0; 32], "", &[0; 32], &[0; 32], 0).is_err());
        assert!(digest("a/b", &[0; 32], "", &[0; 32], &[0; 32], 0).is_err());
        assert!(digest("rln-membership", &[0; 32], &"x".repeat(256), &[0; 32], &[0; 32], 0).is_err());
        assert!(hex32("ab").is_err());
        assert_eq!(hex32(&format!("0x{}", "11".repeat(32))).unwrap(), [0x11; 32]);
    }

    #[test]
    fn payload_layout() {
        let p = payload(&[1; 32], &[2; 64], &[3; 32], &[4; 32], 1);
        assert_eq!(p.len(), PAYLOAD_LEN);
        assert_eq!((p[0], p[32], p[96], p[128], p[160]), (1, 2, 3, 4, 1));
    }
}
