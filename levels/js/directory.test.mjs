import test from "node:test"
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"
import { dirname, join } from "node:path"

import {
    MAX_SAFE_U64,
    dirSeed,
    entrySeed,
    seenSeed,
    dirAddress,
    entryAddress,
    seenAddress,
    decodeDirectory,
    decodeEntry,
    decodeSeen,
    encodeShare,
    encodeHide,
    hex,
    unhex,
} from "./directory.mjs"

const here = dirname(fileURLToPath(import.meta.url))
const fixtures = JSON.parse(readFileSync(join(here, "fixtures.json"), "utf8"))

test("directory.mjs contains no BigInt, Node, or DOM APIs (Qt V4 safe)", () => {
    const src = readFileSync(join(here, "directory.mjs"), "utf8")
    // Strip single-line comments before checking for forbidden identifiers.
    const code = src.replace(/\/\/.*$/gm, "")
    assert.doesNotMatch(code, /\bBigInt\b/)
    assert.doesNotMatch(code, /\b\d+n\b/)
    assert.doesNotMatch(code, /\bBuffer\b/)
    assert.doesNotMatch(code, /\bTextEncoder\b/)
    assert.doesNotMatch(code, /\bTextDecoder\b/)
    assert.doesNotMatch(code, /\bcrypto\b/)
    assert.doesNotMatch(code, /\bprocess\b/)
    assert.doesNotMatch(code, /\brequire\b/)
})

test("PDA seeds and addresses match Rust fixtures", () => {
    assert.ok(fixtures.cases.length >= 4)
    for (const c of fixtures.cases) {
        assert.equal(hex(dirSeed()), c.dir_seed_hex)
        assert.equal(dirAddress(c.program), c.dir_address)
        assert.equal(hex(entrySeed(c.entry.index)), c.entry_seed_hex)
        assert.equal(entryAddress(c.program, c.entry.index), c.entry_address)
        assert.equal(hex(seenSeed(c.entry.cid)), c.seen_seed_hex)
        assert.equal(seenAddress(c.program, c.entry.cid), c.seen_address)
    }
})

test("decodeDirectory, decodeEntry and decodeSeen match Rust fixtures", () => {
    for (const c of fixtures.cases) {
        // Test with both plain Array and Uint8Array inputs.
        const dirBytes = unhex(c.directory_hex)
        assert.deepEqual(decodeDirectory(dirBytes), c.directory)
        assert.deepEqual(decodeDirectory(Uint8Array.from(dirBytes)), c.directory)

        const entryBytes = unhex(c.entry_hex)
        assert.deepEqual(decodeEntry(entryBytes), c.entry)
        assert.deepEqual(decodeEntry(Uint8Array.from(entryBytes)), c.entry)

        const seenBytes = unhex(c.seen_hex)
        assert.deepEqual(decodeSeen(seenBytes), c.seen)
    }
})

test("encodeShare and encodeHide match Rust borsh bytes", () => {
    for (const c of fixtures.cases) {
        assert.equal(hex(encodeShare(c.share)), c.share_msg_hex)
        // Also verify camelCase nameId alias and raw byte array name_id.
        const alt = {
            ...c.share,
            name_id: undefined,
            nameId: unhex(c.share.name_id),
        }
        assert.equal(hex(encodeShare(alt)), c.share_msg_hex)
        assert.equal(hex(encodeHide(c.hide_index)), c.hide_msg_hex)
    }
})

test("u64 values above 2^53 - 1 are refused on decode and encode", () => {
    assert.throws(() => decodeDirectory(unhex(fixtures.overflow.dir_2_53_hex)), /2\^53/)
    assert.throws(() => decodeDirectory(unhex(fixtures.overflow.dir_2_53_plus_1_hex)), /2\^53/)
    assert.throws(() => decodeDirectory(unhex(fixtures.overflow.dir_u64_max_hex)), /2\^53/)
    assert.throws(() => decodeEntry(unhex(fixtures.overflow.entry_2_53_plus_1_hex)), /2\^53/)

    assert.throws(() => encodeHide(MAX_SAFE_U64 + 1))
    assert.throws(() => encodeHide(-1))
    assert.throws(() => encodeHide(1.5))
    assert.throws(() => entryAddress(fixtures.cases[0].program, MAX_SAFE_U64 + 1))
})

test("malformed records are refused", () => {
    const validDir = unhex(fixtures.cases[0].directory_hex)
    const validEntry = unhex(fixtures.cases[0].entry_hex)

    // Truncated
    assert.throws(() => decodeDirectory(validDir.slice(0, -1)), /truncated/)
    assert.throws(() => decodeEntry(validEntry.slice(0, -1)), /truncated/)

    // Trailing byte
    assert.throws(() => decodeDirectory(validDir.concat([0])), /trailing/)
    assert.throws(() => decodeEntry(validEntry.concat([0])), /trailing/)

    // Unknown version
    const badDirVersion = validDir.slice()
    badDirVersion[0] = 2
    assert.throws(() => decodeDirectory(badDirVersion), /version/)

    const badEntryVersion = validEntry.slice()
    badEntryVersion[0] = 99
    assert.throws(() => decodeEntry(badEntryVersion), /version/)

    // Invalid bool byte in Entry.hidden (last byte)
    const badBool = validEntry.slice()
    badBool[badBool.length - 1] = 2
    assert.throws(() => decodeEntry(badBool), /bool/)
})
