//! Names Remote v1: sealed frames between a phone and the Basecamp it is paired with
//! (docs/remote/REMOTE-V1.md). The Rust twin of the phone app's `remote-crypto.js`, pinned byte for
//! byte by `testdata/remote_vectors.json`.
//!
//! Frames travel on the ordinary Names Messages inbox topic. Their first byte (0x10) is one no
//! Names Messages version uses, so they are never taken for a chat.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

use crate::msg_crypto::{constant_time_eq, dh, hkdf_sha256, public_key_of};
use crate::registry;

pub const FRAME: u8 = 0x10;
/// The plaintext sizes a frame may have.
pub const PAD: [usize; 3] = [512, 2048, 8192];
pub const QR_PREFIX: &str = "names-pair:1:";
const HEAD: usize = 1 + 32 + 24;
const INNER: usize = 32 + 32 + 4;
const TAG: usize = 16;

type Key = [u8; 32];

/// Whether `payload` can be a frame: its first byte and one of the three sizes. Anything that
/// begins with the byte is kept away from chats, whatever its size.
pub fn looks_whole(payload: &[u8]) -> bool {
    payload.first() == Some(&FRAME) && PAD.iter().any(|size| payload.len() == HEAD + size + TAG)
}

fn frame_key(eph_shared: &Key, psk: &Key, eph: &Key, to: &Key) -> Key {
    hkdf_sha256(&[&eph_shared[..], &psk[..]].concat(), &[&eph[..], &to[..]].concat(), b"names/remote/v1/frame")
}

fn auth_tag(shared: &Key, head: &[u8], from: &[u8], len: &[u8], body: &[u8]) -> Key {
    let key = hkdf_sha256(shared, &[], b"names/remote/v1/auth");
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key).expect("HMAC accepts a 32-byte key");
    for part in [head, from, len, body] {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// The size every frame is sent at: the delivery node often holds smaller messages for 10 to 12 s
/// (Logos issue 80). Any of `PAD` is read on both sides (0.26.2).
pub(crate) const SEND_SIZE: usize = 8192;

/// Seals `body` (JSON text) from the holder of `from_secret` to `to`.
pub fn seal(to: &Key, from_secret: &Key, psk: &Key, body: &str) -> Result<Vec<u8>, String> {
    seal_with(to, from_secret, psk, body, &registry::fresh_bytes::<32>()?, &registry::fresh_bytes::<24>()?, SEND_SIZE)
}

/// `seal` with the ephemeral secret, the nonce and the smallest size given (the test vectors').
pub(crate) fn seal_with(to: &Key, from_secret: &Key, psk: &Key, body: &str, eph: &Key, nonce: &[u8; 24], floor: usize) -> Result<Vec<u8>, String> {
    let text = body.as_bytes();
    let size = *PAD.iter().find(|size| **size >= floor.max(INNER + text.len())).ok_or("too long for one frame")?;
    let (eph_pub, from) = (public_key_of(eph), public_key_of(from_secret));
    let mut head = Vec::with_capacity(HEAD + size + TAG);
    head.push(FRAME);
    head.extend_from_slice(&eph_pub);
    head.extend_from_slice(nonce);
    let len = u32::try_from(text.len()).map_err(|_| "too long for one frame")?.to_be_bytes();
    let mut plain = Vec::with_capacity(size);
    plain.extend_from_slice(&from);
    plain.extend_from_slice(&auth_tag(&dh(from_secret, to)?, &head, &from, &len, text));
    plain.extend_from_slice(&len);
    plain.extend_from_slice(text);
    plain.resize(size, 0);
    let cipher = XChaCha20Poly1305::new_from_slice(&frame_key(&dh(eph, to)?, psk, &eph_pub, to)).map_err(|_| "bad key")?;
    let sealed = cipher.encrypt(XNonce::from_slice(nonce), Payload { msg: &plain, aad: &head }).map_err(|_| "couldn't seal the frame")?;
    head.extend_from_slice(&sealed);
    Ok(head)
}

/// An opened frame. `from` is proven to have sealed it, but the caller must still match it to the
/// phone it is pinned to. `id` is the ephemeral key: one per sealed frame.
#[derive(Debug)]
pub struct Opened {
    pub from: Key,
    pub body: Value,
    pub id: Key,
}

/// Opens a frame with one `psk`; None for anything wrong.
pub fn open(secret: &Key, psk: &Key, frame: &[u8]) -> Option<Opened> {
    if !looks_whole(frame) {
        return None;
    }
    let (head, sealed) = frame.split_at(HEAD);
    let me = public_key_of(secret);
    let eph: Key = head[1..33].try_into().ok()?;
    let cipher = XChaCha20Poly1305::new_from_slice(&frame_key(&dh(secret, &eph).ok()?, psk, &eph, &me)).ok()?;
    let plain = cipher.decrypt(XNonce::from_slice(&head[33..]), Payload { msg: sealed, aad: head }).ok()?;
    let from: Key = plain[..32].try_into().ok()?;
    let len = &plain[64..INNER];
    let n = usize::try_from(u32::from_be_bytes(len.try_into().ok()?)).ok()?;
    if n > plain.len() - INNER {
        return None;
    }
    let (text, rest) = plain[INNER..].split_at(n);
    if rest.iter().any(|b| *b != 0) {
        return None;
    }
    if !constant_time_eq(&plain[32..64], &auth_tag(&dh(secret, &from).ok()?, head, &from, len, text)) {
        return None;
    }
    let body: Value = serde_json::from_slice(text).ok()?;
    body.is_object().then_some(Opened { from, body, id: eph })
}

/// The QR's text: the computer's messaging key, the one-time secret and when it ends (unix seconds).
pub fn encode_offer(computer: &Key, secret: &Key, exp: u64) -> String {
    format!("{QR_PREFIX}{}", URL_SAFE_NO_PAD.encode([&computer[..], &secret[..], &exp.to_be_bytes()[..]].concat()))
}

/// The key every frame after `pair.request` is sealed with.
pub fn link_key(secret: &Key, computer: &Key, phone: &Key) -> Key {
    hkdf_sha256(secret, &[&computer[..], &phone[..]].concat(), b"names/remote/v1/link")
}

/// The six digits both screens show, which the person compares. `nonce` is the computer's, made once
/// the phone's key is fixed: nobody can search beforehand for a key that gives the same digits.
pub fn pair_code(secret: &Key, nonce: &Key, computer: &Key, phone: &Key) -> String {
    // HKDF's first 8 bytes don't depend on how many are asked for.
    let derived = hkdf_sha256(&[&secret[..], &nonce[..]].concat(), &[&computer[..], &phone[..]].concat(), b"names/remote/v1/code");
    let number = u64::from_be_bytes(derived[..8].try_into().expect("8 bytes"));
    format!("{:06}", number % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vectors() -> Value {
        serde_json::from_str(include_str!("../testdata/remote_vectors.json")).unwrap()
    }

    fn key(value: &Value) -> Key {
        registry::unhex(value.as_str().unwrap()).unwrap().try_into().unwrap()
    }

    #[test]
    fn remote_vectors_pairing() {
        let v = vectors();
        let (secret, computer, phone) = (key(&v["secret"]), key(&v["computer"]), key(&v["phone"]));
        assert_eq!(public_key_of(&key(&v["computer_secret"])), computer);
        assert_eq!(public_key_of(&key(&v["phone_secret"])), phone);
        assert_eq!(encode_offer(&computer, &secret, v["exp"].as_u64().unwrap()), v["qr"]);
        assert_eq!(registry::hex(&link_key(&secret, &computer, &phone)), v["link"]);
        assert_eq!(pair_code(&secret, &key(&v["check_nonce"]), &computer, &phone), v["code"]);
    }

    /// The check value in docs/remote/REMOTE-V1.md, Pairing.
    #[test]
    fn remote_pair_code_is_the_specs_check_value() {
        assert_eq!(pair_code(&[0x11; 32], &[0x44; 32], &[0x22; 32], &[0x33; 32]), "192325");
        assert_ne!(pair_code(&[0x11; 32], &[0x45; 32], &[0x22; 32], &[0x33; 32]), "192325", "the nonce counts");
    }

    #[test]
    fn remote_vectors_good_frames_seal_and_open_byte_for_byte() {
        let v = vectors();
        let frames = v["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 5);
        for f in frames {
            let what = f["name"].as_str().unwrap();
            let body = f["body"].as_str().unwrap();
            let nonce: [u8; 24] = registry::unhex(f["nonce"].as_str().unwrap()).unwrap().try_into().unwrap();
            let (to, from_secret, psk) = (key(&f["to"]), key(&f["from_secret"]), key(&f["psk"]));
            let sealed = seal_with(&to, &from_secret, &psk, body, &key(&f["eph_secret"]), &nonce, 0).unwrap();
            // At the size frames are sent with it opens to the same.
            let sent = seal_with(&to, &from_secret, &psk, body, &key(&f["eph_secret"]), &nonce, SEND_SIZE).unwrap();
            assert_eq!(sent.len(), HEAD + SEND_SIZE + TAG, "{what}");
            assert_eq!(registry::hex(&sealed), f["frame"].as_str().unwrap(), "{what}");
            let secret = [&v["computer_secret"], &v["phone_secret"]].into_iter().map(key).find(|s| public_key_of(s) == to).unwrap();
            assert_eq!(open(&secret, &psk, &sent).expect(what).body, open(&secret, &psk, &sealed).expect(what).body);
            let opened = open(&secret, &psk, &sealed).expect(what);
            assert_eq!(opened.from, public_key_of(&from_secret), "{what}");
            assert_eq!(opened.body, serde_json::from_str::<Value>(body).unwrap(), "{what}");
            assert_eq!(opened.id, public_key_of(&key(&f["eph_secret"])), "{what}");
        }
    }

    #[test]
    fn remote_vectors_bad_frames_are_refused() {
        let v = vectors();
        let bad = v["bad"].as_array().unwrap();
        assert!(bad.len() >= 7);
        for f in bad {
            let frame = registry::unhex(f["frame"].as_str().unwrap()).unwrap();
            for secret in [&v["computer_secret"], &v["phone_secret"]] {
                assert!(open(&key(secret), &key(&f["psk"]), &frame).is_none(), "{}", f["name"]);
            }
        }
    }

    /// Seals `plain` as it is, so the checks behind the cipher are reached.
    fn seal_raw(to: &Key, psk: &Key, plain: impl FnOnce(&[u8]) -> Vec<u8>) -> Vec<u8> {
        let (eph, nonce) = ([7u8; 32], [8u8; 24]);
        let eph_pub = public_key_of(&eph);
        let mut head = vec![FRAME];
        head.extend_from_slice(&eph_pub);
        head.extend_from_slice(&nonce);
        let plain = plain(&head);
        let cipher = XChaCha20Poly1305::new_from_slice(&frame_key(&dh(&eph, to).unwrap(), psk, &eph_pub, to)).unwrap();
        let sealed = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: &plain, aad: &head }).unwrap();
        head.extend_from_slice(&sealed);
        head
    }

    #[test]
    fn remote_open_refuses_what_is_wrong_inside_the_seal() {
        let (me, phone, psk) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        let to = public_key_of(&me);
        let from = public_key_of(&phone);
        let inner = |claimed: Key, proof: Key, text: &str, len: u32, size: usize, last: u8| {
            seal_raw(&to, &psk, |head| {
                let len = len.to_be_bytes();
                let mut plain = claimed.to_vec();
                plain.extend_from_slice(&auth_tag(&dh(&proof, &to).unwrap(), head, &claimed, &len, text.as_bytes()));
                plain.extend_from_slice(&len);
                plain.extend_from_slice(text.as_bytes());
                plain.resize(size, 0);
                plain[size - 1] = last;
                plain
            })
        };
        assert!(open(&me, &psk, &inner(from, phone, "{}", 2, 512, 0)).is_some(), "the helper makes a good frame");
        assert!(open(&me, &psk, &inner(from, phone, "{}", 2, 512, 1)).is_none(), "nonzero padding");
        assert!(open(&me, &psk, &inner(from, phone, "{}", 2, 600, 0)).is_none(), "another plain size");
        assert!(open(&me, &psk, &inner(from, phone, "{}", u32::MAX, 512, 0)).is_none(), "a length past the end");
        assert!(open(&me, &psk, &inner(from, [9u8; 32], "{}", 2, 512, 0)).is_none(), "someone else claiming the phone's key");
        for text in ["[]", "7", "\"x\"", "null", "{", ""] {
            assert!(open(&me, &psk, &inner(from, phone, text, u32::try_from(text.len()).unwrap(), 512, 0)).is_none(), "not an object: {text}");
        }
        // Low-order keys: as the sender, and as the ephemeral key.
        let low = seal_raw(&to, &psk, |head| {
            let mut plain = vec![0u8; 32];
            plain.extend_from_slice(&auth_tag(&[0; 32], head, &[0; 32], &2u32.to_be_bytes(), b"{}"));
            plain.extend_from_slice(&2u32.to_be_bytes());
            plain.extend_from_slice(b"{}");
            plain.resize(512, 0);
            plain
        });
        assert!(open(&me, &psk, &low).is_none());
        let mut low = inner(from, phone, "{}", 2, 512, 0);
        low[1..33].fill(0);
        assert!(open(&me, &psk, &low).is_none());
        assert!(seal(&[0; 32], &me, &psk, "{}").is_err());
        assert!(seal(&to, &me, &psk, &"x".repeat(8192 - INNER + 1)).is_err());
    }
}
