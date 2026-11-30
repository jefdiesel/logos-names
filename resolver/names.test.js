// Run with: node --test resolver/names.test.js
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { afterEach, test } from "node:test";
import { argon2id } from "@noble/hashes/argon2.js";
import {
  GRACE_MS,
  base58Decode,
  base58Encode,
  decodeMarketBucket,
  decodeNameRecord,
  decodePage,
  decodePageContent,
  decodePrimaryName,
  decodeProfile,
  decodeSettings,
  decodeSiteBucket,
  decodeSiteDirHeader,
  decodeSubnameRecord,
  deriveName,
  forwardOf,
  encodePageContent,
  encodeProfile,
  isValidLabel,
  isValidName,
  normalizeName,
  ownerTag,
  openSealed,
  pageAddress,
  priceTierForLen,
  readActorState,
  recordAddress,
  resolveName,
  resolvePage,
  reverseLookup,
  seal,
  splitSubname,
  subnamePageAddress,
  subnameRecordAddress,
  tieredId,
} from "./names.js";

const RPC_URL = "http://sequencer.test";
const PROGRAM = base58Encode(new Uint8Array(32).fill(7));
const OWNER = base58Encode(new Uint8Array(32).fill(1));
const ACCOUNT = base58Encode(new Uint8Array(32).fill(2));
const STRANGER = base58Encode(new Uint8Array(32).fill(3));
const NONCE = Uint8Array.from({ length: 12 }, (_, index) => index);
const COUNTING_ID = Uint8Array.from({ length: 32 }, (_, index) => index);
// When the fixtures' names expire: far ahead of the real clock, for the tests that do not pass `now`.
const EXPIRES = Date.UTC(2100, 0, 1);

const toHex = (bytes) => Buffer.from(bytes).toString("hex");

// The vectors of SPEC.md section 10. They are asserted in seal/src/lib.rs too,
// so Rust and JavaScript must agree.
const JEF_ID = "7041d9e447f06bdfe327d870402b1524cfe38bd03445b8fc3d0e87bc978eb763";
const JEF_KEY = "aad91a1a3dd0fb56a213212fbea58fe25d9139db42fc59ce2116c3cfa3440088";
// [name, id, key]; the masters are in the Rust test.
const DERIVATIONS = [
  ["jef", JEF_ID, JEF_KEY],
  ["logos", "4a8bf61b00dbc63907a935aa15ed534bb32d866978aa1f2128f9b6f37e0c4025", "d67dd628fa51fa62bd32ea82c3e9ff1b67f93b01103be956eaebc52f1699df44"],
  ["a", "24b73f0b70605c7f27fb91f9952b550e13c4cc38dcf325be45442d1a2cb085b4", "cd9ded7c94d52743db4ee67152766480be5bb5199e83b6696e502cf818933150"],
  ["abcdefghijklmnopqrstuvwxyz012345", "0044f00be946536689d83e364ac25462c65c615d74059652d1f3e2977bd75403", "79c7aa8c06d4983a59b235915ae4f5767918824a9150d5d8b576761b7d3654f6"],
  ["a-b-c", "707decf4fde6d9fb61d255c23b34e042c846a0f4b0834151dcb2c1ef4160e849", "e3666a8572f7cabe94f6717491bff34c70eeca216436a142185bd8a86b6ccf31"],
];
const PROFILE = { name: "jef", account: ACCOUNT, npk: null, vpk: null, texts: { chat: "hi" } };
const SEALED_PROFILE =
  "000102030405060708090a0b7a39f7ff67b20894263a28d040c0f2711c04ba247fcf5cb107e27b59" +
  "05b8a0664b28cd25512addcb74af3efa5a8d6eb3bbb8e89fb8dba0aa2739252efed2be01ab019998" +
  "a07d416c788d8c9b699891e85bedd1118da7089377220bdb0ab8ae29661bf20e006c5fbffb222237" +
  "2ea0a2589ed49023186a77e9afee1af338f4a2377afa40da018789ca715318d981b556f71f9640eb" +
  "d056d8dcbe2b71845b45a578721ccc2c889df37b926c7da5a5202dbf3d50dc04883673134ce0772f" +
  "bcd7fbc8f31f455bb39b3d867d5e6772c86e59f42a9d04ffaacaa6119b1156d238665c0cf50028a9" +
  "cbf8b3189fc45a15a724c5775a835a8ccdff6a573d8e046d78e847b7da5668bc8529aedb3bdc70a9" +
  "9db9b9b4";
const PAGE = { contentType: "text/plain", body: new TextEncoder().encode("hi") };
const SEALED_PAGE =
  "000102030405060708090a0b7339f7ff79b216e10b4846b32bacf2731e06d04f8cf43af535da58e9" +
  "92f033cb16a471d0";

const jef = await deriveName("jef");
const JEF_SLOT_ID = await tieredId(jef.id, priceTierForLen("jef".length));
/** What jef's record keeps for its holder `OWNER` (bound to its v7/v8 `slotId`). */
const OWNER_TAG = await ownerTag(JEF_SLOT_ID, OWNER);

test("a name derives its identifier and key", async () => {
  assert.equal(toHex(jef.id), JEF_ID);
  assert.equal(toHex(jef.key), JEF_KEY);
  for (const [name, id, key] of DERIVATIONS) {
    const derived = await deriveName(name);
    assert.equal(toHex(derived.id), id, name);
    assert.equal(toHex(derived.key), key, name);
  }
  await assert.rejects(deriveName("Not Valid"), /invalid name/);
  await assert.rejects(deriveName("a--b"), /invalid name/);
  await assert.rejects(deriveName("a.b.c"), /invalid name/);
});

// RFC 9106 section 5.3 (Argon2id, version 0x13, with a secret and associated
// data): checks the Argon2id implementation itself, as the Rust test does.
test("Argon2id matches RFC 9106", () => {
  const tag = argon2id(new Uint8Array(32).fill(1), new Uint8Array(16).fill(2), {
    t: 3,
    m: 32,
    p: 4,
    dkLen: 32,
    version: 0x13,
    key: new Uint8Array(8).fill(3),
    personalization: new Uint8Array(12).fill(4),
  });
  assert.equal(toHex(tag), "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659");
});

test("addresses match the Rust implementation", async () => {
  assert.equal(base58Encode(new Uint8Array(32).fill(7)), "US517G5965aydkZ46HS38QLi7UQiSojurfbQfKCELFx");
  assert.equal(await recordAddress(PROGRAM, jef.id), "5b5xVGob2GYvrq21MSuxm1MfieucDEy9yxhDwdXndbpD");
  assert.equal(await pageAddress(PROGRAM, jef.id), "HEES9BpNxrAtwxFkyEQTEnjUcSr7usgbefeqiYJsG9mY");
  assert.equal(await recordAddress(PROGRAM, COUNTING_ID), "7bwwvMLtxqqNYiXsd5bYaq8e31E1odYf6jAK5z7tmUdd");
  assert.equal(await pageAddress(PROGRAM, COUNTING_ID), "8M4vmdxCXL4eS8QXiHSdbeUUPt5Vbx1UVjLcv2cPk9Y5");
  await assert.rejects(recordAddress(PROGRAM, "jef"), /32 bytes/);
});

test("base58 round-trips, including leading zero bytes", () => {
  const id = "CbgR6tj5kWx5oziiFptM7jMvrQeYY3Mzaao6ciuhSr2r";
  assert.equal(base58Encode(base58Decode(id)), id);
  assert.equal(base58Encode(new Uint8Array(32)), "1".repeat(32));
  assert.equal(base58Decode("1".repeat(32)).length, 32);
});

test("names are restricted to a safe charset (v7/v8: no --, one-level subnames <= 62)", () => {
  for (const good of ["a", "jef", "jef-2", "a".repeat(32)]) {
    assert.ok(isValidLabel(good), good);
    assert.ok(isValidName(good), good);
  }
  for (const sub of ["blog.alice", "a.b", `${"a".repeat(30)}.${"b".repeat(31)}`]) {
    assert.ok(!isValidLabel(sub), `not a top-level label: ${sub}`);
    assert.ok(isValidName(sub), `valid subname: ${sub}`);
  }
  assert.deepEqual(splitSubname("blog.alice"), { label: "blog", parent: "alice" });
  assert.equal(splitSubname("alice"), null);
  assert.equal(splitSubname("a.b.c"), null);
  assert.equal(splitSubname(`${"a".repeat(31)}.${"b".repeat(31)}`), null, "63 > 62");
  for (const bad of ["", "Jef", "a--b", "blog--alice", "a--b.alice", "blog.a--b", "a.b.c", "-jef", "jef-", "j f", "a".repeat(33), `${"a".repeat(31)}.${"b".repeat(31)}`, 42]) {
    assert.ok(!isValidName(bad), String(bad));
  }
});

test("typed names are normalised to the bare name", () => {
  for (const typed of ["jef", "jef.lez", "Jef.LEZ", "  jef.lez  ", "@jef", "lns:jef", "lns://jef", "LNS:@Jef.lez"]) {
    assert.equal(normalizeName(typed), "jef");
  }
  assert.equal(normalizeName("lns://Blog.Alice"), "blog.alice");
  assert.equal(normalizeName("jef.lez.lez"), "jef.lez");
  assert.ok(!isValidLabel(normalizeName("jef.eth")));
  assert.ok(!isValidName(normalizeName(".lez")));
  // Only ASCII is lowered: the Kelvin sign lowers to `k` in Unicode, and must not here.
  assert.ok(!isValidName(normalizeName("Kate")));
});

test("a profile encodes padded, seals to the vector and opens again", async () => {
  const plaintext = encodeProfile(PROFILE);
  assert.equal(plaintext.length, 256);
  assert.ok(plaintext.subarray(63).every((byte) => byte === 0));
  assert.notEqual(plaintext[62], 0);

  const sealed = await seal(jef.key, plaintext, "record", NONCE);
  assert.equal(toHex(sealed), SEALED_PROFILE);
  assert.deepEqual(decodeProfile(await openSealed(jef.key, sealed, "record")), PROFILE);
});

test("a page seals to the vector and opens again", async () => {
  const sealed = await seal(jef.key, encodePageContent(PAGE), "page", NONCE);
  assert.equal(toHex(sealed), SEALED_PAGE);
  assert.deepEqual(decodePageContent(await openSealed(jef.key, sealed, "page")), PAGE);
});

test("a profile round-trips with every field set and pads to the next block", () => {
  const full = {
    name: "ada",
    account: ACCOUNT,
    npk: "ab".repeat(32),
    vpk: "cd".repeat(1184),
    texts: { chat: "é".repeat(200), "myapp.setting": "" },
  };
  const plaintext = encodeProfile(full);
  assert.equal(plaintext.length, 1792);
  assert.deepEqual(decodeProfile(plaintext), full);
  assert.equal(encodeProfile({ name: "ada" }).length, 256);
  assert.throws(() => decodeProfile(Uint8Array.of(9, 0, 0, 0)), /truncated/);
});

test("sealed data opens only with its key, untouched, as its own kind", async () => {
  const sealed = Buffer.from(SEALED_PROFILE, "hex");
  const { key: otherKey } = await deriveName("ada");
  assert.equal(await openSealed(otherKey, sealed, "record"), null);
  assert.equal(await openSealed(jef.key, sealed, "page"), null);
  for (const position of [0, 12, sealed.length - 1]) {
    const tampered = Uint8Array.from(sealed);
    tampered[position] ^= 1;
    assert.equal(await openSealed(jef.key, tampered, "record"), null, `byte ${position}`);
  }
  assert.equal(await openSealed(jef.key, sealed.subarray(0, 27), "record"), null);
  assert.equal(await openSealed(jef.key, new Uint8Array(0), "record"), null);
  await assert.rejects(openSealed(jef.key, sealed, "profile"), /unknown kind/);
});

test("sealing uses a fresh nonce each time", async () => {
  const first = await seal(jef.key, encodePageContent(PAGE), "page");
  const second = await seal(jef.key, encodePageContent(PAGE), "page");
  assert.notEqual(toHex(first.subarray(0, 12)), toHex(second.subarray(0, 12)));
  assert.deepEqual(decodePageContent(await openSealed(jef.key, first, "page")), PAGE);
});

/** Minimal borsh writer mirroring the on-chain layouts in core/src/lib.rs. */
function borsh(...parts) {
  const chunks = parts.map((part) => {
    if (typeof part === "number") return Uint8Array.of(part);
    if (typeof part === "string") part = new TextEncoder().encode(part);
    return [...Uint8Array.of(part.length, part.length >> 8, 0, 0), ...part];
  });
  return Uint8Array.from(chunks.flatMap((chunk) => [...chunk]));
}

/** A `NameRecord` shard: the owner tag goes in raw, then the expiry, then the sealed bytes length-prefixed. */
function recordShard(tag, sealed, expires = EXPIRES) {
  const expiry = new Uint8Array(8);
  new DataView(expiry.buffer).setBigUint64(0, BigInt(expires), true);
  const tagBytes = tag.match(/../g).map((pair) => parseInt(pair, 16));
  return Uint8Array.from([3, ...tagBytes, ...expiry, ...borsh(sealed)]);
}

test("the on-chain layouts decode, and truncated data is refused", () => {
  const sealed = Uint8Array.of(0xee, 0xff);
  assert.deepEqual(decodeNameRecord(recordShard(OWNER_TAG, sealed)), {
    version: 3,
    ownerTag: OWNER_TAG,
    expires: EXPIRES,
    sealed,
    claimed: false,
  });
  assert.equal(decodeNameRecord(recordShard(OWNER_TAG, sealed, 0x0102030405)).expires, 0x0102030405);
  assert.deepEqual(decodePage(borsh(2, sealed)), { version: 2, sealed });
  assert.deepEqual(decodePrimaryName(borsh(2, "jef")), { version: 2, name: "jef" });
  assert.throws(() => decodeNameRecord(Uint8Array.of(2, 9, 0, 0, 0)), /truncated/);
  assert.throws(() => decodeNameRecord(recordShard(OWNER_TAG, sealed).subarray(0, 40)), /truncated/);
});

test("a version 6 record ends with whether it was claimed", () => {
  const sealed = Uint8Array.of(0xee, 0xff);
  const record = (claimed) => {
    const bytes = recordShard(OWNER_TAG, sealed);
    bytes[0] = 6;
    return Uint8Array.from([...bytes, claimed]);
  };
  assert.equal(decodeNameRecord(record(0)).claimed, false);
  const claimed = decodeNameRecord(record(1));
  assert.equal(claimed.claimed, true);
  assert.equal(claimed.version, 6);
  assert.deepEqual(claimed.sealed, sealed);
  assert.throws(() => decodeNameRecord(record(2)), /not a boolean/);
  assert.throws(() => decodeNameRecord(record(1).subarray(0, 46)), /truncated/);
});

test("settings decode, with claims from version 6", () => {
  const u128 = (value) => [value, ...new Array(15).fill(0)];
  const base = [
    ...new Array(32).fill(1),
    ...new Array(32).fill(2),
    ...u128(1),
    ...u128(2),
    ...u128(3),
    1,
    ...u128(4),
    ...u128(5),
  ];
  const old = decodeSettings(Uint8Array.from([5, ...base]));
  assert.equal(old.mode, 1);
  assert.deepEqual(old.prices, [1n, 2n, 3n]);
  assert.deepEqual(old.deposits, [4n, 5n]);
  assert.equal(old.claimsUntil, 0);
  assert.equal(old.claimsRoot, null);
  const until = [0x05, 0x04, 0x03, 0x02, 0x01, 0, 0, 0];
  const current = decodeSettings(
    Uint8Array.from([6, ...base, ...new Array(32).fill(0xab), ...until, ...new Array(32).fill(7)]),
  );
  assert.equal(current.claimsRoot, "ab".repeat(32));
  assert.equal(current.claimsUntil, 0x0102030405);
  assert.equal(current.claimsProgram, PROGRAM);
});

test("what the real engine stored reads back, in the shape the RPC serves it", async () => {
  // gateway/app-src/vectors: transactions engine-run.mjs built with the browser's code, run
  // through the LEZ v0.4.0 state machine with the registry and lez_nft v3 guests.
  const report = JSON.parse(readFileSync(new URL("../gateway/app-src/vectors/engine-report.json", import.meta.url)));
  const views = report.views;
  const [[program, state]] = Object.entries(views.claimedRecord.data.actor_states);
  const answer = (result) => {
    globalThis.fetch = async () => Response.json({ jsonrpc: "2.0", id: 1, result });
  };
  // `lns_js_vectors run` already refused the report unless every step ended as expected.

  answer(views.claimedRecord);
  const record = decodeNameRecord(await readActorState(RPC_URL, program, "any"));
  assert.equal(record.version, 8);
  assert.equal(record.claimed, true);
  assert.equal(record.sealed.length, 284);
  assert.ok(record.expires >= Number.MAX_SAFE_INTEGER);
  assert.equal(record.nftTokenId.length, 64);
  assert.ok(state.length > 0);

  answer(views.settings);
  const settings = decodeSettings(await readActorState(RPC_URL, program, "any"));
  assert.equal(settings.version, 8);
  assert.equal(settings.mode, 0);
  assert.equal(settings.nftProgram, report.nftProgram);
  assert.equal(settings.premiumStart, 64_000_000n);
  assert.equal(settings.claimsUntil, report.claimsUntil);

  answer(views.reverse);
  assert.equal(decodePrimaryName(await readActorState(RPC_URL, program, "any")).name, "alice");

  // Registered by the app's register.js for a year, sealed for real, stored by the real guest.
  answer(views.namedRecord);
  const named = decodeNameRecord(await readActorState(RPC_URL, program, "any"));
  assert.equal(named.priceTier, 2);
  assert.equal(named.listing, null);
  const resolved = await resolveName(RPC_URL, program, "alice-lns", 1_800_000_000_000);
  assert.deepEqual(resolved, {
    name: "alice-lns",
    expires: named.expires,
    lapsed: false,
    account: report.account,
    npk: null,
    vpk: null,
    texts: {},
  });
  // Its tied NFT exists under the NFT program; the released name's record and NFT are gone,
  // and the sale emptied the market bucket.
  assert.ok(views.namedToken.data.actor_states[report.nftProgram].length > 0);
  assert.equal(views.releasedRecord.data.actor_states[program].length, 0);
  assert.equal(views.releasedToken.data.actor_states[report.nftProgram].length, 0);
  assert.equal(views.marketBucket.data.actor_states[program].length, 0);
  // The lapsed name's old NFT burned and the re-registration minted a new one.
  assert.equal(views.lapsedToken.data.actor_states[report.nftProgram].length, 0);
  assert.ok(views.reRegisteredToken.data.actor_states[report.nftProgram].length > 0);
  answer(views.reRegisteredRecord);
  const reRegistered = decodeNameRecord(await readActorState(RPC_URL, program, "any"));
  assert.equal(reRegistered.listing, null);
  assert.notEqual(reRegistered.generation, "00".repeat(32));
  answer(views.siteHeader);
  const header = decodeSiteDirHeader(await readActorState(RPC_URL, program, "any"));
  assert.equal(header.totalListed, 0, "the buy took the site out of the directory");

  // The year fees and the 2.5% sale fee reached the treasury; 97.5% the seller's payout account.
  const salePrice = BigInt(report.salePrice);
  const fee = (salePrice + 39n) / 40n;
  const balances = Object.values(report.balances).map(BigInt);
  // Two year registrations, two 30-day ones, the sale fee and the re-release premium.
  const treasuryTotal = 1n + 2n * BigInt(report.yearPrice) + 2n * BigInt(report.thirtyDays) + fee + BigInt(report.premium);
  assert.ok(BigInt(report.premium) > 0n, "the lapsed name cost a premium");
  assert.ok(balances.includes(treasuryTotal), "treasury");
  assert.ok(balances.includes(1n + salePrice - fee), "payout");

  // The selected actor has no state on an account that exists, and an account that doesn't.
  answer(views.emptyActor);
  assert.equal((await readActorState(RPC_URL, program, "any")).length, 0);
  assert.equal(views.missing, null);
  answer(views.missing);
  assert.equal((await readActorState(RPC_URL, program, "any")).length, 0);
});

/**
 * Stands in for a LEZ 0.4 sequencer: `accounts` maps an account ID to the bytes
 * of the registry's actor state on it. `getAccountView` is null for an account
 * that isn't on the chain, and holds only the selected actor state otherwise,
 * empty when it has none. Returns the account IDs that were asked for.
 */
function stubSequencer(accounts, { shards = false } = {}) {
  const asked = [];
  globalThis.fetch = async (url, { body }) => {
    assert.equal(url, RPC_URL);
    const { id, method, params } = JSON.parse(body);
    assert.equal(method, "getAccountView");
    const { account_id: accountId, program_account_id: program } = params[0];
    assert.equal(program, PROGRAM);
    asked.push(accountId);
    const state = accounts[accountId];
    if (state === undefined && !shards) return Response.json({ jsonrpc: "2.0", id, result: null });
    const selected = { [program]: [...(state ?? [])] };
    const data = shards ? { shards: selected } : { actor_states: selected };
    return Response.json({ jsonrpc: "2.0", id, result: { nonce: 0, data } });
  };
  return asked;
}

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
});

const JEF_RECORD = await recordAddress(PROGRAM, JEF_SLOT_ID);
const JEF_PAGE = await pageAddress(PROGRAM, JEF_SLOT_ID);
const RESOLVED = {
  name: "jef",
  expires: EXPIRES,
  lapsed: false,
  account: ACCOUNT,
  npk: null,
  vpk: null,
  texts: { chat: "hi" },
};
const NOTHING_SET = { ...RESOLVED, account: null, texts: {} };

test("a LEZ 0.3 sequencer's shards read the same", async () => {
  const record = recordShard(OWNER_TAG, Buffer.from(SEALED_PROFILE, "hex"));
  const asked = stubSequencer({ [JEF_RECORD]: record }, { shards: true });
  assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef"), RESOLVED);
  assert.deepEqual(asked, [JEF_RECORD]);
  stubSequencer({}, { shards: true });
  assert.equal(await resolveName(RPC_URL, PROGRAM, "jef"), null);
});

test("a name resolves with one read of its record account", async () => {
  const asked = stubSequencer({ [JEF_RECORD]: recordShard(OWNER_TAG, Buffer.from(SEALED_PROFILE, "hex")) });
  assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef"), RESOLVED);
  assert.deepEqual(asked, [JEF_RECORD]);
});

test("an unregistered name resolves to null", async () => {
  stubSequencer({});
  assert.equal(await resolveName(RPC_URL, PROGRAM, "jef"), null);
  await assert.rejects(resolveName(RPC_URL, PROGRAM, "Jef.lez"), /invalid name/);
});

test("a record with nothing readable in it is a registered name with nothing set", async () => {
  stubSequencer({ [JEF_RECORD]: recordShard(OWNER_TAG, new Uint8Array(0)) });
  assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef"), NOTHING_SET);

  // Sealed under another name's key.
  const { key: otherKey } = await deriveName("ada");
  stubSequencer({ [JEF_RECORD]: recordShard(OWNER_TAG, await seal(otherKey, encodeProfile(PROFILE), "record")) });
  assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef"), NOTHING_SET);

  // Sealed under the right key, but the profile names another name.
  const foreign = encodeProfile({ ...PROFILE, name: "ada" });
  stubSequencer({ [JEF_RECORD]: recordShard(OWNER_TAG, await seal(jef.key, foreign, "record")) });
  assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef"), NOTHING_SET);
});

test("a page resolves, and a missing or unreadable one is null", async () => {
  const record = recordShard(OWNER_TAG, Buffer.from(SEALED_PROFILE, "hex"));
  const page = borsh(2, Buffer.from(SEALED_PAGE, "hex"));
  const asked = stubSequencer({ [JEF_RECORD]: record, [JEF_PAGE]: page });
  assert.deepEqual(await resolvePage(RPC_URL, PROGRAM, "jef"), PAGE);
  assert.deepEqual(asked, [JEF_RECORD, JEF_PAGE]);

  stubSequencer({ [JEF_RECORD]: record });
  assert.equal(await resolvePage(RPC_URL, PROGRAM, "jef"), null);
  stubSequencer({ [JEF_RECORD]: record, [JEF_PAGE]: borsh(2, new Uint8Array(0)) });
  assert.equal(await resolvePage(RPC_URL, PROGRAM, "jef"), null);
  stubSequencer({ [JEF_RECORD]: record, [JEF_PAGE]: borsh(2, Buffer.from(SEALED_PROFILE, "hex")) });
  assert.equal(await resolvePage(RPC_URL, PROGRAM, "jef"), null);

  // A page is only served for a registered name, and is not read for any other.
  const askedUnregistered = stubSequencer({ [JEF_PAGE]: page });
  assert.equal(await resolvePage(RPC_URL, PROGRAM, "jef"), null);
  assert.deepEqual(askedUnregistered, [JEF_RECORD]);
});

/** A sequencer holding `jef` with a profile, a page and reverse records, expiring at `EXPIRES`. */
function stubHeldName() {
  const claim = borsh(2, "jef");
  return stubSequencer({
    [JEF_RECORD]: recordShard(OWNER_TAG, Buffer.from(SEALED_PROFILE, "hex")),
    [JEF_PAGE]: borsh(2, Buffer.from(SEALED_PAGE, "hex")),
    [OWNER]: claim,
    [ACCOUNT]: claim,
  });
}

test("a name is active until the moment it expires", async () => {
  stubHeldName();
  for (const now of [0, EXPIRES - 1]) {
    assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef", now), RESOLVED, `now ${now}`);
    assert.deepEqual(await resolvePage(RPC_URL, PROGRAM, "jef", now), PAGE);
    assert.equal(await reverseLookup(RPC_URL, PROGRAM, ACCOUNT, now), "jef");
  }
});

test("a name in its grace period still resolves, flagged as lapsed", async () => {
  stubHeldName();
  for (const now of [EXPIRES, EXPIRES + GRACE_MS - 1]) {
    const resolved = await resolveName(RPC_URL, PROGRAM, "jef", now);
    assert.deepEqual(resolved, { ...RESOLVED, lapsed: true }, `now ${now}`);
    assert.deepEqual(await resolvePage(RPC_URL, PROGRAM, "jef", now), PAGE);
    assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER, now), "jef");
  }

  // Nothing set is flagged the same way.
  stubSequencer({ [JEF_RECORD]: recordShard(OWNER_TAG, new Uint8Array(0)) });
  assert.deepEqual(await resolveName(RPC_URL, PROGRAM, "jef", EXPIRES), { ...NOTHING_SET, lapsed: true });
});

test("a name past its grace period is unregistered, whatever its record still holds", async () => {
  assert.equal(GRACE_MS, 30 * 24 * 60 * 60 * 1000);
  for (const now of [EXPIRES + GRACE_MS, EXPIRES + GRACE_MS + 1, Number.MAX_SAFE_INTEGER]) {
    const asked = stubHeldName();
    assert.equal(await resolveName(RPC_URL, PROGRAM, "jef", now), null, `now ${now}`);
    assert.equal(await resolvePage(RPC_URL, PROGRAM, "jef", now), null);
    assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER, now), null);
    assert.equal(await reverseLookup(RPC_URL, PROGRAM, ACCOUNT, now), null);
    // The page of such a name is not even read.
    assert.ok(!asked.includes(JEF_PAGE));
  }
});

test("without a time given, the reader's own clock decides", async () => {
  const sealed = Buffer.from(SEALED_PROFILE, "hex");
  const accounts = { [JEF_PAGE]: borsh(2, Buffer.from(SEALED_PAGE, "hex")), [OWNER]: borsh(2, "jef") };

  const inGrace = Date.now() - 60_000;
  stubSequencer({ ...accounts, [JEF_RECORD]: recordShard(OWNER_TAG, sealed, inGrace) });
  const resolved = await resolveName(RPC_URL, PROGRAM, "jef");
  assert.deepEqual(resolved, { ...RESOLVED, expires: inGrace, lapsed: true });
  assert.deepEqual(await resolvePage(RPC_URL, PROGRAM, "jef"), PAGE);
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), "jef");

  stubSequencer({ ...accounts, [JEF_RECORD]: recordShard(OWNER_TAG, sealed, inGrace - GRACE_MS) });
  assert.equal(await resolveName(RPC_URL, PROGRAM, "jef"), null);
  assert.equal(await resolvePage(RPC_URL, PROGRAM, "jef"), null);
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), null);
});

test("a reverse record counts only when the name points back", async () => {
  const sealed = Buffer.from(SEALED_PROFILE, "hex");
  const claim = borsh(2, "jef");
  const accounts = {
    [JEF_RECORD]: recordShard(OWNER_TAG, sealed),
    [OWNER]: claim,
    [ACCOUNT]: claim,
    [STRANGER]: claim,
  };

  const asked = stubSequencer(accounts);
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), "jef");
  assert.deepEqual(asked, [OWNER, JEF_RECORD]);
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, ACCOUNT), "jef");
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, STRANGER), null);

  // The owner still counts when the profile is empty; the account it used to name does not.
  stubSequencer({ ...accounts, [JEF_RECORD]: recordShard(OWNER_TAG, new Uint8Array(0)) });
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), "jef");
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, ACCOUNT), null);
});

test("the owner tag binds an account to one name, and a lookup never shows it", async () => {
  const ada = await deriveName("ada");
  assert.match(OWNER_TAG, /^[0-9a-f]{64}$/);
  assert.notEqual(await ownerTag(ada.id, OWNER), OWNER_TAG);
  stubSequencer({ [JEF_RECORD]: recordShard(OWNER_TAG, new Uint8Array(0)) });
  const resolved = await resolveName(RPC_URL, PROGRAM, "jef", EXPIRES - 1);
  assert.equal(JSON.stringify(resolved).includes(OWNER), false);
  assert.equal(JSON.stringify(resolved).includes(OWNER_TAG), false);
});

test("an account with no reverse record, or one that claims nothing usable, has no name", async () => {
  stubSequencer({});
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), null);
  // The name was released: the claim is left behind, the record is gone.
  stubSequencer({ [OWNER]: borsh(2, "jef") });
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), null);
  const asked = stubSequencer({ [OWNER]: borsh(2, "Jef.lez") });
  assert.equal(await reverseLookup(RPC_URL, PROGRAM, OWNER), null);
  assert.deepEqual(asked, [OWNER]);
});

test("a forward names another valid name, one hop (SPEC.md §7)", () => {
  const record = (texts) => ({ name: "nameswallet", texts });
  assert.equal(forwardOf(record({ forward: "names" })), "names");
  assert.equal(forwardOf(record({ forward: " @Names " })), "names", "normalised");
  assert.equal(forwardOf(record({ forward: "nameswallet" })), null, "not to itself");
  for (const bad of ["", "-bad", "a b", "a--b", "x".repeat(33)]) assert.equal(forwardOf(record({ forward: bad })), null, bad);
  assert.equal(forwardOf(record({})), null);
  assert.equal(forwardOf(null), null);
});

// ---------- v7 / v8 codecs and subname resolution ----------

function u64Le(n) {
  const out = new Uint8Array(8);
  new DataView(out.buffer).setBigUint64(0, BigInt(n), true);
  return out;
}
function u128Le(n) {
  let v = BigInt(n);
  const out = new Uint8Array(16);
  for (let i = 0; i < 16; i += 1) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}
const u16Le = (n) => Uint8Array.of(n & 0xff, (n >>> 8) & 0xff);
const u32Le = (n) => Uint8Array.of(n & 0xff, (n >>> 8) & 0xff, (n >>> 16) & 0xff, (n >>> 24) & 0xff);
const vec = (bytes) => Uint8Array.from([...u32Le(bytes.length), ...bytes]);
const str = (text) => vec(new TextEncoder().encode(text));

test("v7 and v8 NameRecord, SubnameRecord, Settings, MarketBucket, SiteDirHeader, SiteBucket decode", () => {
  // Pinned v7 NameRecord vector from notes/SUBNAMES.md §2.4
  const v7RecBytes = Uint8Array.from([
    7, ...new Array(32).fill(1), ...new Array(8).fill(0xff), ...vec([0xee]),
    0, 0, ...new Array(32).fill(0x99),
    1, ...u128Le(100_000n), ...new Array(32).fill(2),
  ]);
  const v7Rec = decodeNameRecord(v7RecBytes);
  assert.equal(v7Rec.version, 7);
  assert.equal(v7Rec.priceTier, 0);
  assert.equal(v7Rec.generation, "99".repeat(32));
  assert.deepEqual(v7Rec.subnameSale, { price: 100_000n, payout: ACCOUNT });

  // v8 NameRecord with listing, nft, and siteListed
  const v8RecBytes = Uint8Array.from([
    8, ...new Array(32).fill(1), ...u64Le(EXPIRES), ...vec([0xee]),
    0, 2, ...new Array(32).fill(0xaa),
    0, // subname_sale = None
    ...new Array(32).fill(0xbb), // nft_token_id
    1, // nft_shielded = true
    1, ...u128Le(500_000n), ...new Array(32).fill(2), 1, ...u64Le(EXPIRES - 1000), ...u64Le(3), 1, // listing
    ...u64Le(4), // listing_nonce
    1, ...u16Le(2), // site_listed = Some(2)
  ]);
  const v8Rec = decodeNameRecord(v8RecBytes);
  assert.equal(v8Rec.version, 8);
  assert.equal(v8Rec.priceTier, 2);
  assert.equal(v8Rec.nftTokenId, "bb".repeat(32));
  assert.equal(v8Rec.nftShielded, true);
  assert.deepEqual(v8Rec.listing, {
    price: 500_000n,
    payTo: ACCOUNT,
    expiresAt: EXPIRES - 1000,
    nonce: 3,
    inMarket: true,
  });
  assert.equal(v8Rec.listingNonce, 4);
  assert.equal(v8Rec.siteListed, 2);

  // Pinned SubnameRecord vectors from notes/SUBNAMES.md §2.4
  const permSub = decodeSubnameRecord(Uint8Array.from([8, ...new Array(32).fill(2), 0, ...vec([0xee])]));
  assert.deepEqual(permSub.kind, { type: "permanent" });
  assert.deepEqual(permSub.sealed, Uint8Array.of(0xee));
  const revSub = decodeSubnameRecord(Uint8Array.from([8, ...new Array(32).fill(2), 1, ...new Array(32).fill(0x99), ...vec([])]));
  assert.deepEqual(revSub.kind, { type: "revocable", parentGeneration: "99".repeat(32) });

  // v8 Settings (3x4 prices + premiumStart + nftProgram)
  const prices = [];
  for (let i = 1; i <= 12; i += 1) prices.push(...u128Le(BigInt(i)));
  const v8Settings = decodeSettings(Uint8Array.from([
    8, ...new Array(32).fill(1), ...new Array(32).fill(2),
    ...prices,
    0, // mode = fee
    ...u128Le(10n), ...u128Le(20n),
    ...new Array(32).fill(0xab), ...u64Le(12345), ...new Array(32).fill(7),
    ...u128Le(4_000_000_000n),
    ...new Array(32).fill(8),
  ]));
  assert.equal(v8Settings.version, 8);
  assert.deepEqual(v8Settings.prices, [
    [1n, 2n, 3n, 4n],
    [5n, 6n, 7n, 8n],
    [9n, 10n, 11n, 12n],
  ]);
  assert.equal(v8Settings.premiumStart, 4_000_000_000n);
  assert.equal(v8Settings.nftProgram, base58Encode(new Uint8Array(32).fill(8)));

  // MarketBucket
  const market = decodeMarketBucket(Uint8Array.from([
    8, ...u32Le(1),
    ...new Array(32).fill(0x11), ...u128Le(1_000_000n), ...new Array(32).fill(2),
    0, ...u64Le(EXPIRES), 0, ...u64Le(5), ...new Array(32).fill(0x22),
    1, ...str("alice"),
  ]));
  assert.equal(market.entries.length, 1);
  assert.equal(market.entries[0].price, 1_000_000n);
  assert.equal(market.entries[0].displayName, "alice");
  assert.equal(market.entries[0].nonce, 5);

  // SiteDirHeader & SiteBucket
  const header = decodeSiteDirHeader(Uint8Array.from([
    8, ...Array.from({ length: 16 }, (_, i) => [...u16Le(i)]).flat(), ...u32Le(42),
  ]));
  assert.equal(header.totalListed, 42);
  assert.equal(header.activePage[5], 5);

  const siteBucket = decodeSiteBucket(Uint8Array.from([
    8, ...u32Le(1),
    ...new Array(32).fill(0x33), ...str("alice"), ...str("Alice Blog"), ...u64Le(1000), ...u64Le(EXPIRES),
  ]));
  assert.deepEqual(siteBucket.entries[0], {
    id: "33".repeat(32),
    name: "alice",
    title: "Alice Blog",
    updatedAt: 1000,
    nameExpires: EXPIRES,
  });
});

test("subnames resolve for permanent and revocable records, and dead revocable subnames return null", async () => {
  const sub = await deriveName("blog.jef");
  const subRecordAddr = await subnameRecordAddress(PROGRAM, JEF_SLOT_ID, sub.id);
  const subPageAddr = await subnamePageAddress(PROGRAM, JEF_SLOT_ID, sub.id);
  const subProfile = { name: "blog.jef", account: ACCOUNT, npk: null, vpk: null, texts: { cid: "bafy123" } };
  const sealedSub = await seal(sub.key, encodeProfile(subProfile), "record", NONCE);
  const sealedSubPage = await seal(sub.key, encodePageContent(PAGE), "page", NONCE);
  const gen = new Array(32).fill(0x77);
  const parentRec = Uint8Array.from([
    8, ...Buffer.from(OWNER_TAG, "hex"), ...u64Le(EXPIRES), ...vec([]),
    0, 0, ...gen, 0, ...new Array(32).fill(0x88), 0, 0, ...u64Le(0), 0,
  ]);
  const permSubRec = Uint8Array.from([8, ...new Array(32).fill(2), 0, ...vec(sealedSub)]);
  const revSubRec = Uint8Array.from([8, ...new Array(32).fill(2), 1, ...gen, ...vec(sealedSub)]);
  const staleRevSubRec = Uint8Array.from([8, ...new Array(32).fill(2), 1, ...new Array(32).fill(0x66), ...vec(sealedSub)]);

  // Permanent subname resolves even without parent record
  stubSequencer({ [subRecordAddr]: permSubRec, [subPageAddr]: borsh(8, sealedSubPage) });
  const permResolved = await resolveName(RPC_URL, PROGRAM, "blog.jef", EXPIRES - 1);
  assert.deepEqual(permResolved, { name: "blog.jef", expires: null, lapsed: false, account: ACCOUNT, npk: null, vpk: null, texts: { cid: "bafy123" } });
  assert.deepEqual(await resolvePage(RPC_URL, PROGRAM, "blog.jef", EXPIRES - 1), PAGE);

  // Revocable subname resolves when parent matches generation and is alive
  stubSequencer({ [JEF_RECORD]: parentRec, [subRecordAddr]: revSubRec, [subPageAddr]: borsh(8, sealedSubPage) });
  const revResolved = await resolveName(RPC_URL, PROGRAM, "blog.jef", EXPIRES - 1);
  assert.equal(revResolved.expires, EXPIRES);
  assert.equal(revResolved.lapsed, false);
  assert.deepEqual(await resolvePage(RPC_URL, PROGRAM, "blog.jef", EXPIRES - 1), PAGE);

  // Revocable subname returns null if parent generation rotated (transfer) or parent past grace or missing
  stubSequencer({ [JEF_RECORD]: parentRec, [subRecordAddr]: staleRevSubRec });
  assert.equal(await resolveName(RPC_URL, PROGRAM, "blog.jef", EXPIRES - 1), null);
  stubSequencer({ [JEF_RECORD]: parentRec, [subRecordAddr]: revSubRec });
  assert.equal(await resolveName(RPC_URL, PROGRAM, "blog.jef", EXPIRES + GRACE_MS), null);
  stubSequencer({ [subRecordAddr]: revSubRec });
  assert.equal(await resolveName(RPC_URL, PROGRAM, "blog.jef", EXPIRES - 1), null);
});


// ---------- states the compiled names_core v8 encoded (gateway/app-src/vectors gen) ----------

test("v8 states made by the compiled names_core decode field for field", async () => {
  const vectors = JSON.parse(readFileSync(new URL("../gateway/app-src/vectors/vectors-0.4.0.json", import.meta.url)));
  const { v8 } = vectors;
  const fromHex = (text) => Uint8Array.from(Buffer.from(text, "hex"));
  const NOW = 1_700_000_000_000;
  const DAY = 86_400_000;
  const id = (byte) => base58Encode(new Uint8Array(32).fill(byte));
  const payout = v8.accounts.payout;

  // Slot derivation and the record/page addresses, with this file's own (async) derivations.
  const baseId = fromHex(v8.id);
  assert.deepEqual(await Promise.all([0, 1, 2].map(async (tier) => toHex(await tieredId(baseId, tier)))), v8.tieredIds);
  const slot = fromHex(v8.slot);
  const registry = id(7);
  assert.equal(await recordAddress(registry, slot), v8.slotRecord);
  assert.equal(await pageAddress(registry, slot), v8.slotPage);
  assert.equal(await ownerTag(slot, vectors.addresses.alice), v8.slotOwnerTag);
  assert.equal(await subnameRecordAddress(registry, slot, fromHex(v8.subname.sub)), v8.subname.record);
  assert.equal(await subnamePageAddress(registry, slot, fromHex(v8.subname.sub)), v8.subname.page);
  for (let len = 0; len <= 12; len += 1) assert.equal(priceTierForLen(len), v8.priceTierForLen[len], `tier of ${len}`);

  const full = decodeNameRecord(fromHex(v8.states.fullRecord));
  assert.deepEqual(full, {
    version: 8,
    ownerTag: v8.slotOwnerTag,
    expires: NOW + 365 * DAY,
    sealed: Uint8Array.of(0xee, 0xff),
    claimed: false,
    priceTier: 2,
    generation: v8.registerGeneration,
    subnameSale: { price: 50_000n, payout },
    nftTokenId: v8.nft.tokenId,
    nftShielded: false,
    listing: { price: 3_000_017n, payTo: payout, expiresAt: NOW + 1000, nonce: 4, inMarket: true },
    listingNonce: 4,
    siteListed: 2,
  });
  const bare = decodeNameRecord(fromHex(v8.states.bareRecord));
  assert.equal(bare.claimed, true);
  assert.ok(bare.expires >= Number.MAX_SAFE_INTEGER, "u64::MAX means permanent");
  assert.equal(bare.priceTier, 0);
  assert.equal(bare.generation, v8.claimGeneration);
  assert.equal(bare.subnameSale, null);
  assert.equal(bare.nftShielded, true);
  assert.equal(bare.listing, null);
  assert.equal(bare.siteListed, null);
  assert.equal(bare.sealed.length, 0);

  const settings = decodeSettings(fromHex(v8.states.settings));
  assert.deepEqual(settings, {
    version: 8,
    admin: v8.accounts.admin,
    treasury: v8.accounts.treasury,
    prices: [
      [2_000_000n, 20_000_000n, 80_000_000n, 400_000_000n],
      [500_000n, 5_000_000n, 20_000_000n, 100_000_000n],
      [100_000n, 1_000_000n, 4_000_000n, 20_000_000n],
    ],
    mode: 0,
    deposits: [0n, 0n],
    claimsRoot: "00".repeat(32),
    claimsUntil: 0,
    claimsProgram: id(0x38),
    premiumStart: 4_000_000_000n,
    nftProgram: v8.nft.program,
  });

  const permanent = decodeSubnameRecord(fromHex(v8.states.permanentSubname));
  assert.deepEqual(permanent, { version: 8, ownerTag: v8.subname.ownerTag, kind: { type: "permanent" }, sealed: Uint8Array.of(0xee) });
  const revocable = decodeSubnameRecord(fromHex(v8.states.revocableSubname));
  assert.deepEqual(revocable.kind, { type: "revocable", parentGeneration: v8.registerGeneration });

  const market = decodeMarketBucket(fromHex(v8.states.marketBucket));
  assert.equal(market.version, 8);
  assert.deepEqual(market.entries, [
    {
      id: v8.slot, price: 3_000_017n, payTo: payout, expiresAt: null, nameExpires: NOW + 365 * DAY, priceTier: 2, nonce: 4,
      nftTokenId: v8.nft.tokenId, displayName: "alice-lns",
    },
    {
      id: "a0".repeat(32), price: 40n, payTo: vectors.addresses.bob,
      expiresAt: NOW + 5, nameExpires: market.entries[1].nameExpires, priceTier: 0, nonce: 1, nftTokenId: "a1".repeat(32), displayName: null,
    },
  ]);
  assert.ok(market.entries[1].nameExpires >= Number.MAX_SAFE_INTEGER);

  const sites = decodeSiteBucket(fromHex(v8.states.siteBucket));
  assert.deepEqual(sites, {
    version: 8,
    entries: [{ id: v8.slot, name: "alice-lns", title: "Alice's site", updatedAt: NOW, nameExpires: NOW + 365 * DAY }],
  });
  const header = decodeSiteDirHeader(fromHex(v8.states.siteHeader));
  const pages = new Array(16).fill(0);
  pages[v8.market.bucket] = 2;
  pages[15] = 513;
  assert.deepEqual(header, { version: 8, activePage: pages, totalListed: 70_000 });
});
