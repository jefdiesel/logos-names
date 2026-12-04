//! Names Messages v1 cryptography: byte-for-byte compatible with the Android Names Wallet
//! (`msg-crypto.js`, `identity.js`, `chat-core.js`).
//!
//! Wire format (one Logos Delivery message):
//!   `0x01 || ephemeral_x25519_pub (32) || nonce (24) || XChaCha20-Poly1305(plaintext)`
//! - Encryption key: `HKDF-SHA256(ikm = X25519(eph_secret, to_pub), salt = eph_pub || to_pub, info = "names/msg/v1")` (32 B)
//! - Associated data: `0x01 || eph_pub` (33 B)
//! - Sender proof `auth` (64 lowercase hex):
//!     `HMAC-SHA256(HKDF-SHA256(ikm = X25519(from_secret, to_pub), salt = "", info = "names/msg/v1/auth"),`
//!     `            header (57) || utf8(from) || 0x00 || from_key (32) || utf8(ts) || 0x00 || utf8(text))`
//! - Plaintext JSON: `{"v":1,"from":"...","fromKey":"<64 hex>","text":"...","ts":<ms>,"auth":"<64 hex>","p":"..."}`
//!   padded to 512 / 2,048 / 8,192 / 15,872 bytes (wire sizes 585 / 2,121 / 8,265 / 15,945 bytes).
//! - Inbox content topic: `/names/1/msg-<first 16 hex of SHA-256(messaging address bytes)>/proto`
//! - Local store encryption: XChaCha20-Poly1305 under `HKDF-SHA256(secret, "", "logos-node/chat/v1/store")`
//!   with AD `"logos-node/chat/v1/<kind>"`.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek::SigningKey;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::registry;

pub const MSG_VERSION: u8 = 1;
pub const MSG_TEXT_KEY: &str = "msg";
pub const MAX_TEXT: usize = 2000;
pub const MAX_PAYLOAD: usize = 16_384;
pub const HEADER_LEN: usize = 1 + 32 + 24;
pub const TAG_LEN: usize = 16;
pub const PAD_CLASSES: [usize; 4] = [512, 2048, 8192, 15872];
const MAX_SAFE_INT: u64 = 9_007_199_254_740_991; // 2^53 - 1

const V1_INFO: &[u8] = b"names/msg/v1";
const V1_AUTH_INFO: &[u8] = b"names/msg/v1/auth";
const STORE_INFO: &[u8] = b"logos-node/chat/v1/store";
const STORE_AD_PREFIX: &str = "logos-node/chat/v1/";

/// Device messaging identity: a 32-byte Ed25519 seed (version 2) and its derived X25519 pair,
/// or a legacy version 1 X25519-only pair (no seed). Secrets are never formatted by `Debug`.
#[derive(Clone)]
pub struct Identity {
    seed: Option<[u8; 32]>,
    secret: [u8; 32],
    public: [u8; 32],
    ed_public: Option<[u8; 32]>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("version", &self.version())
            .field("public", &self.public_hex())
            .finish()
    }
}

impl Identity {
    pub fn version(&self) -> u8 {
        if self.seed.is_some() { 2 } else { 1 }
    }

    pub fn seed(&self) -> Option<&[u8; 32]> {
        self.seed.as_ref()
    }

    pub fn secret(&self) -> &[u8; 32] {
        &self.secret
    }

    pub fn public(&self) -> &[u8; 32] {
        &self.public
    }

    #[allow(dead_code)]
    pub fn ed_public(&self) -> Option<&[u8; 32]> {
        self.ed_public.as_ref()
    }

    pub fn public_hex(&self) -> String {
        registry::hex(&canon_key(&self.public))
    }

    pub fn topic(&self) -> String {
        inbox_topic(&canon_key(&self.public))
    }
}

/// Clamped first half of SHA-512(seed), matching `ed25519.utils.toMontgomerySecret(seed)`.
pub fn montgomery_secret(seed: &[u8; 32]) -> [u8; 32] {
    let hash = Sha512::digest(seed);
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&hash[..32]);
    secret[0] &= 248;
    secret[31] &= 127;
    secret[31] |= 64;
    secret
}

/// X25519 public key for a 32-byte secret scalar.
pub fn public_key_of(secret: &[u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(*secret)).to_bytes()
}

/// Derives a version-2 messaging identity from a 32-byte Ed25519 seed, checking that the
/// X25519 public key matches the Montgomery form of the Ed25519 public key.
pub fn identity_from_seed(seed: [u8; 32]) -> Result<Identity, String> {
    let signing = SigningKey::from_bytes(&seed);
    let verifying = signing.verifying_key();
    let ed_public = verifying.to_bytes();
    let mont_public = verifying.to_montgomery().to_bytes();
    let secret = montgomery_secret(&seed);
    let x_public = public_key_of(&secret);
    if x_public != mont_public {
        return Err("derived messaging keys do not match".to_owned());
    }
    Ok(Identity {
        seed: Some(seed),
        secret,
        public: canon_key(&x_public),
        ed_public: Some(ed_public),
    })
}

/// Generates `N` cryptographically random bytes from the OS CSPRNG.
fn fresh_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf).map_err(|_| "system randomness unavailable".to_owned())?;
    Ok(buf)
}

/// Generates a fresh version-2 messaging identity from OS randomness.
pub fn new_identity() -> Result<Identity, String> {
    let seed = fresh_bytes::<32>()?;
    identity_from_seed(seed)
}

/// Reconstructs a legacy version-1 X25519-only identity (no Ed25519 seed).
pub fn identity_from_x25519(secret: [u8; 32], expected_public: &[u8; 32]) -> Result<Identity, String> {
    let derived = canon_key(&public_key_of(&secret));
    if derived != canon_key(expected_public) {
        return Err("messaging public key does not match secret key".to_owned());
    }
    Ok(Identity {
        seed: None,
        secret,
        public: derived,
        ed_public: None,
    })
}

/// Clears the unused top bit (bit 7 of byte 31) so every X25519 key has one canonical spelling.
pub fn canon_key(key: &[u8; 32]) -> [u8; 32] {
    let mut out = *key;
    out[31] &= 0x7f;
    out
}

/// Parses 64 hex characters (case-insensitive) into a 32-byte key (not yet curve-checked).
pub fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    let trimmed = text.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = registry::unhex(trimmed).ok()?;
    <[u8; 32]>::try_from(bytes).ok()
}

/// Parses a messaging address from an LNS `msg` entry or user input (`msg:<64 hex>`, `k:<64 hex>`,
/// or bare 64 hex), checking that it lies on Curve25519 and returning the canonical 32-byte key.
pub fn parse_msg_address(text: &str) -> Option<[u8; 32]> {
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = cleaned.to_ascii_lowercase();
    let bare = lower
        .strip_prefix("msg:")
        .or_else(|| lower.strip_prefix("logos-msg:"))
        .or_else(|| lower.strip_prefix("k:"))
        .unwrap_or(&lower);
    let raw = parse_hex32(bare)?;
    if !on_curve(&raw) {
        return None;
    }
    Some(canon_key(&raw))
}

/// Short human-readable fingerprint for a 64-hex messaging address (`1a2b3c…7d8e`).
pub fn short_fp(hex: &str) -> String {
    let trimmed = hex.trim();
    if trimmed.len() >= 10 {
        format!("{}…{}", &trimmed[..6], &trimmed[trimmed.len() - 4..])
    } else {
        trimmed.to_owned()
    }
}

/// Waku / Logos Delivery content topic for the inbox of `public_key` (32 raw bytes).
pub fn inbox_topic(public_key: &[u8; 32]) -> String {
    let digest = Sha256::digest(public_key);
    format!("/names/1/msg-{}/proto", &registry::hex(&digest)[..16])
}

/// Whether `from` is a valid LNS name (1–32 chars of `a-z`, `0-9`, `-`, no leading/trailing `-`,
/// no `--`, optional one-level `label.parent`) or a nameless address `"msg-<16 lowercase hex>"`.
pub fn is_valid_from(from: &str) -> bool {
    is_nameless_from(from) || registry::is_valid_name(from)
}

/// Whether `from` is the nameless-sender form `"msg-<16 lowercase hex>"`.
pub fn is_nameless_from(from: &str) -> bool {
    let Some(rest) = from.strip_prefix("msg-") else {
        return false;
    };
    rest.len() == 16 && rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The `from` value used when sending without an LNS name (`"msg-" + first 16 hex of own address`).
pub fn nameless_from(public_key: &[u8; 32]) -> String {
    let canon = canon_key(public_key);
    format!("msg-{}", &registry::hex(&canon)[..16])
}

/// Smallest padding class `>= bare`, or `None` if already larger than every class.
pub fn pad_class(bare: usize) -> Option<usize> {
    PAD_CLASSES.iter().copied().find(|&c| c >= bare)
}

/// X25519 Diffie-Hellman refusing the all-zero output of low-order keys.
fn dh(secret: &[u8; 32], public: &[u8; 32]) -> Result<[u8; 32], String> {
    let shared = StaticSecret::from(*secret)
        .diffie_hellman(&PublicKey::from(*public))
        .to_bytes();
    if shared.iter().all(|&b| b == 0) {
        return Err("bad messaging public key".to_owned());
    }
    Ok(shared)
}

fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut okm = [0u8; 32];
    hk.expand(info, &mut okm).expect("32-byte HKDF-SHA256 output");
    okm
}

fn auth_tag(
    static_shared: &[u8; 32],
    header: &[u8; HEADER_LEN],
    from: &str,
    from_key: &[u8; 32],
    ts: u64,
    text: &str,
) -> [u8; 32] {
    let auth_key = hkdf_sha256(static_shared, &[], V1_AUTH_INFO);
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&auth_key).expect("HMAC accepts 32-byte key");
    mac.update(header);
    mac.update(from.as_bytes());
    mac.update(&[0u8]);
    mac.update(from_key);
    mac.update(ts.to_string().as_bytes());
    mac.update(&[0u8]);
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().into()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Core wire-v1 sealing given explicit `(eph_pub, eph_shared, nonce)` so tests can verify
/// exact byte-for-byte parity against `msg_vectors.json`.
#[allow(clippy::too_many_arguments)]
fn seal_with_shared(
    to_pub: &[u8; 32],
    from: &str,
    from_secret: &[u8; 32],
    text: &str,
    ts: u64,
    eph_pub: &[u8; 32],
    eph_shared: &[u8; 32],
    nonce: &[u8; 24],
    padded: bool,
) -> Result<Vec<u8>, String> {
    if !is_valid_from(from) {
        return Err("sender name must be 1-32 characters of a-z, 0-9 or '-'".to_owned());
    }
    let utf16_len = text.encode_utf16().count();
    if utf16_len == 0 || utf16_len > MAX_TEXT {
        return Err(format!("message text must be 1 to {MAX_TEXT} characters"));
    }
    if ts > MAX_SAFE_INT {
        return Err("timestamp out of safe integer range".to_owned());
    }
    let from_key = public_key_of(from_secret);
    let mut header = [0u8; HEADER_LEN];
    header[0] = MSG_VERSION;
    header[1..33].copy_from_slice(eph_pub);
    header[33..HEADER_LEN].copy_from_slice(nonce);

    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph_pub);
    salt[32..].copy_from_slice(to_pub);
    let enc_key = hkdf_sha256(eph_shared, &salt, V1_INFO);

    let static_shared = dh(from_secret, to_pub)?;
    let auth = auth_tag(&static_shared, &header, from, &from_key, ts, text);

    let from_json = serde_json::to_string(from).map_err(|_| "could not encode sender".to_owned())?;
    let text_json = serde_json::to_string(text).map_err(|_| "could not encode message".to_owned())?;
    let from_key_hex = registry::hex(&from_key);
    let auth_hex = registry::hex(&auth);

    // Exact JSON key order matching `msg-crypto.js` and `chat-core.js`.
    let plain = if padded {
        let prefix = format!(
            r#"{{"v":1,"from":{from_json},"fromKey":"{from_key_hex}","text":{text_json},"ts":{ts},"auth":"{auth_hex}","p":""#
        );
        let bare = prefix.len() + 2; // closing `"}`
        let spaces = pad_class(bare).map_or(0, |size| size - bare);
        let mut out = String::with_capacity(bare + spaces);
        out.push_str(&prefix);
        for _ in 0..spaces {
            out.push(' ');
        }
        out.push_str("\"}");
        out
    } else {
        format!(
            r#"{{"v":1,"from":{from_json},"fromKey":"{from_key_hex}","text":{text_json},"ts":{ts},"auth":"{auth_hex}"}}"#
        )
    };

    let mut ad = [0u8; 33];
    ad[0] = MSG_VERSION;
    ad[1..33].copy_from_slice(eph_pub);

    let cipher = <XChaCha20Poly1305 as KeyInit>::new_from_slice(&enc_key)
        .map_err(|_| "could not initialize cipher".to_owned())?;
    let ct = cipher
        .encrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: plain.as_bytes(),
                aad: &ad,
            },
        )
        .map_err(|_| "could not encrypt message".to_owned())?;

    let mut wire = Vec::with_capacity(HEADER_LEN + ct.len());
    wire.extend_from_slice(&header);
    wire.extend_from_slice(&ct);
    Ok(wire)
}

/// Seals a padded Names Messages v1 payload (512 / 2,048 / 8,192 / 15,872 byte plaintext).
pub fn seal_padded(
    to_pub: &[u8; 32],
    from: &str,
    from_secret: &[u8; 32],
    text: &str,
    ts: u64,
) -> Result<Vec<u8>, String> {
    let eph_secret = fresh_bytes::<32>()?;
    let nonce = fresh_bytes::<24>()?;
    let eph_pub = public_key_of(&eph_secret);
    let eph_shared = dh(&eph_secret, to_pub)?;
    seal_with_shared(to_pub, from, from_secret, text, ts, &eph_pub, &eph_shared, &nonce, true)
}

/// Seals an unpadded Names Messages v1 payload (matching `msg-crypto.js` `sealMessage`).
#[cfg(test)]
pub fn seal_unpadded(
    to_pub: &[u8; 32],
    from: &str,
    from_secret: &[u8; 32],
    text: &str,
    ts: u64,
) -> Result<Vec<u8>, String> {
    let eph_secret = fresh_bytes::<32>()?;
    let nonce = fresh_bytes::<24>()?;
    let eph_pub = public_key_of(&eph_secret);
    let eph_shared = dh(&eph_secret, to_pub)?;
    seal_with_shared(to_pub, from, from_secret, text, ts, &eph_pub, &eph_shared, &nonce, false)
}

/// A decrypted Names Messages v1 message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedMessage {
    /// Ephemeral public key hex (64 lowercase hex), used to deduplicate repeats.
    pub id: String,
    /// Claimed sender LNS name, or `"msg-<16 hex>"` when sent without a name.
    pub from: String,
    /// Canonical sender messaging address (64 lowercase hex, top bit of byte 31 cleared).
    pub from_key: String,
    /// Message text (UTF-8, at most `MAX_TEXT` UTF-16 code units).
    pub text: String,
    /// Sender timestamp in milliseconds.
    pub ts: u64,
    /// True iff the sender proved possession of `from_key` via `auth` HMAC (and, for a
    /// nameless `msg-<16 hex>` sender, `from` matches `from_key` and `from_key` is on Curve25519).
    pub authentic: bool,
    /// True iff `from` has the nameless-address form `"msg-<16 hex>"`.
    pub is_address: bool,
}

/// Opens a wire payload with `secret`. Returns `None` if it is not for this key or malformed.
pub fn open_message(secret: &[u8; 32], payload: &[u8]) -> Option<OpenedMessage> {
    if payload.len() < HEADER_LEN + TAG_LEN || payload.len() > MAX_PAYLOAD || payload[0] != MSG_VERSION {
        return None;
    }
    let header: [u8; HEADER_LEN] = payload[..HEADER_LEN].try_into().ok()?;
    let eph_pub: [u8; 32] = payload[1..33].try_into().ok()?;
    let nonce: [u8; 24] = payload[33..HEADER_LEN].try_into().ok()?;
    let ct = &payload[HEADER_LEN..];

    let me = public_key_of(secret);
    let eph_shared = dh(secret, &eph_pub).ok()?;
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(&eph_pub);
    salt[32..].copy_from_slice(&me);
    let enc_key = hkdf_sha256(&eph_shared, &salt, V1_INFO);

    let mut ad = [0u8; 33];
    ad[0] = MSG_VERSION;
    ad[1..33].copy_from_slice(&eph_pub);

    let cipher = <XChaCha20Poly1305 as KeyInit>::new_from_slice(&enc_key).ok()?;
    let plain = cipher
        .decrypt(XNonce::from_slice(&nonce), Payload { msg: ct, aad: &ad })
        .ok()?;
    let text_utf8 = std::str::from_utf8(&plain).ok()?;
    let msg: Value = serde_json::from_str(text_utf8).ok()?;
    let obj = msg.as_object()?;

    if obj.get("v").and_then(Value::as_u64) != Some(u64::from(MSG_VERSION)) {
        return None;
    }
    let from = obj.get("from").and_then(Value::as_str)?;
    if !is_valid_from(from) {
        return None;
    }
    let text = obj.get("text").and_then(Value::as_str)?;
    if text.encode_utf16().count() > MAX_TEXT {
        return None;
    }
    let ts = obj.get("ts").and_then(Value::as_u64)?;
    if ts > MAX_SAFE_INT {
        return None;
    }
    let from_key_str = obj.get("fromKey").and_then(Value::as_str)?;
    let sender_key = parse_hex32(from_key_str)?;
    let sender_canon = canon_key(&sender_key);
    let sender_canon_hex = registry::hex(&sender_canon);

    let mut authentic = false;
    if let Some(auth_str) = obj.get("auth").and_then(Value::as_str) {
        if auth_str.len() == 64 && auth_str.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            if let (Ok(static_shared), Ok(given)) = (dh(secret, &sender_key), registry::unhex(auth_str)) {
                let expected = auth_tag(&static_shared, &header, from, &sender_key, ts, text);
                authentic = constant_time_eq(&expected, &given);
            }
        }
    }

    let is_address = is_nameless_from(from);
    if is_address && (!on_curve(&sender_canon) || from != nameless_from(&sender_canon)) {
        authentic = false;
    }

    Some(OpenedMessage {
        id: registry::hex(&eph_pub),
        from: from.to_owned(),
        from_key: sender_canon_hex,
        text: text.to_owned(),
        ts,
        authentic,
        is_address,
    })
}

// ── Encrypted local store (`logos-node/chat/v1/store`) ──────────────────

/// Derives the 32-byte XChaCha20-Poly1305 key for the local encrypted message store.
pub fn store_key(secret: &[u8; 32]) -> [u8; 32] {
    hkdf_sha256(secret, &[], STORE_INFO)
}

/// Encrypts a JSON value as `base64(nonce (24) || XChaCha20-Poly1305(json))` with AD
/// `"logos-node/chat/v1/<kind>"`.
pub fn encrypt_blob(key: &[u8; 32], kind: &str, value: &Value) -> Result<String, String> {
    let nonce = fresh_bytes::<24>()?;
    let ad = format!("{STORE_AD_PREFIX}{kind}");
    let plain = serde_json::to_vec(value).map_err(|_| "could not serialize store".to_owned())?;
    let cipher = <XChaCha20Poly1305 as KeyInit>::new_from_slice(key)
        .map_err(|_| "could not initialize store cipher".to_owned())?;
    let ct = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: &plain,
                aad: ad.as_bytes(),
            },
        )
        .map_err(|_| "could not encrypt store".to_owned())?;
    let mut out = Vec::with_capacity(24 + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(BASE64.encode(out))
}

/// Decrypts a blob produced by [`encrypt_blob`]. Returns `None` on bad key, bad kind, or tampering.
pub fn decrypt_blob(key: &[u8; 32], kind: &str, encoded: &str) -> Option<Value> {
    let raw = BASE64.decode(encoded.trim()).ok()?;
    if raw.len() < 24 + TAG_LEN {
        return None;
    }
    let ad = format!("{STORE_AD_PREFIX}{kind}");
    let cipher = <XChaCha20Poly1305 as KeyInit>::new_from_slice(key).ok()?;
    let plain = cipher
        .decrypt(
            XNonce::from_slice(&raw[..24]),
            Payload {
                msg: &raw[24..],
                aad: ad.as_bytes(),
            },
        )
        .ok()?;
    serde_json::from_slice(&plain).ok()
}

// ── Curve25519 u-coordinate validation (not on the twist, < p, >= 2) ────

const MASK51: u64 = (1u64 << 51) - 1;
const P0: u64 = u64::MAX - 18;
const P1: u64 = u64::MAX;
const P2: u64 = u64::MAX;
const P3: u64 = 0x7fff_ffff_ffff_ffff;

/// Whether `key` (32 little-endian bytes) is a valid Curve25519 u-coordinate:
/// `2 <= u < 2^255 - 19` and `u^3 + 486662*u^2 + u` is a quadratic residue mod `2^255 - 19`.
pub fn on_curve(key: &[u8; 32]) -> bool {
    let w0 = u64::from_le_bytes(key[0..8].try_into().unwrap());
    let w1 = u64::from_le_bytes(key[8..16].try_into().unwrap());
    let w2 = u64::from_le_bytes(key[16..24].try_into().unwrap());
    let w3 = u64::from_le_bytes(key[24..32].try_into().unwrap());

    if w3 == 0 && w2 == 0 && w1 == 0 && w0 < 2 {
        return false;
    }
    if w3 > P3 || (w3 == P3 && w2 == P2 && w1 == P1 && w0 >= P0) {
        return false;
    }

    let u = [
        w0 & MASK51,
        ((w0 >> 51) | (w1 << 13)) & MASK51,
        ((w1 >> 38) | (w2 << 26)) & MASK51,
        ((w2 >> 25) | (w3 << 39)) & MASK51,
        (w3 >> 12) & MASK51,
    ];
    let u2 = fe_mul(u, u);
    let u3 = fe_mul(u2, u);
    let a_u2 = fe_mul(u2, [486_662, 0, 0, 0, 0]);
    let rhs = fe_add(fe_add(u3, a_u2), u);

    // Euler's criterion: rhs^((p - 1) / 2) == 1 (mod p), where (p - 1) / 2 = 2^254 - 10 = 0x3fff..fff6.
    let mut exp = [0xffu8; 32];
    exp[0] = 0xf6;
    exp[31] = 0x3f;
    let mut res = [1u64, 0, 0, 0, 0];
    for byte_idx in (0..32).rev() {
        for bit in (0..8).rev() {
            res = fe_mul(res, res);
            if (exp[byte_idx] >> bit) & 1 == 1 {
                res = fe_mul(res, rhs);
            }
        }
    }
    fe_reduce_canon(res) == [1, 0, 0, 0, 0]
}

fn fe_carry(t: &mut [u128; 5]) -> [u64; 5] {
    let m = u128::from(MASK51);
    let c = t[0] >> 51; t[0] &= m; t[1] += c;
    let c = t[1] >> 51; t[1] &= m; t[2] += c;
    let c = t[2] >> 51; t[2] &= m; t[3] += c;
    let c = t[3] >> 51; t[3] &= m; t[4] += c;
    let c = t[4] >> 51; t[4] &= m; t[0] += c * 19;
    let c = t[0] >> 51; t[0] &= m; t[1] += c;
    [t[0] as u64, t[1] as u64, t[2] as u64, t[3] as u64, t[4] as u64]
}

fn fe_add(a: [u64; 5], b: [u64; 5]) -> [u64; 5] {
    let mut t = [
        u128::from(a[0]) + u128::from(b[0]),
        u128::from(a[1]) + u128::from(b[1]),
        u128::from(a[2]) + u128::from(b[2]),
        u128::from(a[3]) + u128::from(b[3]),
        u128::from(a[4]) + u128::from(b[4]),
    ];
    fe_carry(&mut t)
}

fn fe_mul(a: [u64; 5], b: [u64; 5]) -> [u64; 5] {
    let a = [u128::from(a[0]), u128::from(a[1]), u128::from(a[2]), u128::from(a[3]), u128::from(a[4])];
    let b = [u128::from(b[0]), u128::from(b[1]), u128::from(b[2]), u128::from(b[3]), u128::from(b[4])];
    let mut t = [
        a[0] * b[0] + 19 * (a[1] * b[4] + a[2] * b[3] + a[3] * b[2] + a[4] * b[1]),
        a[0] * b[1] + a[1] * b[0] + 19 * (a[2] * b[4] + a[3] * b[3] + a[4] * b[2]),
        a[0] * b[2] + a[1] * b[1] + a[2] * b[0] + 19 * (a[3] * b[4] + a[4] * b[3]),
        a[0] * b[3] + a[1] * b[2] + a[2] * b[1] + a[3] * b[0] + 19 * (a[4] * b[4]),
        a[0] * b[4] + a[1] * b[3] + a[2] * b[2] + a[3] * b[1] + a[4] * b[0],
    ];
    fe_carry(&mut t)
}

fn fe_reduce_canon(a: [u64; 5]) -> [u64; 5] {
    let mut t = [u128::from(a[0]), u128::from(a[1]), u128::from(a[2]), u128::from(a[3]), u128::from(a[4])];
    let h = fe_carry(&mut t);
    let mut t2 = [u128::from(h[0]), u128::from(h[1]), u128::from(h[2]), u128::from(h[3]), u128::from(h[4])];
    let mut out = fe_carry(&mut t2);
    // Final carry in case out[1] crossed 2^51.
    for i in 1..4 {
        let c = out[i] >> 51;
        out[i] &= MASK51;
        out[i + 1] += c;
    }
    let c = out[4] >> 51;
    out[4] &= MASK51;
    out[0] += c * 19;
    let c = out[0] >> 51;
    out[0] &= MASK51;
    out[1] += c;

    if out[4] == MASK51 && out[3] == MASK51 && out[2] == MASK51 && out[1] == MASK51 && out[0] >= MASK51 - 18 {
        out[0] -= MASK51 - 18;
        out[1] = 0;
        out[2] = 0;
        out[3] = 0;
        out[4] = 0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn android_test_vectors_open_and_reseal_byte_for_byte() {
        let doc: Value = serde_json::from_str(include_str!("msg_vectors.json")).expect("valid vectors json");
        let keys = doc["keys"].as_object().expect("keys object");

        // Verify public key derivation and inbox topic for Alice and Bob.
        for (who, entry) in keys {
            let secret = parse_hex32(entry["secret"].as_str().unwrap()).unwrap();
            let expected_pub = parse_hex32(entry["public"].as_str().unwrap()).unwrap();
            let got_pub = public_key_of(&secret);
            assert_eq!(got_pub, expected_pub, "public key mismatch for {who}");
            assert!(on_curve(&got_pub), "{who} public key must be on curve");
            assert_eq!(inbox_topic(&got_pub), entry["topic"].as_str().unwrap(), "topic mismatch for {who}");
        }

        // Open every vector and re-seal it to the exact same wire bytes.
        for (idx, msg) in doc["messages"].as_array().unwrap().iter().enumerate() {
            let from = msg["from"].as_str().unwrap();
            let to = msg["to"].as_str().unwrap();
            let text = msg["text"].as_str().unwrap();
            let ts = msg["ts"].as_u64().unwrap();
            let payload = registry::unhex(msg["payload"].as_str().unwrap()).unwrap();

            let from_secret = parse_hex32(keys[from]["secret"].as_str().unwrap()).unwrap();
            let from_pub = keys[from]["public"].as_str().unwrap();
            let to_secret = parse_hex32(keys[to]["secret"].as_str().unwrap()).unwrap();
            let to_pub = parse_hex32(keys[to]["public"].as_str().unwrap()).unwrap();

            // 1. Open vector payload.
            let opened = open_message(&to_secret, &payload)
                .unwrap_or_else(|| panic!("vector {idx} ({from} -> {to}) failed to open"));
            assert_eq!(opened.from, from);
            assert_eq!(opened.from_key, from_pub);
            assert_eq!(opened.text, text);
            assert_eq!(opened.ts, ts);
            assert!(opened.authentic, "vector {idx} auth tag must verify");
            assert!(!opened.is_address);
            assert_eq!(opened.id, registry::hex(&payload[1..33]));

            // 2. Re-seal using the vector's ephemeral public key, nonce, and DH symmetry
            //    (X25519(to_secret, eph_pub) == X25519(eph_secret, to_pub)) and assert exact byte match.
            let eph_pub: [u8; 32] = payload[1..33].try_into().unwrap();
            let nonce: [u8; 24] = payload[33..HEADER_LEN].try_into().unwrap();
            let eph_shared = dh(&to_secret, &eph_pub).unwrap();
            let resealed = seal_with_shared(&to_pub, from, &from_secret, text, ts, &eph_pub, &eph_shared, &nonce, false)
                .unwrap_or_else(|e| panic!("vector {idx} reseal failed: {e}"));
            assert_eq!(resealed, payload, "vector {idx} ({from} -> {to}) resealed bytes differ");
        }
    }

    #[test]
    fn identity_from_ed25519_seed_matches_montgomery_and_x25519() {
        let seed = [0x42u8; 32];
        let id = identity_from_seed(seed).expect("valid identity");
        assert_eq!(id.version(), 2);
        assert_eq!(public_key_of(id.secret()), *id.public());
        assert!(on_curve(id.public()));
        assert_eq!(id.topic(), inbox_topic(id.public()));
        // Debug formatting must never leak seed or secret.
        let dbg = format!("{id:?}");
        assert!(!dbg.contains(&registry::hex(&seed)));
        assert!(!dbg.contains(&registry::hex(id.secret())));
        assert!(dbg.contains(&id.public_hex()));
    }

    #[test]
    fn seal_padded_hits_all_four_wire_sizes_and_round_trips() {
        let alice = new_identity().unwrap();
        let bob = new_identity().unwrap();
        let overhead = HEADER_LEN + TAG_LEN; // 73 bytes

        let cases = [
            ("hi".to_owned(), 512 + overhead),
            ("a".repeat(600), 2048 + overhead),
            ("b".repeat(2000), 8192 + overhead), // wait: 2000 ASCII fits in 8192? 2000 + ~230 = 2230 -> 8192!
            ("😀".repeat(1000), 8192 + overhead), // 4000 UTF-8 bytes, 2000 UTF-16 code units -> 8192!
        ];
        for (text, expected_wire_len) in cases {
            let wire = seal_padded(bob.public(), "alice", alice.secret(), &text, 1_794_489_600_000).unwrap();
            assert_eq!(wire.len(), expected_wire_len, "wire len for {} bytes", text.len());
            let opened = open_message(bob.secret(), &wire).expect("opens");
            assert_eq!(opened.from, "alice");
            assert_eq!(opened.from_key, alice.public_hex());
            assert_eq!(opened.text, text);
            assert!(opened.authentic);
        }

        // Verify top pad class (15,872) is reachable with multi-byte UTF-8 within 2,000 UTF-16 units:
        // 2,000 3-byte BMP chars = 6,000 UTF-8 bytes -> 8,192 class; escaped control chars (6 bytes each) reach 15,872.
        let escaped = "\u{0001}".repeat(1900); // 1,900 UTF-16 units -> ~11,400 JSON bytes -> 15,872 class
        let wire = seal_padded(bob.public(), "alice", alice.secret(), &escaped, 1_794_489_600_000).unwrap();
        assert_eq!(wire.len(), 15872 + overhead);
        let opened = open_message(bob.secret(), &wire).expect("opens top pad class");
        assert_eq!(opened.text, escaped);
        assert!(opened.authentic);

        // Text limits: empty and > 2000 UTF-16 code units are refused.
        assert!(seal_padded(bob.public(), "alice", alice.secret(), "", 1).is_err());
        assert!(seal_padded(bob.public(), "alice", alice.secret(), &"x".repeat(2001), 1).is_err());
    }

    #[test]
    fn nameless_sender_and_tampered_auth_rules() {
        let alice = new_identity().unwrap();
        let bob = new_identity().unwrap();
        let from = nameless_from(alice.public());
        assert!(is_nameless_from(&from));
        assert!(is_valid_from(&from));
        assert!(is_valid_from("blog.alice"));
        assert!(!is_valid_from("a--b"));
        assert!(!is_valid_from("a.b.c"));

        let wire = seal_padded(bob.public(), &from, alice.secret(), "anon hello", 1_794_489_600_000).unwrap();
        let opened = open_message(bob.secret(), &wire).unwrap();
        assert!(opened.is_address);
        assert!(opened.authentic);
        assert_eq!(opened.from, from);
        assert_eq!(opened.from_key, alice.public_hex());

        // Nameless `from` that doesn't match sender's key is NOT authentic.
        let wrong_from = "msg-0000000000000000";
        let wire_bad = seal_unpadded(bob.public(), wrong_from, alice.secret(), "spoof", 1_794_489_600_000).unwrap();
        let opened_bad = open_message(bob.secret(), &wire_bad).unwrap();
        assert!(opened_bad.is_address);
        assert!(!opened_bad.authentic);
    }

    #[test]
    fn curve_check_accepts_valid_and_rejects_low_order_and_twist() {
        let mut base = [0u8; 32];
        base[0] = 9;
        assert!(on_curve(&base));
        assert!(!on_curve(&[0u8; 32]));
        let mut one = [0u8; 32];
        one[0] = 1;
        assert!(!on_curve(&one));
        // u = p - 1 (= -1 mod p): rhs = A - 2 = 486660, which is a non-square mod p
        // (since A + 2 is a square and A^2 - 4 is non-square for Curve25519), so u = p - 1 is on the twist.
        let mut twist = [0xffu8; 32];
        twist[0] = 0xec;
        twist[31] = 0x7f;
        assert!(!on_curve(&twist));
        // u >= p rejected.
        assert!(!on_curve(&[0xffu8; 32]));
        let mut p_bytes = [0xffu8; 32];
        p_bytes[0] = 0xed;
        p_bytes[31] = 0x7f;
        assert!(!on_curve(&p_bytes));
    }

    #[test]
    fn encrypted_store_round_trip_and_ad_separation() {
        let id = new_identity().unwrap();
        let key = store_key(id.secret());
        let data = json!({"conversations": [{"id": "d:alice"}], "messages": []});
        let blob = encrypt_blob(&key, "store", &data).unwrap();
        assert_eq!(decrypt_blob(&key, "store", &blob), Some(data));
        assert_eq!(decrypt_blob(&key, "copy", &blob), None);
        let other_key = store_key(new_identity().unwrap().secret());
        assert_eq!(decrypt_blob(&other_key, "store", &blob), None);
    }
}
