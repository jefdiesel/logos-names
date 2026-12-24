// Reader and instruction encoder for the Level Builder public directory on LEZ
// (`levels/core/src/lib.rs`, crate `level_directory_core`).
//
// Plain ES module with no dependencies, written for Qt's QML JS engine (V4)
// as well as Node: NO BigInt, no Node APIs, no DOM/Web Crypto APIs.
//
// All PDA derivations, borsh decoders and instruction encoders are cross-checked
// against Rust via `levels/js/fixtures.json` (`levels/core/tests/js_fixtures.rs`
// and `levels/js/directory.test.mjs`).

// ── Constants (levels/core/src/lib.rs) ──────────────────────────────────────────────

export const VERSION = 1
export const KIND_LEVEL = 1
export const KIND_GAME = 2
export const MAX_CID_LEN = 100
export const MAX_KEY_LEN = 32
export const MAX_TITLE_LEN = 64
export const MIN_WIDTH = 1
export const MAX_WIDTH = 65535
export const MIN_HEIGHT = 1
export const MAX_HEIGHT = 1024
export const MIN_BYTES = 1
export const MAX_BYTES = 16 * 1024 * 1024
export const MAX_DIFFICULTY = 5
export const TIME_WINDOW_MS = 10 * 60 * 1000
export const MAX_SAFE_U64 = 9007199254740991 // 2^53 - 1

export const DIR_DOMAIN = "logos-levels/v1/dir"
export const ENTRY_DOMAIN = "logos-levels/v1/entry/"
export const CID_DOMAIN = "logos-levels/v1/cid/"

// `/LEE/v0.2/AccountId/PDA/` zero-padded to 32 bytes (lee_core `for_public_pda`).
const PDA_PREFIX = "/LEE/v0.2/AccountId/PDA/"

// ── Bytes and UTF-8 ─────────────────────────────────────────────────────────────────

function toByteArray(bytes, label) {
    if (!bytes || typeof bytes.length !== "number") {
        throw new Error((label || "bytes") + " must be a byte array")
    }
    var out = new Array(bytes.length)
    for (var i = 0; i < bytes.length; i++) {
        var b = bytes[i]
        if (typeof b !== "number" || b < 0 || b > 255 || Math.floor(b) !== b) {
            throw new Error((label || "bytes") + " contains an invalid byte")
        }
        out[i] = b
    }
    return out
}

/// Encodes a JS string as UTF-8 bytes (lone surrogates become U+FFFD).
export function utf8(text) {
    var s = String(text)
    var out = []
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
            var d = s.charCodeAt(i + 1)
            if (d >= 0xdc00 && d <= 0xdfff) {
                c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00)
                i++
            } else {
                c = 0xfffd
            }
        } else if (c >= 0xd800 && c <= 0xdfff) {
            c = 0xfffd
        }
        if (c < 0x80) {
            out.push(c)
        } else if (c < 0x800) {
            out.push(0xc0 | (c >> 6), 0x80 | (c & 63))
        } else if (c < 0x10000) {
            out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63))
        } else {
            out.push(
                0xf0 | (c >> 18),
                0x80 | ((c >> 12) & 63),
                0x80 | ((c >> 6) & 63),
                0x80 | (c & 63)
            )
        }
    }
    return out
}

/// Decodes strict UTF-8 bytes to a JS string; throws on malformed sequences.
export function fromUtf8(bytes) {
    var out = ""
    for (var i = 0; i < bytes.length;) {
        var b = bytes[i]
        var c, n, min
        if (b < 0x80) {
            c = b; n = 0; min = 0
        } else if ((b & 0xe0) === 0xc0) {
            c = b & 31; n = 1; min = 0x80
        } else if ((b & 0xf0) === 0xe0) {
            c = b & 15; n = 2; min = 0x800
        } else if ((b & 0xf8) === 0xf0) {
            c = b & 7; n = 3; min = 0x10000
        } else {
            throw new Error("invalid UTF-8")
        }
        for (var k = 1; k <= n; k++) {
            var x = bytes[i + k]
            if (x === undefined || (x & 0xc0) !== 0x80) throw new Error("invalid UTF-8")
            c = (c << 6) | (x & 63)
        }
        if (c < min || c > 0x10ffff || (c >= 0xd800 && c <= 0xdfff)) {
            throw new Error("invalid UTF-8")
        }
        i += n + 1
        if (c >= 0x10000) {
            c -= 0x10000
            out += String.fromCharCode(0xd800 + (c >> 10), 0xdc00 + (c & 1023))
        } else {
            out += String.fromCharCode(c)
        }
    }
    return out
}

export function hex(bytes) {
    var out = ""
    for (var i = 0; i < bytes.length; i++) {
        var b = bytes[i]
        out += (b < 16 ? "0" : "") + b.toString(16)
    }
    return out
}

export function unhex(text) {
    var digits = String(text).replace(/^0x/i, "")
    if (digits.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(digits)) {
        throw new Error("not hexadecimal")
    }
    var out = []
    for (var i = 0; i < digits.length; i += 2) {
        out.push(parseInt(digits.slice(i, i + 2), 16))
    }
    return out
}

// ── SHA-256 (FIPS 180-4, pure JS, no BigInt) ────────────────────────────────────────

const K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
]

/// SHA-256 of a byte array (Array or Uint8Array), returning a 32-byte Array.
export function sha256(bytes) {
    var padded = Array.prototype.slice.call(bytes)
    var len = padded.length
    padded.push(0x80)
    while (padded.length % 64 !== 56) padded.push(0)
    var bits = len * 8
    var high = Math.floor(bits / 0x100000000)
    var low = (bits - high * 0x100000000) >>> 0
    padded.push(
        (high >>> 24) & 255, (high >>> 16) & 255, (high >>> 8) & 255, high & 255,
        (low >>> 24) & 255, (low >>> 16) & 255, (low >>> 8) & 255, low & 255
    )
    var h = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19
    ]
    var w = new Array(64)
    for (var off = 0; off < padded.length; off += 64) {
        for (var t = 0; t < 16; t++) {
            w[t] =
                (padded[off + 4 * t] << 24) |
                (padded[off + 4 * t + 1] << 16) |
                (padded[off + 4 * t + 2] << 8) |
                padded[off + 4 * t + 3]
        }
        for (t = 16; t < 64; t++) {
            var x = w[t - 15], y = w[t - 2]
            var s0 = ((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3)
            var s1 = ((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10)
            w[t] = (w[t - 16] + s0 + w[t - 7] + s1) | 0
        }
        var a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], k = h[7]
        for (t = 0; t < 64; t++) {
            var S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7))
            var ch = (e & f) ^ (~e & g)
            var t1 = (k + S1 + ch + K[t] + w[t]) | 0
            var S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10))
            var maj = (a & b) ^ (a & c) ^ (b & c)
            var t2 = (S0 + maj) | 0
            k = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0
        }
        h[0] = (h[0] + a) | 0; h[1] = (h[1] + b) | 0; h[2] = (h[2] + c) | 0; h[3] = (h[3] + d) | 0
        h[4] = (h[4] + e) | 0; h[5] = (h[5] + f) | 0; h[6] = (h[6] + g) | 0; h[7] = (h[7] + k) | 0
    }
    var out = []
    for (var i = 0; i < 8; i++) {
        out.push((h[i] >>> 24) & 255, (h[i] >>> 16) & 255, (h[i] >>> 8) & 255, h[i] & 255)
    }
    return out
}

// ── Base58 (Bitcoin alphabet), as LEZ writes account IDs ────────────────────────────

const ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

export function base58(bytes) {
    var digits = [0]
    for (var i = 0; i < bytes.length; i++) {
        var carry = bytes[i]
        for (var j = 0; j < digits.length; j++) {
            carry += digits[j] * 256
            digits[j] = carry % 58
            carry = Math.floor(carry / 58)
        }
        while (carry > 0) {
            digits.push(carry % 58)
            carry = Math.floor(carry / 58)
        }
    }
    var out = ""
    for (var z = 0; z < bytes.length && bytes[z] === 0; z++) out += "1"
    if (z === bytes.length) return out
    for (var d = digits.length - 1; d >= 0; d--) out += ALPHABET[digits[d]]
    return out
}

export function unbase58(text) {
    var s = String(text)
    var bytes = [0]
    for (var i = 0; i < s.length; i++) {
        var value = ALPHABET.indexOf(s[i])
        if (value < 0) throw new Error("not base58")
        var carry = value
        for (var j = 0; j < bytes.length; j++) {
            carry += bytes[j] * 58
            bytes[j] = carry & 255
            carry >>= 8
        }
        while (carry > 0) {
            bytes.push(carry & 255)
            carry >>= 8
        }
    }
    var zeros = 0
    while (zeros < s.length && s[zeros] === "1") zeros++
    while (bytes.length > 1 && bytes[bytes.length - 1] === 0) bytes.pop()
    if (bytes.length === 1 && bytes[0] === 0) bytes = []
    var out = []
    for (var z = 0; z < zeros; z++) out.push(0)
    for (var k = bytes.length - 1; k >= 0; k--) out.push(bytes[k])
    return out
}

/// Returns the 32 bytes of a LEZ account/program ID (base58 string, `Public/<id>`, or 32-byte array).
export function accountBytes(value) {
    if (typeof value === "string") {
        var bare = value.trim().replace(/^Public\//, "")
        if (/^Private\//.test(bare)) throw new Error("expected a public account ID")
        var bytes = unbase58(bare)
        if (bytes.length !== 32) throw new Error("account ID must be 32 bytes")
        return bytes
    }
    var arr = toByteArray(value, "account ID")
    if (arr.length !== 32) throw new Error("account ID must be 32 bytes")
    return arr
}

/// Returns 32 raw bytes from either a 64-char hex string or a 32-byte array.
function bytes32(value, label) {
    var arr = typeof value === "string" ? unhex(value) : toByteArray(value, label)
    if (arr.length !== 32) throw new Error((label || "value") + " must be 32 bytes")
    return arr
}

// ── Integer helpers (no BigInt) ─────────────────────────────────────────────────────

function checkSafeU64(n, label) {
    if (typeof n !== "number" || !isFinite(n) || n < 0 || Math.floor(n) !== n || n > MAX_SAFE_U64) {
        throw new Error((label || "u64") + " must be a whole number in 0..=" + MAX_SAFE_U64)
    }
}

function checkUint(n, max, label) {
    if (typeof n !== "number" || !isFinite(n) || n < 0 || Math.floor(n) !== n || n > max) {
        throw new Error((label || "integer") + " must be a whole number in 0..=" + max)
    }
}

function u64BeBytes(n) {
    checkSafeU64(n, "index")
    var high = Math.floor(n / 0x100000000)
    var low = (n - high * 0x100000000) >>> 0
    return [
        (high >>> 24) & 255, (high >>> 16) & 255, (high >>> 8) & 255, high & 255,
        (low >>> 24) & 255, (low >>> 16) & 255, (low >>> 8) & 255, low & 255
    ]
}

// ── PDA derivation (matches level_directory_core & lee_core::AccountId::for_public_pda)

function pad32(ascii) {
    var bytes = utf8(ascii)
    if (bytes.length > 32) throw new Error("prefix exceeds 32 bytes")
    while (bytes.length < 32) bytes.push(0)
    return bytes
}

const PDA_PREFIX_BYTES = pad32(PDA_PREFIX)
const DIR_DOMAIN_BYTES = utf8(DIR_DOMAIN)
const ENTRY_DOMAIN_BYTES = utf8(ENTRY_DOMAIN)
const CID_DOMAIN_BYTES = utf8(CID_DOMAIN)

export function dirSeed() {
    return sha256(DIR_DOMAIN_BYTES)
}

export function entrySeed(index) {
    return sha256(ENTRY_DOMAIN_BYTES.concat(u64BeBytes(index)))
}

export function seenSeed(cid) {
    return sha256(CID_DOMAIN_BYTES.concat(sha256(utf8(cid))))
}

/// `AccountId::for_public_pda(program, seed)`.
export function pda(programBytes, seedBytes) {
    return sha256(PDA_PREFIX_BYTES.concat(programBytes, seedBytes))
}

export function dirAddress(programId) {
    return base58(pda(accountBytes(programId), dirSeed()))
}

export function entryAddress(programId, index) {
    return base58(pda(accountBytes(programId), entrySeed(index)))
}

export function seenAddress(programId, cid) {
    return base58(pda(accountBytes(programId), seenSeed(cid)))
}

// ── Borsh decoder ───────────────────────────────────────────────────────────────────

function Reader(raw) {
    var bytes = toByteArray(raw, "record")
    var at = 0
    function take(n) {
        if (at + n > bytes.length) throw new Error("record is truncated")
        var part = bytes.slice(at, at + n)
        at += n
        return part
    }
    function readU8() {
        return take(1)[0]
    }
    function readU16() {
        var b = take(2)
        return b[0] | (b[1] << 8)
    }
    function readU32() {
        var b = take(4)
        return (b[0] | (b[1] << 8) | (b[2] << 16)) + b[3] * 0x1000000
    }
    function readU64() {
        var low = readU32()
        var high = readU32()
        // Refuse values >= 2^53 (above Number.MAX_SAFE_INTEGER) so numbers stay exact.
        if (high > 0x1fffff) {
            throw new Error("u64 value exceeds 2^53 - 1")
        }
        return high * 0x100000000 + low
    }
    function readBool() {
        var b = readU8()
        if (b === 0) return false
        if (b === 1) return true
        throw new Error("invalid bool byte")
    }
    function readString() {
        return fromUtf8(take(readU32()))
    }
    function readHex32() {
        return hex(take(32))
    }
    function readAccount() {
        return base58(take(32))
    }
    return {
        u8: readU8,
        u16: readU16,
        u32: readU32,
        u64: readU64,
        bool: readBool,
        string: readString,
        hex32: readHex32,
        account: readAccount,
        done: function() { return at === bytes.length }
    }
}

/// Decodes a borsh `Directory { version, count }`.
export function decodeDirectory(bytes) {
    var r = Reader(bytes)
    var version = r.u8()
    if (version !== VERSION) throw new Error("unsupported directory version: " + version)
    var count = r.u64()
    if (!r.done()) throw new Error("directory has trailing bytes")
    return { version: version, count: count }
}

/// Decodes a borsh `Entry`.
export function decodeEntry(bytes) {
    var r = Reader(bytes)
    var version = r.u8()
    if (version !== VERSION) throw new Error("unsupported entry version: " + version)
    var entry = {
        version: version,
        index: r.u64(),
        cid: r.string(),
        kind: r.u8(),
        key: r.string(),
        title: r.string(),
        name_id: r.hex32(),
        name: r.string(),
        author: r.account(),
        width: r.u32(),
        height: r.u16(),
        bytes: r.u32(),
        difficulty: r.u8(),
        at: r.u64(),
        hidden: r.bool()
    }
    if (!r.done()) throw new Error("entry has trailing bytes")
    return entry
}

/// Decodes a borsh `Seen { version, index }`.
export function decodeSeen(bytes) {
    var r = Reader(bytes)
    var version = r.u8()
    if (version !== VERSION) throw new Error("unsupported seen version: " + version)
    var index = r.u64()
    if (!r.done()) throw new Error("seen marker has trailing bytes")
    return { version: version, index: index }
}

// ── Borsh instruction encoder ───────────────────────────────────────────────────────

function writeU8(out, n, label) {
    checkUint(n, 0xff, label)
    out.push(n & 255)
}

function writeU16(out, n, label) {
    checkUint(n, 0xffff, label)
    out.push(n & 255, (n >>> 8) & 255)
}

function writeU32(out, n, label) {
    checkUint(n, 0xffffffff, label)
    out.push(n & 255, (n >>> 8) & 255, (n >>> 16) & 255, (n >>> 24) & 255)
}

function writeU64(out, n, label) {
    checkSafeU64(n, label)
    var high = Math.floor(n / 0x100000000)
    var low = (n - high * 0x100000000) >>> 0
    writeU32(out, low, label)
    writeU32(out, high, label)
}

function writeString(out, text) {
    var bytes = utf8(text)
    writeU32(out, bytes.length, "string length")
    for (var i = 0; i < bytes.length; i++) out.push(bytes[i])
}

/// Encodes `Message::Instruction(Instruction::Share { ... })` as a byte array.
/// Pass an object `{ name_id, kind, cid, key, title, name, width, height, bytes, difficulty, now }`.
/// (`nameId` is accepted as an alias for `name_id`.)
export function encodeShare(params) {
    if (!params || typeof params !== "object") {
        throw new Error("encodeShare expects a params object")
    }
    var rawNameId = params.name_id !== undefined ? params.name_id : params.nameId
    var nameId = bytes32(rawNameId, "name_id")
    var out = [0, 0] // Message::Instruction (0), Instruction::Share (0)
    for (var i = 0; i < 32; i++) out.push(nameId[i])
    writeU8(out, params.kind, "kind")
    writeString(out, params.cid)
    writeString(out, params.key)
    writeString(out, params.title)
    writeString(out, params.name)
    writeU32(out, params.width, "width")
    writeU16(out, params.height, "height")
    writeU32(out, params.bytes, "bytes")
    writeU8(out, params.difficulty, "difficulty")
    writeU64(out, params.now, "now")
    return out
}

/// Encodes `Message::Instruction(Instruction::Hide { index })` as a byte array.
export function encodeHide(index) {
    var out = [0, 1] // Message::Instruction (0), Instruction::Hide (1)
    writeU64(out, index, "index")
    return out
}
