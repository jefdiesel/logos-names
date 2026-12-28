//! Names Messages v1 & v2 cryptography: byte-for-byte compatible with the Android Names Wallet
//! (`msg-crypto.js`, `identity.js`, `chat-core.js`).
//!
//! Wire format v1 (one Logos Delivery message):
//!   `0x01 || ephemeral_x25519_pub (32) || nonce (24) || XChaCha20-Poly1305(plaintext)`
//! - Encryption key: `HKDF-SHA256(ikm = X25519(eph_secret, to_pub), salt = eph_pub || to_pub, info = "names/msg/v1")` (32 B)
//! - Associated data: `0x01 || eph_pub` (33 B)
//! - Sender proof `auth` (64 lowercase hex):
//!     `HMAC-SHA256(HKDF-SHA256(ikm = X25519(from_secret, to_pub), salt = "", info = "names/msg/v1/auth"),`
//!     `            header || utf8(from) || 0x00 || from_key (32) || utf8(ts) || 0x00 || utf8(text))`
//!
//! Wire format v2 (post-quantum hybrid X25519 + ML-KEM-768):
//!   `0x02 || ephemeral_x25519_pub (32) || kem_ct (1,088) || nonce (24) || XChaCha20-Poly1305(plaintext)`
//! - Encryption key: `HKDF-SHA256(ikm = ss_x || ss_k, salt = eph_pub || to_pub || SHA-256(to_ek), info = "names/msg/v2")` (32 B)
//! - Associated data: `0x02 || eph_pub || kem_ct` (1,121 B)
//! - Plaintext JSON: `{"v":1,"from":"...","fromKey":"<64 hex>","text":"...","ts":<ms>,"auth":"<64 hex>","p":"..."}`
//!   padded to 512 / 2,048 / 8,192 / 15,872 bytes (v1 wire: +73 B; v2 wire: +1,161 B).
//! - Inbox content topic: `/names/1/msg-<first 16 hex of SHA-256(messaging address bytes)>/proto`
//! - Local store encryption: XChaCha20-Poly1305 under `HKDF-SHA256(secret, "", "logos-node/chat/v1/store")`
//!   with AD `"logos-node/chat/v1/<kind>"`.

use base64::{
    engine::general_purpose::{STANDARD as BASE64, URL_SAFE_NO_PAD},
    Engine as _,
};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek::SigningKey;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use ml_kem::{
    kem::Decapsulate, Ciphertext, Encoded, EncapsulateDeterministic, EncodedSizeUser, KemCore, MlKem768, B32,
};
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::registry;

pub const MSG_VERSION: u8 = 1;
pub const MSG_VERSION_V2: u8 = 2;
pub const MSG_TEXT_KEY: &str = "msg";
pub const PQ_TEXT_KEYS: [&str; 4] = ["msg.pq.1", "msg.pq.2", "msg.pq.3", "msg.pq.4"];
pub const PQ_PIECE_LENS: [usize; 4] = [395, 395, 395, 394];
pub const MLKEM_EK_LEN: usize = 1184;
pub const MLKEM_CT_LEN: usize = 1088;
pub const MAX_TEXT: usize = 2000;
pub const MAX_PAYLOAD: usize = 16_384;
pub const MAX_PAYLOAD_V2: usize = MAX_PAYLOAD + MLKEM_CT_LEN;
pub const HEADER_LEN: usize = 1 + 32 + 24;
pub const TAG_LEN: usize = 16;
pub const V2_AD_LEN: usize = 1 + 32 + MLKEM_CT_LEN;
pub const V2_HEADER_LEN: usize = 1 + 32 + MLKEM_CT_LEN + 24;
pub const V2_OVERHEAD: usize = V2_HEADER_LEN + TAG_LEN;
pub const PAD_CLASSES: [usize; 4] = [512, 2048, 8192, 15872];
/// The smallest plaintext a chat is sent with, by version: a size of [`PAD_CLASSES`], so every
/// reader already opens it (it is only a longer `p`). The Logos delivery node often holds a message
/// under about 2 KB for 10 to 12 s before it goes out, and passes one of 3,000 bytes or more on at
/// once (Logos issue 80), so what is sent is at least 3,209 bytes (0.26.2).
const SEND_FLOOR_V1: usize = 8192;
const SEND_FLOOR_V2: usize = 2048;
const MAX_SAFE_INT: u64 = 9_007_199_254_740_991; // 2^53 - 1
const MLKEM_Q: u16 = 3329;
const MLKEM_POLY_BYTES: usize = 384 * 3; // 1,152 bytes (3 polynomials * 256 coeffs * 12 bits)

const V1_INFO: &[u8] = b"names/msg/v1";
const V1_AUTH_INFO: &[u8] = b"names/msg/v1/auth";
const V2_MLKEM_INFO: &[u8] = b"names/msg/v2/ml-kem-768";
const V2_INFO: &[u8] = b"names/msg/v2";
const STORE_INFO: &[u8] = b"logos-node/chat/v1/store";
const STORE_AD_PREFIX: &str = "logos-node/chat/v1/";

type MlKem768Dk = <MlKem768 as KemCore>::DecapsulationKey;
type MlKem768Ek = <MlKem768 as KemCore>::EncapsulationKey;

/// Device messaging identity: a 32-byte Ed25519 seed (version 2) and its derived X25519 and
/// ML-KEM-768 pairs, or a legacy version 1 X25519-only pair (no seed). Secrets are never
/// formatted by `Debug`.
#[derive(Clone)]
pub struct Identity {
    seed: Option<[u8; 32]>,
    secret: [u8; 32],
    public: [u8; 32],
    ed_public: Option<[u8; 32]>,
    mlkem_ek: Option<[u8; MLKEM_EK_LEN]>,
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

    /// 1,184-byte ML-KEM-768 encapsulation key derived from the seed, or `None` for legacy v1 identities.
    pub fn mlkem_ek(&self) -> Option<&[u8; MLKEM_EK_LEN]> {
        self.mlkem_ek.as_ref()
    }

    /// Lowercase 64-hex SHA-256 digest of this identity's ML-KEM-768 encapsulation key, if any.
    #[allow(dead_code)]
    pub fn mlkem_ek_hash_hex(&self) -> Option<String> {
        self.mlkem_ek.as_ref().map(ek_sha256_hex)
    }

    /// The four `msg.pq.1..4` profile text entries for this identity, if it has a seed.
    pub fn pq_text_entries(&self) -> Option<[(&'static str, String); 4]> {
        self.mlkem_ek.as_ref().map(pq_text_entries)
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
/// X25519 public key matches the Montgomery form of the Ed25519 public key and deriving
/// the deterministic ML-KEM-768 encapsulation key.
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
    let (_, mlkem_ek) = mlkem_keypair_from_seed(&seed);
    Ok(Identity {
        seed: Some(seed),
        secret,
        public: canon_key(&x_public),
        ed_public: Some(ed_public),
        mlkem_ek: Some(mlkem_ek),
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
        mlkem_ek: None,
    })
}

// ── ML-KEM-768 key derivation & `msg.pq.1..4` profile entries ───────────

fn hkdf_sha256_64(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 64] {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut okm = [0u8; 64];
    hk.expand(info, &mut okm).expect("64-byte HKDF-SHA256 output");
    okm
}

/// Deterministically derives an ML-KEM-768 key pair from the 32-byte messaging seed per
/// Names Messages v2 (`HKDF-SHA256(seed, 32 zero bytes, "names/msg/v2/ml-kem-768", 64)` -> `(d, z)`).
fn mlkem_keypair_from_seed(seed: &[u8; 32]) -> (MlKem768Dk, [u8; MLKEM_EK_LEN]) {
    let dz = hkdf_sha256_64(seed, &[0u8; 32], V2_MLKEM_INFO);
    let mut d = [0u8; 32];
    let mut z = [0u8; 32];
    d.copy_from_slice(&dz[..32]);
    z.copy_from_slice(&dz[32..]);
    let (dk, ek) = MlKem768::generate_deterministic(&B32::from(d), &B32::from(z));
    let mut ek_bytes = [0u8; MLKEM_EK_LEN];
    ek_bytes.copy_from_slice(ek.as_bytes().as_slice());
    (dk, ek_bytes)
}

/// Deterministically derives the 1,184-byte ML-KEM-768 encapsulation key from a 32-byte seed.
#[allow(dead_code)]
pub fn mlkem_ek_from_seed(seed: &[u8; 32]) -> [u8; MLKEM_EK_LEN] {
    mlkem_keypair_from_seed(seed).1
}

/// SHA-256 digest of a 1,184-byte ML-KEM-768 encapsulation key.
pub fn ek_sha256(ek: &[u8; MLKEM_EK_LEN]) -> [u8; 32] {
    Sha256::digest(ek).into()
}

/// Lowercase 64-hex SHA-256 digest of a 1,184-byte ML-KEM-768 encapsulation key (used for TOFU pinning).
pub fn ek_sha256_hex(ek: &[u8; MLKEM_EK_LEN]) -> String {
    registry::hex(&ek_sha256(ek))
}

/// Base64url (no padding) encoding of a 1,184-byte ML-KEM-768 encapsulation key (1,579 chars).
pub fn encode_pq_ek(ek: &[u8; MLKEM_EK_LEN]) -> String {
    URL_SAFE_NO_PAD.encode(ek)
}

/// Splits `encode_pq_ek(ek)` (1,579 chars) into the four `msg.pq.1..4` pieces: 395, 395, 395, 394 chars.
pub fn split_pq_entries(ek: &[u8; MLKEM_EK_LEN]) -> [String; 4] {
    let encoded = encode_pq_ek(ek);
    debug_assert_eq!(encoded.len(), PQ_PIECE_LENS.iter().sum::<usize>());
    let mut out = [String::new(), String::new(), String::new(), String::new()];
    let mut pos = 0;
    for (slot, len) in out.iter_mut().zip(PQ_PIECE_LENS) {
        *slot = encoded[pos..pos + len].to_owned();
        pos += len;
    }
    out
}

/// Returns the four `(key, value)` pairs `("msg.pq.1", ...)..("msg.pq.4", ...)` for `ek`.
pub fn pq_text_entries(ek: &[u8; MLKEM_EK_LEN]) -> [(&'static str, String); 4] {
    let [p1, p2, p3, p4] = split_pq_entries(ek);
    [
        (PQ_TEXT_KEYS[0], p1),
        (PQ_TEXT_KEYS[1], p2),
        (PQ_TEXT_KEYS[2], p3),
        (PQ_TEXT_KEYS[3], p4),
    ]
}

/// FIPS 203 Section 7.2 encapsulation key check for ML-KEM-768:
/// length must be exactly 1,184 bytes and every 12-bit polynomial coefficient in the first
/// 1,152 bytes (`384 * 3`) must be strictly less than `q = 3329`.
pub fn check_mlkem_ek_modulus(ek: &[u8]) -> bool {
    if ek.len() != MLKEM_EK_LEN {
        return false;
    }
    for chunk in ek[..MLKEM_POLY_BYTES].chunks_exact(3) {
        let c0 = u16::from(chunk[0]) | (u16::from(chunk[1] & 0x0f) << 8);
        let c1 = u16::from(chunk[1] >> 4) | (u16::from(chunk[2]) << 4);
        if c0 >= MLKEM_Q || c1 >= MLKEM_Q {
            return false;
        }
    }
    true
}

/// Decodes a base64url (no padding) string into a validated 1,184-byte ML-KEM-768 encapsulation key.
pub fn decode_pq_ek_b64url(encoded: &str) -> Option<[u8; MLKEM_EK_LEN]> {
    let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    if !check_mlkem_ek_modulus(&bytes) {
        return None;
    }
    <[u8; MLKEM_EK_LEN]>::try_from(bytes).ok()
}

/// Reads a validated ML-KEM-768 encapsulation key from a profile's text entries.
/// Requires a valid `msg` entry AND all four `msg.pq.1..4` entries, joined, decoded as
/// base64url (no padding), exactly 1,184 bytes, and passing the FIPS 203 modulus check.
/// Anything else returns `None` (send v1).
pub fn parse_pq_key_from_texts(texts: &[(String, String)]) -> Option<[u8; MLKEM_EK_LEN]> {
    let has_msg = texts
        .iter()
        .find(|(k, _)| k == MSG_TEXT_KEY)
        .and_then(|(_, v)| parse_msg_address(v))
        .is_some();
    if !has_msg {
        return None;
    }
    let mut joined = String::with_capacity(1579);
    for key in PQ_TEXT_KEYS {
        let piece = texts.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())?;
        if piece.is_empty() {
            return None;
        }
        joined.push_str(piece);
    }
    decode_pq_ek_b64url(&joined)
}

/// Extracts the raw `msg.pq.1..4` values from a profile's texts if all four are present.
pub fn raw_pq_pieces_from_texts(texts: &[(String, String)]) -> Option<[String; 4]> {
    let p1 = texts.iter().find(|(k, _)| k == PQ_TEXT_KEYS[0])?.1.clone();
    let p2 = texts.iter().find(|(k, _)| k == PQ_TEXT_KEYS[1])?.1.clone();
    let p3 = texts.iter().find(|(k, _)| k == PQ_TEXT_KEYS[2])?.1.clone();
    let p4 = texts.iter().find(|(k, _)| k == PQ_TEXT_KEYS[3])?.1.clone();
    Some([p1, p2, p3, p4])
}

/// True iff `texts` already publishes this identity's canonical `msg` address and, when this
/// identity has a seed (v2), all four `msg.pq.1..4` entries with exact expected values.
pub fn profile_has_all_msg_entries(texts: &[(String, String)], identity: &Identity) -> bool {
    let our_addr = identity.public_hex();
    let msg_ok = texts
        .iter()
        .find(|(k, _)| k == MSG_TEXT_KEY)
        .and_then(|(_, v)| parse_msg_address(v))
        .map(|b| registry::hex(&b))
        .as_deref()
        == Some(our_addr.as_str());
    if !msg_ok {
        return false;
    }
    let Some(expected) = identity.pq_text_entries() else {
        return true;
    };
    expected.iter().all(|(key, val)| {
        texts
            .iter()
            .find(|(k, _)| k == key)
            .is_some_and(|(_, v)| v == val)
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
fn pad_class(bare: usize) -> Option<usize> {
    PAD_CLASSES.iter().copied().find(|&c| c >= bare)
}

/// X25519 Diffie-Hellman refusing the all-zero output of low-order keys.
pub(crate) fn dh(secret: &[u8; 32], public: &[u8; 32]) -> Result<[u8; 32], String> {
    let shared = StaticSecret::from(*secret)
        .diffie_hellman(&PublicKey::from(*public))
        .to_bytes();
    if shared.iter().all(|&b| b == 0) {
        return Err("bad messaging public key".to_owned());
    }
    Ok(shared)
}

pub(crate) fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut okm = [0u8; 32];
    hk.expand(info, &mut okm).expect("32-byte HKDF-SHA256 output");
    okm
}

/// The header the v1 sender proof covers: 0x01, the ephemeral public key, the nonce (the whole v1 header).
fn v1_auth_header(eph_pub: &[u8; 32], nonce: &[u8; 24]) -> [u8; 57] {
    let mut h = [0u8; 57];
    h[0] = 0x01;
    h[1..33].copy_from_slice(eph_pub);
    h[33..57].copy_from_slice(nonce);
    h
}

fn auth_tag(
    static_shared: &[u8; 32],
    header: &[u8],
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

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn validate_seal_inputs(from: &str, text: &str, ts: u64) -> Result<(), String> {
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
    Ok(())
}

fn build_plaintext(
    from: &str,
    from_key: &[u8; 32],
    text: &str,
    ts: u64,
    auth: &[u8; 32],
    pad: Option<usize>,
) -> Result<String, String> {
    let from_json = serde_json::to_string(from).map_err(|_| "could not encode sender".to_owned())?;
    let text_json = serde_json::to_string(text).map_err(|_| "could not encode message".to_owned())?;
    let from_key_hex = registry::hex(from_key);
    let auth_hex = registry::hex(auth);

    // Exact JSON key order matching `msg-crypto.js` and `chat-core.js`.
    Ok(if let Some(floor) = pad {
        let prefix = format!(
            r#"{{"v":1,"from":{from_json},"fromKey":"{from_key_hex}","text":{text_json},"ts":{ts},"auth":"{auth_hex}","p":""#
        );
        let bare = prefix.len() + 2; // closing `"}`
        let spaces = pad_class(bare.max(floor)).map_or(0, |size| size - bare);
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
    })
}

/// Core wire-v1 sealing given explicit `(eph_pub, eph_shared, nonce)` so tests can verify
/// exact byte-for-byte parity against `msg_vectors.json`. `pad`: `None` for no padding, or the
/// least size: padded to the smallest class that holds it and the message.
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
    pad: Option<usize>,
) -> Result<Vec<u8>, String> {
    validate_seal_inputs(from, text, ts)?;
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
    let plain = build_plaintext(from, &from_key, text, ts, &auth, pad)?;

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

/// Seals a padded Names Messages v1 payload (8,192 or 15,872 byte plaintext, `SEND_FLOOR_V1`).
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
    seal_with_shared(to_pub, from, from_secret, text, ts, &eph_pub, &eph_shared, &nonce, Some(SEND_FLOOR_V1))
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
    seal_with_shared(to_pub, from, from_secret, text, ts, &eph_pub, &eph_shared, &nonce, None)
}

/// Core wire-v2 sealing (hybrid X25519 + ML-KEM-768) with injectable randomness
/// `(eph_secret, kem_m, nonce)` for deterministic test vector verification.
#[allow(clippy::too_many_arguments)]
pub fn seal_v2_with_random(
    to_pub: &[u8; 32],
    to_ek: &[u8; MLKEM_EK_LEN],
    from: &str,
    from_secret: &[u8; 32],
    text: &str,
    ts: u64,
    eph_secret: &[u8; 32],
    kem_m: &[u8; 32],
    nonce: &[u8; 24],
    pad: Option<usize>,
) -> Result<Vec<u8>, String> {
    validate_seal_inputs(from, text, ts)?;
    if !check_mlkem_ek_modulus(to_ek) {
        return Err("bad post-quantum encapsulation key".to_owned());
    }
    let encoded_ek = Encoded::<MlKem768Ek>::try_from(to_ek.as_slice())
        .map_err(|_| "bad post-quantum encapsulation key".to_owned())?;
    let ek = MlKem768Ek::from_bytes(&encoded_ek);
    let (kem_ct, ss_k) = ek
        .encapsulate_deterministic(&B32::from(*kem_m))
        .map_err(|_| "could not encapsulate post-quantum key".to_owned())?;

    let eph_pub = public_key_of(eph_secret);
    let ss_x = dh(eph_secret, to_pub)?;
    let ek_hash = ek_sha256(to_ek);

    let mut ikm = [0u8; 64];
    ikm[..32].copy_from_slice(&ss_x);
    ikm[32..].copy_from_slice(ss_k.as_slice());

    let mut salt = [0u8; 96];
    salt[..32].copy_from_slice(&eph_pub);
    salt[32..64].copy_from_slice(to_pub);
    salt[64..].copy_from_slice(&ek_hash);
    let enc_key = hkdf_sha256(&ikm, &salt, V2_INFO);

    let mut header = [0u8; V2_HEADER_LEN];
    header[0] = MSG_VERSION_V2;
    header[1..33].copy_from_slice(&eph_pub);
    header[33..33 + MLKEM_CT_LEN].copy_from_slice(kem_ct.as_slice());
    header[33 + MLKEM_CT_LEN..V2_HEADER_LEN].copy_from_slice(nonce);

    let from_key = public_key_of(from_secret);
    let static_shared = dh(from_secret, to_pub)?;
    // The sender proof is the v1 one, over the v1 header (0x01, eph_pub, nonce), as MESSAGES-V2.md says and the
    // Android side (msg-crypto.js) computes it: the AEAD's AD already binds kem_ct.
    let auth_header = v1_auth_header(&eph_pub, nonce);
    let auth = auth_tag(&static_shared, &auth_header, from, &from_key, ts, text);
    let plain = build_plaintext(from, &from_key, text, ts, &auth, pad)?;

    let ad = &header[..V2_AD_LEN];
    let cipher = <XChaCha20Poly1305 as KeyInit>::new_from_slice(&enc_key)
        .map_err(|_| "could not initialize cipher".to_owned())?;
    let ct = cipher
        .encrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: plain.as_bytes(),
                aad: ad,
            },
        )
        .map_err(|_| "could not encrypt message".to_owned())?;

    let mut wire = Vec::with_capacity(V2_HEADER_LEN + ct.len());
    wire.extend_from_slice(&header);
    wire.extend_from_slice(&ct);
    Ok(wire)
}

/// Seals a padded Names Messages v2 payload (hybrid X25519 + ML-KEM-768; 2,048, 8,192 or 15,872
/// byte plaintext, `SEND_FLOOR_V2`) using fresh OS randomness.
pub fn seal_v2_padded(
    to_pub: &[u8; 32],
    to_ek: &[u8; MLKEM_EK_LEN],
    from: &str,
    from_secret: &[u8; 32],
    text: &str,
    ts: u64,
) -> Result<Vec<u8>, String> {
    let eph_secret = fresh_bytes::<32>()?;
    let kem_m = fresh_bytes::<32>()?;
    let nonce = fresh_bytes::<24>()?;
    seal_v2_with_random(to_pub, to_ek, from, from_secret, text, ts, &eph_secret, &kem_m, &nonce, Some(SEND_FLOOR_V2))
}

/// A decrypted Names Messages (v1 or v2) message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedMessage {
    /// Wire protocol version (`1` for v1 X25519, `2` for v2 hybrid X25519 + ML-KEM-768).
    pub version: u8,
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

fn parse_opened_plaintext(
    secret: &[u8; 32],
    header: &[u8],
    eph_pub: &[u8; 32],
    plain: &[u8],
    version: u8,
) -> Option<OpenedMessage> {
    let text_utf8 = std::str::from_utf8(plain).ok()?;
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
                let expected = auth_tag(&static_shared, header, from, &sender_key, ts, text);
                authentic = constant_time_eq(&expected, &given);
            }
        }
    }

    let is_address = is_nameless_from(from);
    if is_address && (!on_curve(&sender_canon) || from != nameless_from(&sender_canon)) {
        authentic = false;
    }

    Some(OpenedMessage {
        version,
        id: registry::hex(eph_pub),
        from: from.to_owned(),
        from_key: sender_canon_hex,
        text: text.to_owned(),
        ts,
        authentic,
        is_address,
    })
}

/// Opens a wire-v1 payload with `secret`. Returns `None` if it is not for this key or malformed.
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
    parse_opened_plaintext(secret, &header, &eph_pub, &plain, MSG_VERSION)
}

/// Opens a wire-v2 (hybrid X25519 + ML-KEM-768) payload using `identity`.
fn open_v2(identity: &Identity, payload: &[u8]) -> Option<OpenedMessage> {
    if payload.len() < V2_OVERHEAD + 2 || payload.len() > MAX_PAYLOAD_V2 || payload[0] != MSG_VERSION_V2 {
        return None;
    }
    let seed = identity.seed()?;
    let our_ek = identity.mlkem_ek()?;
    let (dk, _) = mlkem_keypair_from_seed(seed);

    let header = &payload[..V2_HEADER_LEN];
    let eph_pub: [u8; 32] = payload[1..33].try_into().ok()?;
    let kem_ct_slice = &payload[33..33 + MLKEM_CT_LEN];
    let nonce: [u8; 24] = payload[33 + MLKEM_CT_LEN..V2_HEADER_LEN].try_into().ok()?;
    let ct = &payload[V2_HEADER_LEN..];

    let kem_ct = Ciphertext::<MlKem768>::try_from(kem_ct_slice).ok()?;
    let ss_k = dk.decapsulate(&kem_ct).ok()?;
    let ss_x = dh(identity.secret(), &eph_pub).ok()?;

    let me = public_key_of(identity.secret());
    let our_ek_hash = ek_sha256(our_ek);

    let mut ikm = [0u8; 64];
    ikm[..32].copy_from_slice(&ss_x);
    ikm[32..].copy_from_slice(ss_k.as_slice());

    let mut salt = [0u8; 96];
    salt[..32].copy_from_slice(&eph_pub);
    salt[32..64].copy_from_slice(&me);
    salt[64..].copy_from_slice(&our_ek_hash);
    let enc_key = hkdf_sha256(&ikm, &salt, V2_INFO);

    let ad = &header[..V2_AD_LEN];
    let cipher = <XChaCha20Poly1305 as KeyInit>::new_from_slice(&enc_key).ok()?;
    let plain = cipher
        .decrypt(XNonce::from_slice(&nonce), Payload { msg: ct, aad: ad })
        .ok()?;
    let nonce: [u8; 24] = header[33 + MLKEM_CT_LEN..V2_HEADER_LEN].try_into().ok()?;
    let auth_header = v1_auth_header(&eph_pub, &nonce);
    parse_opened_plaintext(identity.secret(), &auth_header, &eph_pub, &plain, MSG_VERSION_V2)
}

/// Opens either a wire-v1 (`0x01`) or wire-v2 (`0x02`) payload with `identity`.
/// Any other leading version byte, or any malformed / unauthenticated payload, returns `None`.
pub fn open(identity: &Identity, payload: &[u8]) -> Option<OpenedMessage> {
    match *payload.first()? {
        MSG_VERSION => open_message(identity.secret(), payload),
        MSG_VERSION_V2 => open_v2(identity, payload),
        _ => None,
    }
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
            assert_eq!(opened.version, MSG_VERSION);
            assert!(opened.authentic, "vector {idx} auth tag must verify");
            assert!(!opened.is_address);
            assert_eq!(opened.id, registry::hex(&payload[1..33]));

            // 2. Re-seal using the vector's ephemeral public key, nonce, and DH symmetry
            //    (X25519(to_secret, eph_pub) == X25519(eph_secret, to_pub)) and assert exact byte match.
            let eph_pub: [u8; 32] = payload[1..33].try_into().unwrap();
            let nonce: [u8; 24] = payload[33..HEADER_LEN].try_into().unwrap();
            let eph_shared = dh(&to_secret, &eph_pub).unwrap();
            let resealed = seal_with_shared(&to_pub, from, &from_secret, text, ts, &eph_pub, &eph_shared, &nonce, None)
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
    fn seal_padded_hits_its_wire_sizes_and_round_trips() {
        let alice = new_identity().unwrap();
        let bob = new_identity().unwrap();
        let overhead = HEADER_LEN + TAG_LEN; // 73 bytes

        let cases = [
            ("hi".to_owned(), 8192 + overhead),
            ("a".repeat(600), 8192 + overhead),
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

    #[test]
    fn mlkem_key_derivation_is_deterministic_and_passes_modulus_check() {
        let seed_a = [0x11u8; 32];
        let seed_b = [0x22u8; 32];
        let id_a1 = identity_from_seed(seed_a).expect("seed_a");
        let id_a2 = identity_from_seed(seed_a).expect("seed_a repeat");
        let id_b = identity_from_seed(seed_b).expect("seed_b");

        let ek_a1 = id_a1.mlkem_ek().expect("v2 identity has ML-KEM ek");
        let ek_a2 = id_a2.mlkem_ek().expect("v2 identity has ML-KEM ek");
        let ek_b = id_b.mlkem_ek().expect("v2 identity has ML-KEM ek");

        assert_eq!(ek_a1, ek_a2, "same seed must derive identical ML-KEM ek");
        assert_eq!(*ek_a1, mlkem_ek_from_seed(&seed_a));
        assert_ne!(ek_a1, ek_b, "different seeds must derive different ML-KEM eks");
        assert_eq!(ek_a1.len(), MLKEM_EK_LEN);
        assert!(check_mlkem_ek_modulus(ek_a1));
        assert!(check_mlkem_ek_modulus(ek_b));

        // Legacy X25519-only identity has no ML-KEM key.
        let legacy = identity_from_x25519(*id_a1.secret(), id_a1.public()).expect("legacy");
        assert!(legacy.mlkem_ek().is_none());
        assert!(legacy.pq_text_entries().is_none());
    }

    #[test]
    fn pq_entry_splitting_joining_and_invalid_key_cases() {
        let id = identity_from_seed([0x33u8; 32]).expect("identity");
        let ek = id.mlkem_ek().unwrap();
        let b64 = encode_pq_ek(ek);
        assert_eq!(b64.len(), 1579);
        assert!(!b64.contains('='));
        assert!(!b64.contains('+'));
        assert!(!b64.contains('/'));

        let pieces = split_pq_entries(ek);
        assert_eq!(pieces.iter().map(String::len).collect::<Vec<_>>(), PQ_PIECE_LENS.to_vec());
        assert_eq!(pieces.concat(), b64);

        let mut texts: Vec<(String, String)> = vec![(MSG_TEXT_KEY.to_owned(), id.public_hex())];
        for (k, v) in pq_text_entries(ek) {
            texts.push((k.to_owned(), v));
        }
        assert_eq!(parse_pq_key_from_texts(&texts), Some(*ek));
        assert!(profile_has_all_msg_entries(&texts, &id));

        // 1. `msg.pq.*` without `msg` -> no v2 key.
        let no_msg: Vec<(String, String)> = texts
            .iter()
            .filter(|(k, _)| k != MSG_TEXT_KEY)
            .cloned()
            .collect();
        assert_eq!(parse_pq_key_from_texts(&no_msg), None);
        assert!(!profile_has_all_msg_entries(&no_msg, &id));

        // 2. Missing piece (`msg.pq.3`) -> no v2 key.
        let missing_piece: Vec<(String, String)> = texts
            .iter()
            .filter(|(k, _)| k != "msg.pq.3")
            .cloned()
            .collect();
        assert_eq!(parse_pq_key_from_texts(&missing_piece), None);
        assert!(!profile_has_all_msg_entries(&missing_piece, &id));

        // 3. `ek` of 1,183 bytes -> rejected.
        let short_b64 = URL_SAFE_NO_PAD.encode(&ek[..MLKEM_EK_LEN - 1]);
        assert!(!check_mlkem_ek_modulus(&ek[..MLKEM_EK_LEN - 1]));
        assert_eq!(decode_pq_ek_b64url(&short_b64), None);
        let short_texts = vec![
            (MSG_TEXT_KEY.to_owned(), id.public_hex()),
            ("msg.pq.1".to_owned(), short_b64[..395].to_owned()),
            ("msg.pq.2".to_owned(), short_b64[395..790].to_owned()),
            ("msg.pq.3".to_owned(), short_b64[790..1185].to_owned()),
            ("msg.pq.4".to_owned(), short_b64[1185..].to_owned()),
        ];
        assert_eq!(parse_pq_key_from_texts(&short_texts), None);

        // 4. Bad modulus (`c0 = 3329` and `c1 = 3329` in first 1,152 bytes) -> rejected.
        let mut bad_c0 = *ek;
        // c0 = 3329 = 0x0d01 -> b0 = 0x01, low nibble of b1 = 0x0d
        bad_c0[0] = 0x01;
        bad_c0[1] = (bad_c0[1] & 0xf0) | 0x0d;
        assert!(!check_mlkem_ek_modulus(&bad_c0));
        let mut bad_c0_texts = vec![(MSG_TEXT_KEY.to_owned(), id.public_hex())];
        for (k, v) in pq_text_entries(&bad_c0) {
            bad_c0_texts.push((k.to_owned(), v));
        }
        assert_eq!(parse_pq_key_from_texts(&bad_c0_texts), None);

        let mut bad_c1 = *ek;
        // c1 = 3329 = 0x0d01 -> high nibble of b1 = 0x1, b2 = 0xd0
        bad_c1[1] = (bad_c1[1] & 0x0f) | 0x10;
        bad_c1[2] = 0xd0;
        assert!(!check_mlkem_ek_modulus(&bad_c1));
        assert_eq!(decode_pq_ek_b64url(&encode_pq_ek(&bad_c1)), None);

        // 5. Padded base64url (`=`) -> rejected.
        let mut padded_texts = texts.clone();
        padded_texts[4].1.push('=');
        assert_eq!(parse_pq_key_from_texts(&padded_texts), None);
    }

    #[test]
    fn seal_v2_padded_hits_its_wire_sizes_and_round_trips() {
        let alice = new_identity().unwrap();
        let bob = new_identity().unwrap();
        let bob_ek = bob.mlkem_ek().unwrap();

        let cases = [
            ("hi".to_owned(), 2048 + V2_OVERHEAD),
            ("a".repeat(600), 2048 + V2_OVERHEAD),
            ("b".repeat(2000), 8192 + V2_OVERHEAD),
            ("\u{0001}".repeat(1900), 15872 + V2_OVERHEAD),
        ];
        for (text, expected_wire_len) in cases {
            let wire = seal_v2_padded(bob.public(), bob_ek, "alice", alice.secret(), &text, 1_794_489_600_000).unwrap();
            assert_eq!(wire[0], MSG_VERSION_V2);
            assert_eq!(wire.len(), expected_wire_len, "v2 wire len for {} bytes", text.len());
            let opened = open(&bob, &wire).expect("v2 opens");
            assert_eq!(opened.version, MSG_VERSION_V2);
            assert_eq!(opened.from, "alice");
            assert_eq!(opened.from_key, alice.public_hex());
            assert_eq!(opened.text, text);
            assert!(opened.authentic);
            assert!(!opened.is_address);
            assert_eq!(opened.id, registry::hex(&wire[1..33]));
        }

        // `open` also opens v1 payloads and drops unknown version bytes.
        let v1_wire = seal_padded(bob.public(), "alice", alice.secret(), "legacy hi", 1_794_489_600_001).unwrap();
        let opened_v1 = open(&bob, &v1_wire).expect("v1 opens via open()");
        assert_eq!(opened_v1.version, MSG_VERSION);
        assert_eq!(opened_v1.text, "legacy hi");
        assert!(opened_v1.authentic);

        let mut bad_ver = v1_wire.clone();
        bad_ver[0] = 0x03;
        assert_eq!(open(&bob, &bad_ver), None);

        // Wrong recipient and legacy v1 identity without seed cannot open v2.
        let v2_wire = seal_v2_padded(bob.public(), bob_ek, "alice", alice.secret(), "secret", 1_794_489_600_002).unwrap();
        assert_eq!(open(&alice, &v2_wire), None);
        let bob_legacy = identity_from_x25519(*bob.secret(), bob.public()).unwrap();
        assert_eq!(open(&bob_legacy, &v2_wire), None);
    }

    #[test]
    fn v2_one_byte_change_anywhere_is_refused() {
        let alice = identity_from_seed([0x41u8; 32]).unwrap();
        let bob = identity_from_seed([0x42u8; 32]).unwrap();
        let eph_secret = [0x43u8; 32];
        let kem_m = [0x44u8; 32];
        let nonce = [0x45u8; 24];

        let wire = seal_v2_with_random(
            bob.public(),
            bob.mlkem_ek().unwrap(),
            "alice",
            alice.secret(),
            "tamper test",
            1_794_489_600_000,
            &eph_secret,
            &kem_m,
            &nonce,
            Some(0),
        )
        .unwrap();
        assert!(open(&bob, &wire).is_some());

        // Representative offsets covering every field: version, eph_pub, kem_ct (start/mid/end),
        // nonce, ciphertext (start/mid), and Poly1305 tag (start/end).
        let offsets = [
            0,
            1,
            32,
            33,
            33 + MLKEM_CT_LEN / 2,
            33 + MLKEM_CT_LEN - 1,
            33 + MLKEM_CT_LEN,
            V2_HEADER_LEN - 1,
            V2_HEADER_LEN,
            V2_HEADER_LEN + 100,
            wire.len() - TAG_LEN,
            wire.len() - 1,
        ];
        for idx in offsets {
            let mut mutated = wire.clone();
            mutated[idx] ^= 0x01;
            assert!(
                open(&bob, &mutated).is_none(),
                "flipping byte at offset {idx} must be refused"
            );
        }

        // Truncated below minimum v2 wire size (1,161 + 2) is refused.
        assert!(open(&bob, &wire[..V2_OVERHEAD + 1]).is_none());
    }

    #[test]
    fn v2_test_vectors_if_present() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/msg_v2_vectors.json");
        if !path.exists() {
            eprintln!("skipping msg_v2_vectors test: {} not present yet", path.display());
            return;
        }
        let raw = std::fs::read_to_string(&path).expect("read msg_v2_vectors.json");
        let doc: Value = serde_json::from_str(&raw).expect("valid msg_v2_vectors.json");
        let vectors = doc
            .as_array()
            .or_else(|| doc.get("vectors").and_then(Value::as_array))
            .or_else(|| doc.get("messages").and_then(Value::as_array))
            .expect("vectors array in msg_v2_vectors.json");

        for (idx, v) in vectors.iter().enumerate() {
            let seed_from = parse_hex32(v["seed_from"].as_str().expect("seed_from")).expect("seed_from hex");
            let seed_to = parse_hex32(v["seed_to"].as_str().expect("seed_to")).expect("seed_to hex");
            let eph_secret = parse_hex32(v["eph_secret"].as_str().expect("eph_secret")).expect("eph_secret hex");
            let kem_m = parse_hex32(v["kem_m"].as_str().expect("kem_m")).expect("kem_m hex");
            let nonce_vec = registry::unhex(v["nonce"].as_str().expect("nonce")).expect("nonce hex");
            let nonce: [u8; 24] = nonce_vec.try_into().expect("24-byte nonce");
            let from = v["from"].as_str().expect("from");
            let text = v["text"].as_str().expect("text");
            let ts = v["ts"].as_u64().expect("ts");
            let expected_b64 = v["to_ek_b64url"].as_str().expect("to_ek_b64url");
            let expected_wire = registry::unhex(v["wire"].as_str().expect("wire")).expect("wire hex");
            let padded = v.get("padded").and_then(Value::as_bool).unwrap_or(true);

            let from_id = identity_from_seed(seed_from).expect("from identity");
            let to_id = identity_from_seed(seed_to).expect("to identity");
            let to_ek = to_id.mlkem_ek().expect("to ek");

            assert_eq!(encode_pq_ek(to_ek), expected_b64, "vector {idx} to_ek_b64url mismatch");

            let pieces = split_pq_entries(to_ek);
            for (i, key) in PQ_TEXT_KEYS.iter().enumerate() {
                let expected_piece = v
                    .get(*key)
                    .or_else(|| v.get("entries").and_then(|e| e.get(*key)))
                    .or_else(|| v.get("texts").and_then(|e| e.get(*key)))
                    .and_then(Value::as_str);
                if let Some(expected_piece) = expected_piece {
                    assert_eq!(pieces[i], expected_piece, "vector {idx} {key} mismatch");
                }
            }
            if let Some(arr) = v.get("msg_pq").or_else(|| v.get("entries")).and_then(Value::as_array) {
                assert_eq!(arr.len(), 4);
                for (i, item) in arr.iter().enumerate() {
                    if let Some(expected_piece) = item.as_str() {
                        assert_eq!(pieces[i], expected_piece, "vector {idx} piece {i} mismatch");
                    }
                }
            }

            let sealed = seal_v2_with_random(
                to_id.public(),
                to_ek,
                from,
                from_id.secret(),
                text,
                ts,
                &eph_secret,
                &kem_m,
                &nonce,
                padded.then_some(0),
            )
            .unwrap_or_else(|e| panic!("vector {idx} seal_v2 failed: {e}"));
            assert_eq!(sealed, expected_wire, "vector {idx} wire bytes differ");

            let opened = open(&to_id, &expected_wire)
                .unwrap_or_else(|| panic!("vector {idx} failed to open"));
            assert_eq!(opened.version, MSG_VERSION_V2);
            assert_eq!(opened.from, from);
            assert_eq!(opened.from_key, from_id.public_hex());
            assert_eq!(opened.text, text);
            assert_eq!(opened.ts, ts);
            assert!(opened.authentic, "vector {idx} auth tag must verify");

            for offset in [0, 1, 33, V2_HEADER_LEN - 1, V2_HEADER_LEN, expected_wire.len() - 1] {
                let mut mutated = expected_wire.clone();
                mutated[offset] ^= 0x80;
                assert!(
                    open(&to_id, &mutated).is_none(),
                    "vector {idx} mutation at {offset} must be refused"
                );
            }
        }
    }

    /// 0.26.2: short messages go out at 3 KB or more, in a size every reader already opens. The
    /// same bytes are opened by the Android app's own decoder in `basecamp/msg-floor.check.mjs`.
    #[test]
    fn floor_vectors_are_what_is_sent_and_open() {
        let (alice, bob) = (identity_from_seed([0x41; 32]).unwrap(), identity_from_seed([0x42; 32]).unwrap());
        let (eph, kem_m, nonce, ts) = ([0x43; 32], [0x44; 32], [0x45; 24], 1_798_480_000_000);
        let v1 = seal_with_shared(bob.public(), "alice", alice.secret(), "hi", ts, &public_key_of(&eph), &dh(&eph, bob.public()).unwrap(), &nonce, Some(SEND_FLOOR_V1)).unwrap();
        let v2 = seal_v2_with_random(bob.public(), bob.mlkem_ek().unwrap(), "alice", alice.secret(), "hi", ts, &eph, &kem_m, &nonce, Some(SEND_FLOOR_V2)).unwrap();
        for (wire, len) in [(&v1, 8_265), (&v2, 3_209)] {
            assert_eq!(wire.len(), len);
            let opened = open(&bob, wire).expect("opens");
            assert_eq!((opened.from.as_str(), opened.text.as_str(), opened.ts, opened.authentic), ("alice", "hi", ts, true));
        }
        let frame = crate::remote_crypto::seal_with(bob.public(), alice.secret(), &[0x46; 32], r#"{"v":1,"t":"unpair"}"#, &eph, &nonce, crate::remote_crypto::SEND_SIZE).unwrap();
        // Fresh ones are the same sizes.
        assert_eq!(seal_padded(bob.public(), "alice", alice.secret(), "hi", ts).unwrap().len(), v1.len());
        assert_eq!(seal_v2_padded(bob.public(), bob.mlkem_ek().unwrap(), "alice", alice.secret(), "hi", ts).unwrap().len(), v2.len());
        let made = json!({
            "note": "Test keys only. What Names 0.26.2 sends for \"hi\" (SEND_FLOOR_V1, SEND_FLOOR_V2).",
            "to_seed": registry::hex(&[0x42; 32]), "to_secret": registry::hex(bob.secret()), "from": "alice", "from_key": alice.public_hex(),
            "text": "hi", "ts": ts, "v1": registry::hex(&v1), "v2": registry::hex(&v2),
            "remote_psk": registry::hex(&[0x46; 32]), "remote_body": { "v": 1, "t": "unpair" }, "remote": registry::hex(&frame),
        });
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/msg_floor_vectors.json");
        if std::env::var_os("NAMES_WRITE_VECTORS").is_some() {
            std::fs::write(&path, serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
        }
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(kept, made);
    }
}
