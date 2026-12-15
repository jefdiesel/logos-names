// Tests for qml/intent.mjs (LEZ-INTENT-SPEC v1): node basecamp/intent.test.mjs
import * as I from "./qml/intent.mjs"
import { readFileSync } from "node:fs"

let failed = 0
function check(name, got, want) {
    const a = I.canonical(got), b = I.canonical(want)
    if (a === b) console.log("ok   " + name)
    else { failed++; console.log("FAIL " + name + "\n     got  " + a + "\n     want " + b) }
}

const ZONE = "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"
const PROG = "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb"
const ACCT = "FZMnBJ6aoMZnaJaoncSjxDeCU3HpK9ybDADmocthhj2V"
const TOKEN_PROG = "DtFUN7joWy7QUo5w5JStvmSR1wm9mffHPCLgeYqv8BzD"
const NATIVE = "11111111111111111111111111111111"
const REF = "chunktech-3f9c1e0b7a2d4c58a1e6b0d9f2c47e15"
const SIGNER = { account: "signer", authorizes: true }
function send(over) {
    return Object.assign({
        version: 1, network: { zone_id: ZONE }, ref: REF, description: "Store hello.txt",
        calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00ab"], label: "piece 1 of 1" }]
    }, over || {})
}
function why(r) { return r.ok ? "ok" : r.why }

// ── base58 and ids ──
check("base58 ids decode to 32 bytes", [I.base58Bytes(PROG), I.base58Bytes(NATIVE), I.base58Bytes("0OIl"), I.accountId("Public/" + ACCT), I.accountId("abc")], [32, 32, -1, ACCT, ""])

// ── lez.transactions.send: the good case maps to Names' calls ──
const good = I.checkSend(send({ account: "Public/" + ACCT }))
check("a one-call request maps to propose_calls", [good.ok, good.ref, good.zone, JSON.parse(good.calls_json), good.summary, JSON.parse(good.options_json)],
    [true, REF, ZONE, [{ program_id: PROG, accounts: [], instruction_hex: "00ab", label: "piece 1 of 1" }], "Store hello.txt", { prefer: "Public/" + ACCT }])
check("no account: options are {}", I.checkSend(send()).options_json, "{}")

// Segments join in order; refs become tx_refs.
const two = I.checkSend(send({ calls: [
    { program_id: PROG, accounts: [SIGNER], data: ["aa", "BB"] },
    { program_id: PROG, accounts: [SIGNER], data: ["00".repeat(40)], refs: [{ offset: 4, from: 0 }] }
] }))
const twoItems = JSON.parse(two.calls_json)
check("segments join, hex lowercased, refs -> tx_refs", [twoItems[0].instruction_hex, twoItems[1].tx_refs], ["aabb", [{ offset: 4, from_item: 0 }]])

// Accounts map onto Names' forms.
const accts = I.checkSend(send({ calls: [{ program_id: PROG, data: ["01"], accounts: [
    SIGNER,
    { account: "signer", program: NATIVE },
    { account: ACCT },
    { account: ACCT, program: NATIVE },
    { account: ACCT, program: TOKEN_PROG },
    { seed: "ab".repeat(32) },
    { seed: "cd".repeat(32), program: TOKEN_PROG, seed_program: PROG }
] }] }))
check("account entries map to Names' actor forms", JSON.parse(accts.calls_json)[0].accounts, [
    { account: "signer", balance: true },
    ACCT,
    { account: ACCT, balance: true },
    { account: ACCT, program: TOKEN_PROG },
    { seed: "ab".repeat(32) },
    { program: TOKEN_PROG, seed: "cd".repeat(32) }
])

// ── refused: each one is bad_request, nothing filed ──
const bad = {
    "not an object": "x",
    "unknown top-level field": send({ extra: 1 }),
    "version 2": send({ version: 2 }),
    "version as a string": send({ version: "1" }),
    "channel instead of zone": send({ network: { channel_id: ZONE } }),
    "short zone": send({ network: { zone_id: "ab" } }),
    "short ref (no 128 random bits)": send({ ref: "r1" }),
    "ref with a space": send({ ref: "a".repeat(31) + " " }),
    "empty description": send({ description: "  " }),
    "long description": send({ description: "x".repeat(281) }),
    "bad suggested account": send({ account: "Private/" + ACCT }),
    "no calls": send({ calls: [] }),
    "33 calls": send({ calls: Array(33).fill({ program_id: PROG, accounts: [SIGNER], data: ["00"] }) }),
    "call with unknown field": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00"], fee: 1 }] }),
    "bad program id": send({ calls: [{ program_id: "nope", accounts: [SIGNER], data: ["00"] }] }),
    "odd hex": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["abc"] }] }),
    "non-hex": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["zz"] }] }),
    "segment over 64 KB": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00".repeat(32769)] }] }),
    "data as one string": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: "00" }] }),
    "17 segments": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: Array(17).fill("00") }] }),
    "no signer": send({ calls: [{ program_id: PROG, accounts: [{ account: ACCT }], data: ["00"] }] }),
    "signer not authorizing": send({ calls: [{ program_id: PROG, accounts: [{ account: "signer" }], data: ["00"] }] }),
    "signer not first (Names)": send({ calls: [{ program_id: PROG, accounts: [{ account: ACCT }, SIGNER], data: ["00"] }] }),
    "another account authorizing": send({ calls: [{ program_id: PROG, accounts: [SIGNER, { account: ACCT, authorizes: true }], data: ["00"] }] }),
    "signer with a seed": send({ calls: [{ program_id: PROG, accounts: [SIGNER, { account: "signer", seed: "ab".repeat(32) }], data: ["00"] }] }),
    "seed of another program (Names)": send({ calls: [{ program_id: PROG, accounts: [SIGNER, { seed: "ab".repeat(32), seed_program: TOKEN_PROG }], data: ["00"] }] }),
    "seed_program alone": send({ calls: [{ program_id: PROG, accounts: [SIGNER, { account: ACCT, seed_program: PROG }], data: ["00"] }] }),
    "17 accounts": send({ calls: [{ program_id: PROG, accounts: [SIGNER].concat(Array(16).fill({ account: ACCT })), data: ["00"] }] }),
    "ref pointing forward": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00".repeat(40)], refs: [{ offset: 0, from: 0 }] }] }),
    "ref outside the data": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00"] }, { program_id: PROG, accounts: [SIGNER], data: ["00".repeat(40)], refs: [{ offset: 9, from: 0 }] }] }),
    "refs overlapping": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00"] }, { program_id: PROG, accounts: [SIGNER], data: ["00".repeat(80)], refs: [{ offset: 0, from: 0 }, { offset: 16, from: 0 }] }] }),
    "long label": send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: ["00"], label: "x".repeat(81) }] }),
}
for (const [name, params] of Object.entries(bad))
    check("refused: " + name, I.checkSend(params).ok, false)

check("a call of exactly 512 KiB (16 full segments) is taken", I.checkSend(send({ calls: [{ program_id: PROG, accounts: [SIGNER], data: Array(16).fill("00".repeat(32768)) }] })).ok, true)
// The 4,000,000 hex character total: 8 calls of 512 KiB is 8,388,608.
const heavy = send({ calls: Array(8).fill({ program_id: PROG, accounts: [SIGNER], data: Array(16).fill("00".repeat(32768)) }) })
check("refused: data over 4,000,000 hex characters", why(I.checkSend(heavy)).indexOf("4000000") >= 0, true)
// 3 full ChunkTech pieces (458,752 bytes each) and a manifest fit.
const piece = Array(14).fill("00".repeat(32768)).concat(["00".repeat(1)])
check("3 full pieces and a manifest fit", I.checkSend(send({ calls: [
    { program_id: PROG, accounts: [SIGNER], data: piece.slice(0, 14) },
    { program_id: PROG, accounts: [SIGNER], data: piece.slice(0, 14) },
    { program_id: PROG, accounts: [SIGNER], data: piece.slice(0, 14) },
    { program_id: PROG, accounts: [SIGNER], data: ["00".repeat(300)], refs: [{ offset: 0, from: 0 }, { offset: 32, from: 1 }, { offset: 64, from: 2 }] }
] })).ok, true)

// ── lez.tokens.send ──
function tokens(over) { return Object.assign({ version: 1, network: { zone_id: ZONE }, ref: REF, token: "lez", amount: "250", to: "Public/" + ACCT }, over || {}) }
const t1 = I.checkTokens(tokens({ memo: "for lunch", from: "Public/" + ACCT }))
check("LEZ to an account", [t1.ok, t1.asset, t1.amount, t1.destination, t1.memo, t1.prefer, t1.named], [true, "LEZ", "250", "Public/" + ACCT, "for lunch", ACCT, false])
const t2 = I.checkTokens(tokens({ token: PROG, to: "Alice", token_program: TOKEN_PROG }))
check("a token to an LNS name, its program named", [t2.ok, t2.asset, t2.destination, t2.named], [true, TOKEN_PROG + "/" + PROG, "alice", true])
check("a bare base58 recipient", I.checkTokens(tokens({ to: ACCT })).destination, "Public/" + ACCT)
check("the largest u128 amount", I.checkTokens(tokens({ amount: "340282366920938463463374607431768211455" })).ok, true)
const tbad = {
    "amount 0": tokens({ amount: "0" }),
    "amount over u128": tokens({ amount: "340282366920938463463374607431768211456" }),
    "amount with a comma": tokens({ amount: "1,000" }),
    "amount as a number": tokens({ amount: 250 }),
    "LEZ with a token program": tokens({ token_program: TOKEN_PROG }),
    "token not an id": tokens({ token: "TKNB" }),
    "recipient with a space": tokens({ to: "al ice" }),
    "private recipient (v1)": tokens({ to: "Private/" + ACCT }),
    "memo too long": tokens({ memo: "m".repeat(281) }),
    "unknown field": tokens({ description: "x" }),
    "no ref": tokens({ ref: undefined }),
}
for (const [name, params] of Object.entries(tbad))
    check("refused: " + name, I.checkTokens(params).ok, false)

// ── the digest is stable whatever the key order ──
check("canonical sorts keys", I.canonical({ b: 1, a: [{ d: 2, c: "x" }] }), '{"a":[{"c":"x","d":2}],"b":1}')
check("same params, same text", I.canonical(send()) === I.canonical(JSON.parse(JSON.stringify(send()))), true)

// ── answers from the Names request ──
const S = I.SEND_INTENT, T = I.TOKENS_INTENT
check("pending: not final", I.outcome({ state: "pending" }, S, null, false).final, false)
check("pending at 9 minutes: closed as cancelled", I.outcome({ state: "pending" }, S, null, true), { final: true, ok: false, data: undefined, error: "cancelled", held: false })
check("declined: cancelled", I.outcome({ state: "rejected" }, S).error, "cancelled")
check("expired: cancelled", I.outcome({ state: "expired" }, S).error, "cancelled")
check("running: not final", I.outcome({ state: "running", items: [] }, S).final, false)
const tx1 = "11".repeat(32), tx2 = "22".repeat(32)
check("all done: complete, confirmed hashes", I.outcome({ state: "done", account: "Public/" + ACCT, fee_spent: "900", items: [{ state: "done", tx: tx1 }, { state: "done", tx: tx2 }] }, S), {
    final: true, ok: true, error: "", held: false,
    data: { version: 1, account: "Public/" + ACCT, complete: true, calls: [{ index: 0, status: "confirmed", tx: tx1 }, { index: 1, status: "confirmed", tx: tx2 }], fee_spent: "900" }
})
const partial = I.outcome({ state: "failed", account: "Public/" + ACCT, items: [{ state: "done", tx: tx1 }, { state: "failed", error: "not enough LEZ for the fee" }, { state: "skipped" }] }, S)
check("a later call failed: ok with each call's state, held for the person", [partial.ok, partial.held, partial.data.complete, partial.data.calls.map(c => c.status), partial.data.calls[1].reason], [true, true, false, ["confirmed", "failed", "not_sent"], "funds"])
check("failed before anything was sent: failed, held", I.outcome({ state: "failed", items: [{ state: "failed", error: "the sequencer can't be reached" }, { state: "skipped" }] }, S), { final: true, ok: false, data: undefined, error: "failed", held: true })
// The batch worker's own words for a call it sent (lib.rs, run_batch's send_item).
const reverted = I.outcome({ state: "failed", items: [{ state: "failed", error: tx1 + " was included in block 17200 but reverted: it failed on chain; its fee of 900 was charged and nothing else applied" }, { state: "skipped" }] }, S)
check("reverted on chain: sent, failed with its hash, reason chain", [reverted.ok, reverted.data.calls[0]], [true, { index: 0, status: "failed", reason: "chain", tx: tx1 }])
const unconfirmed = I.outcome({ state: "failed", items: [{ state: "done", tx: tx1 }, { state: "failed", error: tx2 + " was sent but not confirmed in a block yet; check Activity before retrying" }] }, S)
check("sent, not confirmed yet: submitted with its hash", unconfirmed.data.calls[1], { index: 1, status: "submitted", tx: tx2 })
check("a failure that names no hash sent nothing", I.outcome({ state: "failed", items: [{ state: "failed", error: "gas too low" }] }, S).ok, false)
check("approved or running: not final, never cancelled", [I.outcome({ state: "approved" }, S).final, I.outcome({ state: "running", items: [] }, T, {}).final], [false, false])
const timed = I.outcome({ state: "failed", error: "stopped before the rest: the time the asking app allows ran out.", items: [{ state: "done", tx: tx1 }, { state: "skipped" }] }, S)
check("stopped by time: the rest not_sent", [timed.ok, timed.data.calls[1].status], [true, "not_sent"])
const forced = I.outcome({ state: "running", items: [{ state: "done", tx: tx1 }, { state: "sending" }, { state: "pending" }] }, S, null, true)
check("time up while sending: in flight is submitted", forced.data.calls.map(c => c.status), ["confirmed", "submitted", "not_sent"])
const tp = { token: "lez", amount: "250", to: "alice" }
const BOBACCT = "Public/" + PROG
check("a token send to a name, done: the account it resolved to and the name", I.outcome({ state: "done", account: "Public/" + ACCT, destination: BOBACCT, tx: tx1 }, T, tp, false, BOBACCT), {
    final: true, ok: true, error: "", held: false,
    data: { version: 1, from: "Public/" + ACCT, to: BOBACCT, token: "lez", amount: "250", complete: true, txs: [{ kind: "transfer", status: "confirmed", tx: tx1 }], to_name: "alice" }
})
check("a token send still running at 9 minutes: submitted", I.outcome({ state: "running", account: "Public/" + ACCT, destination: BOBACCT }, T, tp, true, BOBACCT).data.txs, [{ kind: "transfer", status: "submitted" }])
check("a payment that reverted: failed with its hash", I.outcome({ state: "failed", destination: BOBACCT, tx: tx1, problem: "the transaction reverted" }, T, tp, false, BOBACCT).data.txs, [{ kind: "transfer", status: "failed", reason: "chain", tx: tx1 }])
check("a payment not seen yet: submitted", I.outcome({ state: "failed", destination: BOBACCT, tx: tx1, problem: "sent; not seen yet in a block" }, T, tp, false, BOBACCT).data.txs[0].status, "submitted")
check("a token send that failed unsent: failed", I.outcome({ state: "failed", destination: "alice" }, T, tp).error, "failed")
check("a token send to an account names it", I.outcome({ state: "done", destination: "Public/" + ACCT, tx: tx1 }, T, { token: "lez", amount: "1", to: ACCT }).data.to, "Public/" + ACCT)

// A real batch view from the headless matrix (2026-12-14, testnet): four pieces landed, the
// manifest was sent but sat in the mempool past the tool's wait. The app must hear what was
// charged and the manifest's hash as submitted, not "failed".
const stuck = {
  state: "failed", kind: "calls", count: 5, completed: 4, fee_spent: "32498496",
  account: "Public/74ktjMUWEnfvG123q2A7b4CMpgtBh5hikTSMgiVEzbgW",
  problem: "6981c4116dfa6313f8a91c0b30077dd1d3c3b9726df7c733b1e63a1d0ddaa3c5 was sent but not confirmed in a block yet; check Activity before retrying",
  items: [
    { state: "done", tx: "b9501cbc192d1fb3ceec018629066373a743c9b8745e222a9c2cd8655409e3d6" },
    { state: "done", tx: "07b59f252d814a53c4b8adb64ad75a2e1bd03160017c7e16c0394c4b934102ee" },
    { state: "done", tx: "ef39f5d6a6c50013c77d6a042955c0dd7f6b9bb86e2e702c8309cb6dbe4fb757" },
    { state: "done", tx: "b595c1aa26f1eed95aa516bf6282845788d0d940a99dae149b94abd7175b816b" },
    { state: "failed", error: "6981c4116dfa6313f8a91c0b30077dd1d3c3b9726df7c733b1e63a1d0ddaa3c5 was sent but not confirmed in a block yet; check Activity before retrying" },
  ],
}
for (const force of [false, true]) {
  const o = I.outcome(stuck, S, {}, force)
  check("stuck manifest (force " + force + "): ok, not complete, held", [o.ok, o.data.complete, o.held], [true, false, true])
  check("stuck manifest (force " + force + "): four confirmed, the manifest submitted with its hash", o.data.calls.map(c => c.status + ":" + c.tx.slice(0, 8)), ["confirmed:b9501cbc", "confirmed:07b59f25", "confirmed:ef39f5d6", "confirmed:b595c1aa", "submitted:6981c411"])
  check("stuck manifest (force " + force + "): the fee charged is told", o.data.fee_spent, "32498496")
}

check("filing: another network is failed, said plainly", I.filingError("the app asked for another network than the one this wallet uses (asked for zone 00000000…)").code, "failed")
check("filing: a shape Names refuses is bad_request", I.filingError("call #1: a seed is 32 bytes of hex").code, "bad_request")

// ── the app declares both intents with the spec's params ──
const meta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"))
const provided = Object.fromEntries((meta.provides || []).map(p => [p.intent, (p.params || []).map(x => x.name + ":" + x.type + (x.required ? "!" : ""))]))
check("metadata provides lez.transactions.send", provided[S], ["version:number!", "network:object!", "ref:string!", "description:string!", "calls:array!", "account:string"])
check("metadata provides lez.tokens.send", provided[T], ["version:number!", "network:object!", "ref:string!", "token:string!", "amount:string!", "to:string!", "memo:string", "from:string", "token_program:string"])
{
  // The late failure sheet (headless matrix, 2026-12-14): a send refused by the mempool was held
  // for the person; nobody closed it, the 9-minute limit answered the app, and the sheet stayed set,
  // coming back over an unrelated approval 30 minutes later. The limit now closes it.
  const held = { request: { id: "640e9240924348dbfc60ca43db019f96", app: "intent_tester", via: "intent" }, problem: "nonce 161 is already pending", told: "" }
  check("the limit closes that request's failure sheet", I.failureAfterAnswer(held, "640e9240924348dbfc60ca43db019f96", true), null)
  check("the person's own answer path leaves it (they close it)", I.failureAfterAnswer(held, "640e9240924348dbfc60ca43db019f96", false), held)
  check("another request's sheet stays", I.failureAfterAnswer(held, "8f6a9a8986b619e7c3f809438ce9fe14", true), held)
  check("no sheet: none", I.failureAfterAnswer(null, "640e9240924348dbfc60ca43db019f96", true), null)
  check("no request filed: the sheet stays", I.failureAfterAnswer(held, "", true), held)
  const main = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8")
  check("the limit answers with byLimit (held, read and failed read)",
    [/lezIntentAnswer\(it\.held\.ok, it\.held\.data, it\.held\.error, true\)/.test(main), /lezIntentAnswer\(o\.ok, o\.data, o\.error, force\)/.test(main), /lezIntentAnswer\(false, undefined, "timeout", true\)/.test(main)],
    [true, true, true])
  check("lezIntentAnswer closes the sheet after answering", /logos\.respond\(it\.id[^\n]*\n\s*var left = Intent\.failureAfterAnswer\(appFailure, it\.request, byLimit === true\)/.test(main), true)
}
// ── `then`: the one LNS change a batch leads to (Names 0.24.1, one approval for ChunkTech's store and name) ──
{
  const THEN = { kind: "set_text", action: "register_and_set", name: "mycat.lez", key: "cid" }
  const withThen = I.checkSend(send({ then: THEN }))
  check("then travels in the options, .lez dropped", [withThen.ok, JSON.parse(withThen.options_json), withThen.then],
    [true, { then: { kind: "set_text", action: "register_and_set", name: "mycat", key: "cid" } }, { kind: "set_text", action: "register_and_set", name: "mycat", key: "cid" }])
  check("then with prefer", JSON.parse(I.checkSend(send({ then: THEN, account: "Public/" + ACCT })).options_json),
    { prefer: "Public/" + ACCT, then: { kind: "set_text", action: "register_and_set", name: "mycat", key: "cid" } })
  check("no then: options stay {} and then is null", [I.checkSend(send()).options_json, I.checkSend(send()).then], ["{}", null])
  check("then refused when malformed", [
      why(I.checkSend(send({ then: "x" }))),
      why(I.checkSend(send({ then: Object.assign({}, THEN, { kind: "transfer" }) }))),
      why(I.checkSend(send({ then: Object.assign({}, THEN, { action: "transfer" }) }))),
      why(I.checkSend(send({ then: Object.assign({}, THEN, { value: "zCid" }) }))),
      why(I.checkSend(send({ then: Object.assign({}, THEN, { name: "Bad Name" }) }))),
      why(I.checkSend(send({ then: Object.assign({}, THEN, { key: "bad=key" }) })))],
    ["then: not an object", "then: kind is set_text", "then: action is register_and_set or set_text", "then: unknown field value", "then: name is an LNS name", "then: key is a record key"])
  check("action defaults to set_text", I.checkThen({ kind: "set_text", name: "mycat", key: "cid" }).then.action, "set_text")
}
check("intent.mjs has no BigInt literal", /\d+n\b/.test(readFileSync(new URL("./qml/intent.mjs", import.meta.url), "utf8").replace(/\/\/.*$/gm, "")), false)

if (failed) { console.log(failed + " FAILED"); process.exit(1) }
console.log("ALL PASS")
