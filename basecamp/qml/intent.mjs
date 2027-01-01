// Basecamp intents Names Wallet provides (LEZ-INTENT-SPEC v1, Names 0.24):
// `lez.transactions.send` (public program calls) and `lez.tokens.send` (LEZ or a token).
// Everything here is plain checking and mapping, so it runs in node for the tests and in QML.
// No BigInt anywhere: a 0n literal breaks the whole file in QML.

export const SEND_INTENT = "lez.transactions.send"
export const TOKENS_INTENT = "lez.tokens.send"
export const VERSION = 1

// Basecamp stops waiting 10 minutes after it hands a request over. Names answers by 9 minutes,
// and starts no transaction after 6 (it waits for each block, about 60 s, up to 3 minutes).
export const ANSWER_BY_MS = 9 * 60 * 1000
export const STOP_AFTER_MS = 6 * 60 * 1000

export const MAX_CALLS = 32
export const MAX_ACCOUNTS = 16
export const MAX_SEGMENTS = 16
export const MAX_SEGMENT = 65536
export const MAX_CALL_BYTES = 524288
export const MAX_DATA_HEX = 4000000
export const MAX_REFS = 32
export const MAX_TEXT = 280
export const MAX_LABEL = 80

const NATIVE = "11111111111111111111111111111111"
const U128_MAX = "340282366920938463463374607431768211455"
const B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

function isObject(v) { return v !== null && typeof v === "object" && !Array.isArray(v) }
function isString(v) { return typeof v === "string" }
function onlyKeys(obj, allowed) {
    for (var key in obj)
        if (Object.prototype.hasOwnProperty.call(obj, key) && allowed.indexOf(key) < 0)
            return key
    return ""
}
function isHex(text) { return /^[0-9a-fA-F]*$/.test(text) }
function isInt(v) { return typeof v === "number" && isFinite(v) && Math.floor(v) === v }

/// How many bytes `text` decodes to as base58, or -1 if it isn't base58.
export function base58Bytes(text) {
    if (!isString(text) || text.length === 0 || text.length > 64)
        return -1
    var bytes = []
    for (var i = 0; i < text.length; i++) {
        var carry = B58.indexOf(text[i])
        if (carry < 0)
            return -1
        for (var j = 0; j < bytes.length; j++) {
            carry += bytes[j] * 58
            bytes[j] = carry & 0xff
            carry >>= 8
        }
        while (carry > 0) {
            bytes.push(carry & 0xff)
            carry >>= 8
        }
    }
    var zeros = 0
    while (zeros < text.length && text[zeros] === "1")
        zeros++
    return bytes.length + zeros
}

/// A 32-byte id, written bare or `Public/<id>`: the bare id, or "".
export function accountId(text) {
    if (!isString(text))
        return ""
    var bare = text.trim()
    if (bare.indexOf("Public/") === 0)
        bare = bare.slice(7)
    return base58Bytes(bare) === 32 ? bare : ""
}

function refOk(ref) { return isString(ref) && ref.length >= 32 && ref.length <= 64 && /^[A-Za-z0-9._-]+$/.test(ref) }
function zoneOf(network) {
    if (!isObject(network) || onlyKeys(network, ["zone_id"]) !== "" || !isString(network.zone_id))
        return ""
    var zone = network.zone_id.trim().toLowerCase()
    return /^[0-9a-f]{64}$/.test(zone) ? zone : ""
}
function textOk(text, max) { return isString(text) && Array.from(text).length <= max }

/// Checks a `lez.transactions.send` payload and maps it to Names' `propose_calls`:
/// `{ok: true, ref, zone, calls_json, summary, options_json, count}` or `{ok: false, why}`.
/// `why` goes to the log only; the caller is told `bad_request`.
export function checkSend(params) {
    function no(why) { return { ok: false, why: why } }
    if (!isObject(params))
        return no("the params are not an object")
    var stray = onlyKeys(params, ["version", "network", "ref", "description", "calls", "account", "then"])
    if (stray !== "")
        return no("unknown field " + stray)
    var then = null
    if (params.then !== undefined) {
        then = checkThen(params.then)
        if (!then.ok)
            return no("then: " + then.why)
        then = then.then
    }
    if (params.version !== VERSION)
        return no("version " + params.version + " isn't supported (this wallet speaks version 1)")
    var zone = zoneOf(params.network)
    if (zone === "")
        return no("network is {zone_id: 64 hex}")
    if (!refOk(params.ref))
        return no("ref is 32-64 letters, digits, '.', '_' or '-'")
    if (!isString(params.description) || params.description.trim() === "" || !textOk(params.description, MAX_TEXT))
        return no("description is 1-280 characters")
    var prefer = ""
    if (params.account !== undefined) {
        prefer = accountId(params.account)
        if (prefer === "")
            return no("account is Public/<id>")
    }
    if (!Array.isArray(params.calls) || params.calls.length < 1 || params.calls.length > MAX_CALLS)
        return no("calls is a list of 1-" + MAX_CALLS)
    var items = []
    var totalHex = 0
    for (var i = 0; i < params.calls.length; i++) {
        var mapped = checkCall(params.calls[i], i)
        if (!mapped.ok)
            return no("call " + (i + 1) + ": " + mapped.why)
        totalHex += mapped.hexLength
        items.push(mapped.item)
    }
    if (totalHex > MAX_DATA_HEX)
        return no("the calls' data is over " + MAX_DATA_HEX + " hex characters")
    var options = {}
    if (prefer !== "")
        options.prefer = "Public/" + prefer
    if (then !== null)
        options.then = then
    return {
        ok: true,
        ref: params.ref,
        zone: zone,
        calls_json: JSON.stringify(items),
        summary: params.description,
        options_json: JSON.stringify(options),
        count: items.length,
        then: then
    }
}

/// The one LNS record change a batch of calls leads to (Names 0.24.1, `then`): approved with the
/// calls, so the app's later set_text of that name and key needs no second sheet. Jef, 2026-12-15,
/// on ChunkTech's store and name: "then it did a second sig for the NAMES thats stupid".
/// `{kind: "set_text", action: "register_and_set" | "set_text", name, key}`; no value, which the
/// app learns once the calls are in (a CID). The module checks it again (`split_follow_up`).
export function checkThen(then) {
    function no(why) { return { ok: false, why: why } }
    if (!isObject(then))
        return no("not an object")
    var stray = onlyKeys(then, ["kind", "action", "name", "key"])
    if (stray !== "")
        return no("unknown field " + stray)
    if (then.kind !== "set_text")
        return no("kind is set_text")
    var action = then.action === undefined ? "set_text" : then.action
    if (action !== "register_and_set" && action !== "set_text")
        return no("action is register_and_set or set_text")
    var name = isString(then.name) ? then.name.replace(/\.lez$/, "") : ""
    if (!/^[a-z0-9][a-z0-9.-]{0,62}$/.test(name))
        return no("name is an LNS name")
    if (!isString(then.key) || !/^[a-z0-9_.-]{1,32}$/.test(then.key))
        return no("key is a record key")
    return { ok: true, then: { kind: "set_text", action: action, name: name, key: then.key } }
}

function checkCall(call, index) {
    function no(why) { return { ok: false, why: why } }
    if (!isObject(call))
        return no("not an object")
    var stray = onlyKeys(call, ["program_id", "accounts", "data", "label", "refs"])
    if (stray !== "")
        return no("unknown field " + stray)
    var program = accountId(call.program_id)
    if (program === "")
        return no("program_id is a base58 id")
    if (!Array.isArray(call.data) || call.data.length < 1 || call.data.length > MAX_SEGMENTS)
        return no("data is a list of 1-" + MAX_SEGMENTS + " hex segments")
    var hex = ""
    for (var s = 0; s < call.data.length; s++) {
        var seg = call.data[s]
        if (!isString(seg) || seg.length === 0 || seg.length % 2 !== 0 || seg.length > MAX_SEGMENT || !isHex(seg))
            return no("data segment " + (s + 1) + " is even-length hex of at most " + MAX_SEGMENT + " characters")
        hex += seg
    }
    var bytes = hex.length / 2
    if (bytes > MAX_CALL_BYTES)
        return no("data is over " + MAX_CALL_BYTES + " bytes")
    if (call.label !== undefined && (!isString(call.label) || !textOk(call.label, MAX_LABEL)))
        return no("label is at most 80 characters")
    var accounts = checkAccounts(call.accounts, program)
    if (!accounts.ok)
        return accounts
    var refs = []
    if (call.refs !== undefined) {
        if (!Array.isArray(call.refs) || call.refs.length > MAX_REFS)
            return no("refs is a list of at most " + MAX_REFS)
        var taken = []
        for (var r = 0; r < call.refs.length; r++) {
            var ref = call.refs[r]
            if (!isObject(ref) || onlyKeys(ref, ["offset", "from"]) !== "" || !isInt(ref.offset) || !isInt(ref.from))
                return no("ref " + (r + 1) + " is {offset, from}")
            if (ref.from < 0 || ref.from >= index)
                return no("ref " + (r + 1) + " points at a call that isn't earlier")
            if (ref.offset < 0 || ref.offset + 32 > bytes)
                return no("ref " + (r + 1) + " is outside the data")
            for (var t = 0; t < taken.length; t++)
                if (ref.offset < taken[t] + 32 && taken[t] < ref.offset + 32)
                    return no("refs " + (r + 1) + " and another overlap")
            taken.push(ref.offset)
            refs.push({ offset: ref.offset, from_item: ref.from })
        }
    }
    var item = { program_id: program, accounts: accounts.names, instruction_hex: hex.toLowerCase() }
    if (call.label !== undefined)
        item.label = call.label
    if (refs.length > 0)
        item.tx_refs = refs
    return { ok: true, item: item, hexLength: hex.length }
}

/// The spec's account entries for a call to `program`, as Names' accounts_json. Names always
/// puts the signer's own account of the program first and lists the rest, so the first entry
/// must be that one; other shapes Names can't sign are refused here.
function checkAccounts(list, program) {
    function no(why) { return { ok: false, why: why } }
    if (!Array.isArray(list) || list.length < 1 || list.length > MAX_ACCOUNTS)
        return no("accounts is a list of 1-" + MAX_ACCOUNTS)
    var entries = []
    var signs = false
    for (var i = 0; i < list.length; i++) {
        var e = list[i]
        if (!isObject(e))
            return no("account " + (i + 1) + " is not an object")
        var stray = onlyKeys(e, ["account", "program", "seed", "seed_program", "authorizes"])
        if (stray !== "")
            return no("account " + (i + 1) + ": unknown field " + stray)
        var who = ""
        if (e.account !== undefined) {
            who = e.account === "signer" ? "signer" : accountId(e.account)
            if (who === "")
                return no("account " + (i + 1) + " is \"signer\" or a base58 id")
        }
        var of = program
        if (e.program !== undefined) {
            of = accountId(e.program)
            if (of === "")
                return no("account " + (i + 1) + ": program is a base58 id")
        }
        var seed = ""
        if (e.seed !== undefined) {
            if (!isString(e.seed) || !/^[0-9a-fA-F]{64}$/.test(e.seed))
                return no("account " + (i + 1) + ": seed is 64 hex")
            seed = e.seed.toLowerCase()
            if (who === "signer")
                return no("account " + (i + 1) + ": the signer has no seed")
        } else if (e.seed_program !== undefined) {
            return no("account " + (i + 1) + ": seed_program goes with a seed")
        }
        if (who === "" && seed === "")
            return no("account " + (i + 1) + " needs account or seed")
        if (e.seed_program !== undefined && accountId(e.seed_program) !== program)
            return no("account " + (i + 1) + ": Names signs only for the calling program's own derived accounts")
        if (e.authorizes !== undefined && typeof e.authorizes !== "boolean")
            return no("account " + (i + 1) + ": authorizes is true or false")
        if (e.authorizes === true && who !== "signer")
            return no("account " + (i + 1) + ": only \"signer\" may authorize")
        if (who === "signer" && e.authorizes === true)
            signs = true
        entries.push({ who: who, of: of, seed: seed })
    }
    if (!signs)
        return no("no {\"account\": \"signer\", \"authorizes\": true}")
    var first = entries[0]
    if (first.who !== "signer" || first.of !== program || list[0].authorizes !== true)
        return no("Names needs the signer's own account of the program first ({\"account\": \"signer\", \"authorizes\": true})")
    var names = []
    for (var k = 1; k < entries.length; k++) {
        var x = entries[k]
        var out
        if (x.of === NATIVE) {
            out = { account: x.who !== "" ? x.who : undefined, balance: true }
            if (x.seed !== "")
                out.seed = x.seed
        } else if (x.of === program) {
            if (x.who === "signer")
                return no("account " + (k + 1) + ": the signer's account of the program is already first")
            out = x.seed === "" ? x.who : { account: x.who !== "" ? x.who : undefined, seed: x.seed }
        } else {
            out = { account: x.who !== "" ? x.who : undefined, program: x.of }
            if (x.seed !== "")
                out.seed = x.seed
        }
        if (isObject(out) && out.account === undefined) {
            var named = {}
            Object.keys(out).forEach(function(k) { if (k !== "account") named[k] = out[k] })
            out = named
        }
        names.push(out)
    }
    return { ok: true, names: names }
}

/// Checks a `lez.tokens.send` payload and maps it to Names' `propose_transfer`:
/// `{ok: true, ref, zone, asset, amount, destination, memo, prefer}` or `{ok: false, why}`.
export function checkTokens(params) {
    function no(why) { return { ok: false, why: why } }
    if (!isObject(params))
        return no("the params are not an object")
    var stray = onlyKeys(params, ["version", "network", "ref", "token", "amount", "to", "memo", "from", "token_program"])
    if (stray !== "")
        return no("unknown field " + stray)
    if (params.version !== VERSION)
        return no("version " + params.version + " isn't supported (this wallet speaks version 1)")
    var zone = zoneOf(params.network)
    if (zone === "")
        return no("network is {zone_id: 64 hex}")
    if (!refOk(params.ref))
        return no("ref is 32-64 letters, digits, '.', '_' or '-'")
    var asset
    if (params.token === "lez")
        asset = "LEZ"
    else {
        asset = accountId(params.token)
        if (asset === "")
            return no("token is \"lez\" or a token definition's base58 id")
    }
    if (params.token_program !== undefined) {
        var tp = accountId(params.token_program)
        if (tp === "" || asset === "LEZ")
            return no("token_program is a base58 id, for a token only")
        asset = tp + "/" + asset
    }
    if (!amountOk(params.amount))
        return no("amount is a whole number of base units, more than 0")
    if (!isString(params.to) || params.to.trim() === "")
        return no("to is an account or an LNS name")
    var to = params.to.trim()
    var destination = accountId(to)
    if (destination !== "")
        destination = "Public/" + destination
    else if (/^[a-z0-9][a-z0-9.-]{0,66}$/i.test(to))
        destination = to.toLowerCase()
    else
        return no("to is Public/<id>, a base58 id or an LNS name")
    var memo = ""
    if (params.memo !== undefined) {
        if (!isString(params.memo) || !textOk(params.memo, MAX_TEXT))
            return no("memo is at most 280 characters")
        memo = params.memo
    }
    var prefer = ""
    if (params.from !== undefined) {
        prefer = accountId(params.from)
        if (prefer === "")
            return no("from is Public/<id>")
    }
    return { ok: true, ref: params.ref, zone: zone, asset: asset, amount: params.amount, destination: destination, memo: memo, prefer: prefer, named: destination.indexOf("Public/") !== 0 }
}

function amountOk(amount) {
    if (!isString(amount) || !/^[0-9]{1,39}$/.test(amount) || /^0+$/.test(amount))
        return false
    var digits = amount.replace(/^0+/, "")
    return digits.length < 39 || (digits.length === 39 && digits <= U128_MAX)
}

/// The params as one stable string (keys sorted), for the digest kept with the request.
export function canonical(value) {
    if (Array.isArray(value))
        return "[" + value.map(canonical).join(",") + "]"
    if (isObject(value)) {
        var keys = Object.keys(value).sort()
        return "{" + keys.map(function(k) { return JSON.stringify(k) + ":" + canonical(value[k]) }).join(",") + "}"
    }
    return JSON.stringify(value === undefined ? null : value)
}

/// A failed transaction's reason as one of the spec's words.
export function reasonOf(error) {
    var text = String(error || "").toLowerCase()
    if (/reverted|failed on chain/.test(text))
        return "chain"
    if (/time the asking app allows/.test(text))
        return "time"
    if (/fee|fund|balance|enough|short|holds \d/.test(text))
        return "funds"
    if (/reach|network|connect|timed out|timeout|unreachable/.test(text))
        return "network"
    return "other"
}

// What the batch runner says of a call it sent (provider_batch / the batch worker): its hash first,
// then either "was included in block N but reverted" (on chain, fee charged) or "was sent but not
// confirmed in a block yet" (may still land). Any other failure sent nothing.
const SENT_HASH = /^([0-9a-fA-F]{64}) was (included in|sent but not confirmed)/
// A payment job's words for a change it sent and stopped waiting for (cli::not_seen_yet).
const NOT_SEEN = /not seen yet|not found in preconfigured|in no block|was not applied: it was not in a block|not confirmed in a block yet/i

/// A call's row in the answer, from the batch's item view.
export function callRow(item, index) {
    var it = item || {}
    var st = String(it.state || "")
    var row = { index: index }
    if (st === "done") {
        row.status = "confirmed"
        row.tx = String(it.tx || "")
    } else if (st === "sending") {
        row.status = "submitted"
        if (it.tx)
            row.tx = String(it.tx)
    } else if (st === "failed") {
        var sent = SENT_HASH.exec(String(it.error || ""))
        if (sent && sent[2] === "sent but not confirmed") {
            row.status = "submitted"
            row.tx = sent[1].toLowerCase()
        } else {
            row.status = "failed"
            row.reason = reasonOf(it.error)
            if (sent)
                row.tx = sent[1].toLowerCase()
        }
    } else {
        row.status = "not_sent"
    }
    return row
}

// A request the person or the wallet ended before anything was sent.
const ENDED = ["rejected", "expired", "cancelled"]

/// Where a Names request filed for an intent stands, as the intent's answer:
/// `{final: false}` while it waits or sends, else `{final: true, ok, data, error, held}`;
/// `held` means the person should read why before the answer goes (the spec's hold rule).
/// `force` (the time is up) answers whatever stands now. `toAccount` is the account a name
/// resolved to when the request was filed.
export function outcome(view, intent, params, force, toAccount) {
    var waiting = { final: false }
    if (!isObject(view))
        return force ? { final: true, ok: false, data: undefined, error: "failed", held: false } : waiting
    var state = String(view.state || "")
    if (ENDED.indexOf(state) >= 0)
        return { final: true, ok: false, data: undefined, error: "cancelled", held: false }
    // Never approved in time: the wallet closes it (the spec's 9 minutes).
    if (state === "pending")
        return force ? { final: true, ok: false, data: undefined, error: "cancelled", held: false } : waiting
    // Approved and under way (or a state this file doesn't know): never "cancelled" once the person
    // said yes; at the time limit, what stands is answered (sent ones as submitted).
    if (state !== "done" && state !== "failed" && !force)
        return waiting
    return intent === TOKENS_INTENT ? tokensOutcome(view, params, toAccount) : sendOutcome(view)
}

function sendOutcome(view) {
    var items = Array.isArray(view.items) ? view.items : []
    var calls = items.map(callRow)
    var anySent = calls.some(function(row) { return row.status !== "not_sent" && !(row.status === "failed" && !row.tx) })
    if (!anySent)
        return { final: true, ok: false, data: undefined, error: "failed", held: String(view.state) === "failed" }
    var complete = calls.length > 0 && calls.every(function(row) { return row.status === "confirmed" })
    var data = { version: VERSION, account: String(view.account || ""), complete: complete, calls: calls }
    if (view.fee_spent)
        data.fee_spent = String(view.fee_spent)
    return { final: true, ok: true, data: data, error: "", held: !complete && String(view.state) === "failed" }
}

function tokensOutcome(view, params, toAccount) {
    var state = String(view.state || "")
    var tx = String(view.tx || "")
    var problem = String(view.problem || view.error || "")
    if (state === "failed" && tx === "")
        return { final: true, ok: false, data: undefined, error: "failed", held: true }
    var row = { kind: "transfer" }
    if (state === "done")
        row.status = "confirmed"
    else if (state === "failed" && !NOT_SEEN.test(problem)) {
        row.status = "failed"
        row.reason = reasonOf(problem)
    } else
        row.status = "submitted"
    if (tx !== "")
        row.tx = tx
    var asked = params ? String(params.to || "") : ""
    var named = toAccount !== undefined && toAccount !== ""
    var destination = String(view.destination || "")
    var data = {
        version: VERSION,
        from: String(view.account || ""),
        to: named ? toAccount : (destination.indexOf("Public/") === 0 ? destination : "Public/" + destination),
        token: params ? params.token : "",
        amount: params ? params.amount : String(view.amount || ""),
        complete: state === "done",
        txs: [row]
    }
    if (named)
        data.to_name = asked.trim().toLowerCase()
    return { final: true, ok: true, data: data, error: "", held: state === "failed" }
}

/// The failure sheet (`failure`, Main.qml's appFailure) once the app has been answered. When
/// the 9-minute limit answered it (`byLimit`), the sheet for that same request (`request`, its
/// id) is closed: it shows whenever no approval is up, so left open it came back over unrelated
/// work half an hour later (headless matrix, 2026-12-14). Any other sheet stays; the reason stays
/// in History either way. Returns the sheet to keep, or null.
export function failureAfterAnswer(failure, request, byLimit) {
    if (!failure || byLimit !== true)
        return failure || null
    var id = failure.request ? String(failure.request.id) : ""
    return id !== "" && id === String(request || "") ? null : failure
}

/// How an error from filing the request is answered: another network or a full queue is the
/// world (`failed`, said to the person); anything else is the request's shape (`bad_request`).
export function filingError(message) {
    var text = String(message || "")
    if (/another network than the one this wallet uses/.test(text))
        return { code: "failed", notice: "asked for a different network than the one Names Wallet uses. Nothing was sent." }
    if (/waiting|at most \d+ requests|too many|busy|no wallet|set up|isn't set up|can't tell which zone|reach/i.test(text))
        return { code: "failed", notice: "couldn't be shown: " + text }
    return { code: "bad_request", notice: "" }
}
