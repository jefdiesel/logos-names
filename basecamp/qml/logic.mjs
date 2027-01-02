// The pieces of logic the Names view keeps for itself, kept apart from the QML so
// the Node test (logic.test.mjs) runs the same code the app does. The QML engine
// imports this as an ECMAScript module: `import "logic.mjs" as Logic`.

/// Whether the decimal `a` is at least `b`. Balances and deposits are decimal
/// text, past what a JS number holds exactly.
export function atLeast(a, b) {
    a = String(a).replace(/^0+/, "")
    b = String(b).replace(/^0+/, "")
    return a.length !== b.length ? a.length > b.length : a >= b
}

/// Whether shown amount `a` is more than `b`: decimal text, digit grouping allowed ("29,564" > "1,000";
/// "1,000.5" > "1,000.25"). Text that isn't a number counts as 0.
export function shownMore(a, b) {
    var parse = function(v) {
        var s = String(v === null || v === undefined ? "" : v).replace(/[, ]+/g, "")
        if (!/^[0-9]*\.?[0-9]*$/.test(s) || !/[0-9]/.test(s))
            return { w: "", f: "" }
        var dot = s.indexOf(".")
        var w = (dot < 0 ? s : s.slice(0, dot)).replace(/^0+/, "")
        var f = dot < 0 ? "" : s.slice(dot + 1)
        return { w: w, f: f }
    }
    var x = parse(a), y = parse(b)
    if (x.w.length !== y.w.length)
        return x.w.length > y.w.length
    if (x.w !== y.w)
        return x.w > y.w
    var fa = x.f, fb = y.f
    var n = Math.max(fa.length, fb.length)
    while (fa.length < n) fa += "0"
    while (fb.length < n) fb += "0"
    return fa > fb
}

/// Total base units across matching `rows` (predicate `isNames(row)`), as decimal text, or ""
/// when no matching row carries a countable amount. Uses `row.asset.base` when set, else
/// `row.amount` with commas removed only when it is a whole number (`/^[0-9,]+$/`).
export function namesHeldInRows(rows, isNames) {
    var total = "0", found = false
    ;(Array.isArray(rows) ? rows : []).forEach(function(r) {
        if (!r || (typeof isNames === "function" && !isNames(r)))
            return
        var digits = ""
        if (r.asset && r.asset.base !== undefined && r.asset.base !== null && /^[0-9]+$/.test(String(r.asset.base))) {
            digits = String(r.asset.base)
        } else if (r.amount !== undefined && r.amount !== null && /^[0-9,]+$/.test(String(r.amount))) {
            var stripped = String(r.amount).replace(/,/g, "")
            if (/^[0-9]+$/.test(stripped))
                digits = stripped
        }
        if (digits === "")
            return
        var next = addDigits(total, digits)
        if (next !== null) {
            total = next
            found = true
        }
    })
    return found ? total : ""
}

/// What a read says about itself beside its value, to show with it: a partial read (some
/// balances the sequencer didn't give, shown as unknown) or a stale one (the last list,
/// kept while reading it again fails). "" for a whole, fresh read or no reply.
export function readNote(reply) {
    if (!reply || typeof reply !== "object" || reply.success !== true)
        return ""
    if (reply.partial !== true && reply.stale !== true && !reply.warning)
        return ""
    return String(reply.warning || (reply.stale ? "This may be out of date." : "Some balances are unknown."))
}

/// An entry's value for reading: a long unbroken value is shortened in the middle.
export function entryShown(value) {
    var text = String(value)
    return text.length > 40 && !/\s/.test(text) && !/^https?:/.test(text) ? text.substr(0, 12) + "…" + text.substr(text.length - 8) : text
}

/// Whether an amount (decimal text) is more than nothing.
export function someAmount(digits) {
    return digits !== null && digits !== undefined && !/^0*$/.test(String(digits))
}

/// The largest amount: LEZ and token balances are 128-bit numbers.
export const AMOUNT_MAX = "340282366920938463463374607431768211455"
/// The largest Logos Blockchain amount: its notes hold 64-bit numbers.
export const CHAIN_AMOUNT_MAX = "18446744073709551615"

/// Every amount a person types, in every field: `{digits, problem}`. `digits` is the
/// amount written plainly ("1000"), or "" when `problem` says why it isn't one. The
/// rules and the words are the names CLI's (`tokens::parse_amount`) and the module's
/// (`cli::amount`), checked against the same table (basecamp-module/rust-lib/src/
/// amounts.json): whole numbers above 0, `,` or `_` only between groups of three
/// digits, so "1,5" is refused and never read as 15. `max` (decimal text) defaults to
/// AMOUNT_MAX.
export function amountRead(text, max) {
    var typed = String(text === null || text === undefined ? "" : text).trim()
    var refuse = function(problem) { return { digits: "", problem: problem } }
    if (typed === "")
        return refuse("Enter an amount, such as 1,000.")
    if (/^-[0-9]/.test(typed))
        return refuse(typed + " is negative. Enter an amount above 0.")
    if (!/^[0-9,_]*[0-9][0-9,_]*$/.test(typed))
        return refuse(typed + " isn't a whole number. Enter digits only, such as 1000 or 1,000.")
    var groups = typed.split(/[,_]/)
    // A first group starting with 0 (0,001) is no thousands grouping either.
    if (groups.length > 1 && !(groups[0].length >= 1 && groups[0].length <= 3 && groups[0].charAt(0) !== "0"
                               && groups.slice(1).every(function(group) { return group.length === 3 })))
        return refuse(typed + " isn't a whole number: commas go only between groups of three digits, such as 1,000.")
    var digits = groups.join("").replace(/^0+/, "")
    if (digits === "")
        return refuse("Enter an amount above 0.")
    var most = String(max || AMOUNT_MAX)
    if (digits.length > most.length || (digits.length === most.length && digits > most))
        return refuse(typed + " is more than an amount can be.")
    return { digits: digits, problem: "" }
}

/// Why `text` isn't an amount, or "" when it is one (amountRead).
export function amountProblem(text, max) {
    return amountRead(text, max).problem
}

/// Why `text` isn't a whole-token amount of a token with `decimals` places ("1.5", "1,000"), or ""
/// (Names 0.22, the profile's tokens). Only the text is checked; the module turns it into base
/// units (no big numbers here).
export function wholeAmountProblem(text, decimals) {
    var t = wholeAmountText(text)
    if (t === "")
        return "Type an amount."
    var m = /^([0-9]*)(?:[.]([0-9]*))?$/.exec(t)
    if (!m || (m[1] === "" && (m[2] || "") === ""))
        return "An amount is written in digits, like 1.5."
    if ((m[2] || "").length > (Number(decimals) || 0))
        return "This token has " + (Number(decimals) || 0) + " decimal places at most."
    if (!/[1-9]/.test(t))
        return "The amount must be more than 0."
    if ((m[1] || "").replace(/^0+/, "").length > 39 - (Number(decimals) || 0))
        return "That amount is too large."
    return ""
}

/// A whole-token amount as typed, without spaces, commas or underscores.
export function wholeAmountText(text) {
    return String(text === null || text === undefined ? "" : text).replace(/[\s,_]/g, "")
}

/// A whole-token amount (`"1.5"`, decimals 18) as base-unit decimal digits (`"1500000000000000000"`),
/// or `""` when invalid. Pure decimal-string arithmetic.
export function wholeAmountToBase(text, decimals) {
    var t = wholeAmountText(text)
    var places = Number(decimals) || 0
    var m = /^([0-9]*)(?:[.]([0-9]*))?$/.exec(t)
    if (!m || (m[1] === "" && (m[2] || "") === ""))
        return ""
    var frac = m[2] || ""
    if (frac.length > places)
        return ""
    var whole = m[1] || "0"
    while (frac.length < places)
        frac += "0"
    var digits = (whole + frac).replace(/^0+(?=\d)/, "")
    return /^\d+$/.test(digits) ? digits : ""
}

/// `text` as the amount it is, written plainly, or "" when it isn't one (amountRead).
export function amountDigits(text, max) {
    return amountRead(text, max).digits
}

/// Why `text` can't be where a token goes (a name, `Public/<id>` or one of
/// this wallet's `Private/<id>`), or "" if it looks right. The module checks
/// it again. `definition`: the token being sent, for a Receive code made for one token.
export function tokenToProblem(text, definition) {
    var to = String(text === null || text === undefined ? "" : text).trim()
    if (to === "")
        return "Enter a name, or Public/ and an account ID."
    var read = parseRecipient(to, { token: definition, what: "it" })
    if (to.indexOf(RECEIVE_CODE_PREFIX) === 0 || read.chainKey)
        return read.error || ""
    if (read.kind === "initial_key" || read.kind === "pay_address")
        return "An initial key is only for LEZ. To send a token, ask for the address: Public/ and the account ID."
    if (/^(Public|Private)\//.test(to))
        return /^(Public|Private)\/[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(to) ? "" : "That isn't an account. It's Public/ (or Private/) and then the account ID, letters and digits."
    if (/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(to))
        return "To send to an account, write Public/ and then its ID."
    if (!/^@?[a-z0-9-]{1,32}(\.lez)?$/i.test(to))
        return "A name is 1-32 letters, digits and hyphens."
    return ""
}

/// Whether a token send is proven on this computer (minutes) rather than sent
/// publicly in one block: from the private account, or to anything but a
/// public account (a name's tokens go to its private keys).
export function tokenSendProves(fromPrivate, to) {
    return !!fromPrivate || !/^Public\//.test(String(to).trim())
}

/// A token as people read it: its definition's name, or a stand-in when the
/// definition gives none.
export function tokenShown(name) {
    var text = String(name === null || name === undefined ? "" : name).trim()
    return text === "" ? "unnamed token" : text
}

/// Decimal text with thousands grouped: "1,234,567".
function groupDigits(digits) {
    return String(digits).replace(/\B(?=(\d{3})+(?!\d))/g, ",")
}

/// The network fee a transfer will cost, from `cli_fee`'s quote: "about 8,000
/// (at most 18,000 held while it runs)". From a private account the fee is paid
/// inside the proof. "" while there is no quote.
export function feeEstimate(quote, fromPrivate) {
    if (!quote)
        return ""
    var estimate = fromPrivate ? quote.private_transfer : quote.public_transfer
    if (!estimate || !/^\d+$/.test(String(estimate.about)) || !/^\d+$/.test(String(estimate.at_most)))
        return ""
    var about = "about " + groupDigits(estimate.about)
    if (String(estimate.at_most) === String(estimate.about))
        return about
    return about + (fromPrivate ? " (at most " + groupDigits(estimate.at_most) + " if fees climb before it lands)"
                                : " (at most " + groupDigits(estimate.at_most) + " held while it runs)")
}

/// What a finished job's `fee` says it cost: "Fee paid: 7,950." or "".
export function feePaid(fee) {
    if (!fee || !/^\d+$/.test(String(fee.paid)))
        return ""
    return "Fee paid: " + groupDigits(fee.paid) + "."
}

/// What a job that failed says, in one line: the module's `problem` (built from the CLI's
/// error), else `lead` and the CLI's `Error:` line, never the last line of its cause chain
/// ("2: Connection refused (os error 61)", transfer-failure-text-is-last-cause-line).
/// The Activity rows a filter shows: "" (this network's rows and the Logos Blockchain's), "logos",
/// "lez", "bridge", or "earlier" (only rows the module marks `earlier`: our old rc3 chain or
/// LEZ 0.3, never the current LEZ testnet's). 0.19.2's rule, moved here to be tested (0.21.20).
export function activityFiltered(rows, filter) {
    return (rows || []).filter(function(e) {
        if (filter === "earlier") return e.earlier === true
        if (e.earlier === true) return false
        return filter === "" || filter === undefined || (filter === "bridge" ? (e.kind === "bridge" || e.kind === "split") : e.chain === filter)
    })
}

/// The link under Activity's rows to the rows of earlier test networks, or "" when there are
/// none or they are shown. 0.21.20: it was a fifth tab, "Earlier network (our test network)",
/// which wrapped onto a line of its own right above the current rows and read as their heading
/// (Jef's screen: current LEZ 0.4.1 payments "under" it).
export function activityEarlierLink(rows, filter) {
    if (filter === "earlier")
        return ""
    var n = (rows || []).filter(function(e) { return e.earlier === true }).length
    if (n === 0)
        return ""
    return "Show " + n + (n === 1 ? " entry" : " entries") + " from earlier test networks (our old LEZ 0.4 test chain, LEZ 0.3)"
}

/// What heads Activity while the earlier networks' rows are shown.
export const ACTIVITY_EARLIER_HEADING = "From earlier test networks (our old LEZ 0.4 test chain, LEZ 0.3), not the LEZ testnet in use."

/// How long the names tool waits for a sent change's block before it says "not seen yet, still
/// checking" (cli INCLUSION_MAX_WAIT_S), in seconds.
export const PUBLIC_SEND_WAIT_S = 600

/// A public send's line while its job runs, following the time since it started (0.21.20, Jef's
/// screen: "one block (about 60 seconds)" stayed up for minutes while the testnet was slow).
/// `label` names it ("Your payment to …"); `net` is "0.4" (a block about 60 s) or older (30 s).
/// Never "about 60 seconds" once that has passed; after 2 min it says the network is slow and
/// that it is sent, so it isn't sent again; after the tool's wait, "not in a block yet".
export function publicSendLine(label, seconds, net) {
    var s = Math.max(0, Math.floor(Number(seconds) || 0))
    var block = net === "0.4" ? 60 : 30
    var minutes = Math.floor(s / 60)
    var sofar = minutes >= 1 ? " " + minutes + " min so far." : ""
    if (s < block)
        return label + ": sending it publicly, one block (about " + block + " seconds)" + (s >= 5 ? ", " + s + "s so far." : ".")
    if (s < 120)
        return label + ": sending it publicly; its block is taking longer than the usual " + block + " seconds, " + s + "s so far." + (s >= 60 ? " It's sent; don't send it again." : "")
    if (s < PUBLIC_SEND_WAIT_S)
        return label + ": taking longer than usual: the network is slow. It's sent; don't send it again." + sofar
    return label + ": not in a block yet, still checking. It's sent; don't send it again." + sofar
}

/// A token send's line while it runs. `send` is the job's `send` field ({steps, step, doing,
/// transfer_sent}) or null; `multi`: Review planned a top-up, before the first status arrives.
export function tokenSendRunningLine(label, seconds, net, send, multi) {
    var s = Math.max(0, Math.floor(Number(seconds) || 0))
    var minutes = Math.floor(s / 60)
    var sofar = minutes >= 1 ? ", " + minutes + " min in all so far" : ""
    if (send && Number(send.steps) >= 2) {
        var step = Number(send.step) || 1
        var steps = Number(send.steps)
        if (send.transfer_sent === true)
            return label + ": step " + step + " of " + steps + ", the transfer is sent; waiting for its block" + sofar + ". Don't send it again."
        if (step === steps)
            return label + ": step " + step + " of " + steps + ", sending the transfer" + sofar + "."
        var doing = clean(send.doing || "a preparing step")
            .replace(/ \([0-9]+ base units\)/g, "")
            .replace(/^moving ([0-9]{4,})(?=(\.[0-9]+)?\b)/, function(_, d) { return "moving " + grouped(d) })
        var split = clean(send.split || "")
        if (split !== "" && /^moving /.test(doing))
            return label + ": step " + step + " of " + steps + " — " + split + " Waiting for its block" + sofar + ". The transfer goes out once this lands."
        return label + ": step " + step + " of " + steps + ", " + doing + ". Waiting for its block" + sofar + ". The transfer goes out once this lands."
    }
    if (multi === true)
        return label + ": sending it publicly, in two or three steps (1–3 minutes)."
    return publicSendLine(label, seconds, net)
}

/// Whether a token send ended before its last step: nothing went to the recipient.
export function tokenSendNotSent(job) {
    var value = job || {}
    return value.state !== "done" && !!(value.send && Number(value.send.steps) >= 2 && value.send.transfer_sent === false)
}

/// What a token send stopped before its last step says (`tokenSendNotSent`).
export function tokenSendNotSentLine(job) {
    var value = job || {}
    var send = value.send || {}
    var step = Number(send.step) || 1
    var steps = Number(send.steps) || 2
    var landed = Number(send.landed) || 0
    if (send.waiting) {
        var doing = clean(send.doing || "a preparing step")
            .replace(/ \([0-9]+ base units\)/g, "")
            .replace(/^moving ([0-9]{4,})(?=(\.[0-9]+)?\b)/, function(_, d) { return "moving " + grouped(d) })
        return "Not sent. Step " + step + " of " + steps + " (" + doing + ") is still waiting for a block, so the transfer didn't go out. Nothing went to the recipient. Send again in a few minutes; it carries on from there."
    }
    var cause = clean(String(value.problem || "")).replace(/^The token transfer didn't go through:\s*/, "").trim()
    if (cause === "")
        cause = "it stopped without saying why."
    var landedNote = landed > 0
        ? (landed === 1 ? "Step 1 of " + steps + " landed. " : "The first " + landed + " of " + steps + " steps landed. ")
        : ""
    return "Not sent: " + cause + " " + landedNote + "Nothing went to the recipient. You can send again; it carries on from there."
}

/// Whether a job sent its change and then stopped waiting for its block without seeing it
/// (0.21.20 "not seen yet, still checking"; an older tool's "was not applied: it was not in a
/// block"; the LEZ wallet's "not found in preconfigured amount of blocks"). It may still land:
/// never "didn't go through", and nothing invites sending it again. A revert is not this.
export function jobNotSeenYet(job) {
    var value = job || {}
    if (tokenSendNotSent(value))
        return false
    var text = String(value.problem || "") + "\n" + String(value.log_tail || "")
    if (/reverted/.test(text))
        return false
    if (value.state !== "done" && value.send && value.send.transfer_sent === true && value.send.waiting)
        return true
    return /not seen yet|still checking|not found in preconfigured amount of blocks|not in a block|in no block|was not included|not found in a block/.test(text)
}

/// What a job that may still land says (`jobNotSeenYet`).
export const NOT_SEEN_YET_LINE = "Sent, but not seen in a block yet; still checking. It may still go through, so don't send it again. History shows it when it lands."

/// Whether a Send problem line is a wait (amber), not an error (red).
export function problemIsWait(text) {
    var s = String(text || "")
    return s === NOT_SEEN_YET_LINE || s.indexOf("so it may have gone through") >= 0 || s.indexOf("Not sent. Step ") === 0
}

/// The History row of job `jobId` (rows carry `job`), or null.
export function activityRowOfJob(rows, jobId) {
    var id = String(jobId || "")
    if (id === "" || !Array.isArray(rows))
        return null
    for (var i = 0; i < rows.length; i++) {
        if (rows[i] && String(rows[i].job || "") === id)
            return rows[i]
    }
    return null
}

/// label + " done" + (block ? ", in block N" : "") + "." + (fee paid ? " Fee paid: F." : "")
export function payDoneLine(label, value) {
    var block = jobBlock(value)
    var paid = feePaid(value && value.fee)
    return String(label || "") + " done" + (block !== "" ? ", in block " + block : "") + "." + (paid !== "" ? " " + paid : "")
}

/// Shown right after Send it is pressed while a name's payment target is being read (0.23.9, F6).
export function payStartingLine(to) {
    var raw = clean(String(to === null || to === undefined ? "" : to)).trim()
    if (raw === "")
        return "Sending…"
    var parsed = parseRecipient(raw, { acceptBarePublic: true })
    if (parsed.kind === "name")
        return "Sending to " + raw + ": reading where it is paid…"
    return "Sending…"
}

/// What a followed send says now, from its History row: {state: "waiting"|"done"|"failed", line}.
/// waiting → NOT_SEEN_YET_LINE; done → label + " done" + (block ? ", in block N" : "") + "." + (fee paid ? " Fee paid: F." : "");
/// failed → the row's `problem`, cleaned, else label + " didn't go through."
export function followedSendLine(label, row) {
    if (!row || typeof row !== "object")
        return { state: "waiting", line: NOT_SEEN_YET_LINE }
    if (row.state === "done")
        return { state: "done", line: payDoneLine(label, row) }
    if (row.state === "failed") {
        var problem = row.problem ? clean(String(row.problem)).trim() : ""
        return { state: "failed", line: problem !== "" ? problem : String(label || "") + " didn't go through." }
    }
    return { state: "waiting", line: NOT_SEEN_YET_LINE }
}

export function jobProblem(job, lead) {
    var value = job || {}
    if (tokenSendNotSent(value))
        return tokenSendNotSentLine(value)
    if (jobNotSeenYet(value))
        return NOT_SEEN_YET_LINE
    // The module's problem and the CLI's log carry the chain's own words: cleaned before they show.
    // Another send from the same account still waiting for its block: the mempool refuses the
    // next one ("nonce 39 is already pending"). Said plainly, with what to do (0.21.6).
    if (/nonce \d+ is already pending/i.test(String(value.problem || "") + "\n" + String(value.log_tail || "")))
        return "Another payment from this account is still waiting for its block, so the chain refused this one. Nothing was sent. Try again in a minute."
    if (value.problem)
        return clean(value.problem)
    var lines = String(value.log_tail || "").split("\n").map(function(line) { return clean(line).trim() }).filter(function(line) { return line !== "" })
    var error = lines.filter(function(line) { return /^Error:/.test(line) })[0]
    var why = error !== undefined ? error.replace(/^Error:\s*/, "") : lines.length > 0 ? lines[lines.length - 1] : ""
    return lead + ": " + (why !== "" ? why : "it stopped without saying why")
}

/// An account as listed in Settings: its nickname, else its kind; the default
/// account of each kind is the one the wallet pays and registers from.
/// An account's title: only a registered name ever names an account, so without one it
/// is "Private account" or "Public account" (nicknames and display names never title it).
export function accountTitle(entry) {
    if (!entry)
        return ""
    return entry.kind === "private" ? "Private account" : "Public account"
}

/// The accounts sorted for Settings: private ones first, the default of each
/// kind leading its kind, the rest in wallet order.
export function accountsShown(list) {
    var rows = Array.isArray(list) ? list.slice() : []
    var rank = function(entry) { return (entry.kind === "private" ? 0 : 2) + (entry["default"] ? 0 : 1) }
    return rows.map(function(entry, i) { return [rank(entry), i, entry] })
        .sort(function(a, b) { return a[0] - b[0] || a[1] - b[1] })
        .map(function(pair) { return pair[2] })
}

/// The approval sheet's publisher line, from the Program Registry's check of the asking app
/// (`verify_app`): `{text, tone}`, tone `good`, `warn` or `plain`; null to show nothing.
export function publisherLine(publisher) {
    if (!publisher || typeof publisher !== "object")
        return null
    var name = String(publisher.publisher || "")
    switch (publisher.status) {
    case "verified":
        return { text: name + " ✓ verified publisher", tone: "good" }
    case "mismatch":
        return { text: "Claims " + name + ", but " + name + " doesn't vouch for this copy. It may be a fake.", tone: "warn" }
    case "not_published":
        return { text: "Claims " + name + ", but " + name + " doesn't list this app.", tone: "warn" }
    case "no_such_name":
        return { text: "Claims " + name + ", which isn't a registered name.", tone: "warn" }
    case "unclaimed":
        return { text: "Not published under any LNS name, so who made it can't be checked.", tone: "plain" }
    case "unavailable":
        return { text: "Couldn't check who publishes it (the Program Registry module isn't installed or didn't answer).", tone: "plain" }
    case "checking":
        return { text: "Checking who publishes it…", tone: "plain" }
    }
    return null
}

// The accounts ticked when a request's sheet opens (or what it knows changes, requestTickKey).
// Nothing while the Program Registry is still being asked (`checking`) or when the app's publisher
// check failed (it may be a fake, M-2). A declaration or a token source is ticked only when
// exactly one account is shared with the app (that one), else nothing; a request naming an account
// ticks that one; anything else ticks nothing.
export function preTicked(request, publisherFailed, hint) {
    if (!request || request.checking === true || publisherFailed)
        return []
    var choices = request.choices || []
    var offered = function(account) { return choices.some(function(choice) { return choice.account === account }) }
    var own = typeof hint === "string" && hint !== "" ? hint : ""
    // An access request: nothing new ticked unless an account was named for it; the person picks.
    // Named by this app's own screen (the bridge's claim, `hint`): that box. Named by the app
    // itself (`account_hint`): that box only when it is a public account; a private one is never
    // ticked for another app. The person still decides.
    if (request.kind === "connect") {
        // What the app has, or had until it dropped its own access to ask again (Vest's "Share a
        // private account"; the module marks it `shared_before`, 0.21.1): ticked again, so adding
        // one account doesn't lose the others. The person shared those with this app already.
        var kept = choices.filter(function(choice) { return choice.granted === true || choice.shared_before === true }).map(function(choice) { return choice.account })
        var plus = function(account) { return kept.indexOf(account) >= 0 ? kept : kept.concat([account]) }
        if (own !== "" && offered(own))
            return plus(own)
        var asked = typeof request.account_hint === "string" ? request.account_hint : ""
        return /^Public\//.test(asked) && offered(asked) ? plus(asked) : kept
    }
    // The account the app asked about, when it named one and it is offered.
    if (typeof request.account === "string" && offered(request.account))
        return [request.account]
    var hinted = typeof request.account_hint === "string" ? request.account_hint : own
    var given = choices.filter(function(choice) { return choice.granted })
    if (request.kind === "programs" || request.kind === "token_source") {
        // The claim this app's own screen is running for: its account, when it is shared with the
        // app (a wallet that shares two accounts with the bridge ticked none, and Approve stayed
        // dim with the choice hidden under Details: the owner's first v4 claim, 15 Nov).
        var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "") }
        var hintedGiven = typeof hinted === "string" && hinted !== "" ? given.filter(function(choice) { return bare(choice.account) === bare(hinted) }) : []
        if (hintedGiven.length === 1)
            return [hintedGiven[0].account]
        return given.length === 1 ? [given[0].account] : []
    }
    // A call whose app prefers a signer (Names 0.22, `prefer`: the account holding the token it
    // spends): that box, when the app was given it. The person still chooses.
    if (request.kind === "call" && /^Public\//.test(String(request.account_hint || "")))
        return given.filter(function(choice) { return choice.account === request.account_hint }).map(function(choice) { return choice.account })
    // A payment or a call with only one account that can pay or sign it: that one, so the sheet
    // doesn't wait on a choice that isn't one (headless matrix, 2026-12-14). Never for access,
    // private accounts or a compact sheet; a risky request still needs its own tick (canApprove).
    if (PAYING_KINDS.indexOf(request.kind) >= 0 && choices.length === 1)
        return [choices[0].account]
    // A payment or a call with several accounts offered: the wallet's main public account (the
    // module lists it first, set to pay) starts ticked and the person can pick another. Jef,
    // 2026-12-15: "this doesnt need to pick from ALL wallets most are empty. should be default,
    // let me choose" (replaces SF-4's nothing-ticked rule for these kinds). Never a private
    // account: one isn't ticked for another app.
    if (PAYING_KINDS.indexOf(request.kind) >= 0) {
        var main = choices.filter(function(choice) {
            return choice && choice.pays === true && choice.account_kind !== "private" && /^Public\//.test(String(choice.account || ""))
        })
        if (main.length > 0)
            return [main[0].account]
    }
    // Anything else, access included: only an account the app named is ticked; otherwise the
    // person chooses (the wallet's main account is not necessarily the one the app is for: an
    // imported account comes after it). SF-4.
    return []
}

/// Requests paid or signed by the account on the sheet ("Pay from", "Sign with").
const PAYING_KINDS = ["transfer", "call", "calls", "set_text"]

/// What the sheet says when no account can be offered for a request of `kind`. `walletHere`:
/// the names CLI's wallet exists (cli_status `wallet`). A payment is offered only the wallet's
/// main accounts (the ones set to pay); a wallet with accounts but none set to pay was told it had
/// no accounts at all (headless matrix, 2026-12-14).
export function noAccountLine(kind, walletHere) {
    if (kind === "call" || kind === "calls")
        return "No account can sign this yet. Your wallet's public accounts are being read; if none shows, create your wallet first (Create my wallet)."
    if (walletHere === true && kind === "transfer")
        return "No account is set to pay from yet. Pick the account to pay from: Settings > Accounts > Pay from this."
    return "Your wallet has no accounts yet. Create your wallet first (Create my wallet)."
}

/// Whether the request sheet's Approve can be pressed. `s`: {request, busy, chosen (the ticked
/// accounts), risky (the request needs the warning's tick), understood (that tick), settling (the
/// sheet shows this request for less than a second)}. An account
/// must be ticked for every kind; when none could be ticked for the person, the short sheet shows
/// the accounts (appNeedsChoice), so Approve is never dim with nothing to do on the screen.
export function canApprove(s) {
    var st = s || {}
    var request = st.request
    if (!request || st.busy || !Array.isArray(st.chosen) || st.chosen.length === 0)
        return false
    // Asked for another zone than the one in use: the same account ID is another account there.
    if (request.zone_in_use === false)
        return false
    // Shown a moment ago, in the place of another one: a click meant for that one must not count.
    if (st.settling === true)
        return false
    // The Program Registry is still being asked about it (the module refuses it too, M-2), or the
    // name it changes is still being read.
    if (request.checking === true || request.point_checking === true)
        return false
    if (st.risky && !st.understood)
        return false
    // A private call can be approved only once the wallet has simulated it and found nothing it
    // refuses (docs/wallet/BRIDGE-SDK.md).
    if (request.kind === "private_call" && (request.check !== "ready" || !request.sheet || request.sheet.refused))
        return false
    // A call someone else pays for: only what the wallet built and didn't refuse.
    if (request.kind === "relayed_call" && (!request.sheet || request.sheet.refused))
        return false
    // A public call whose chosen account can't cover what it moves plus the fee held while it runs.
    if (request.kind === "call" && st.feeShort && st.feeShort.short === true)
        return false
    // A call that reaches token accounts (Names 0.21): only once its trial run, with the ticked
    // account, shows what it moves.
    if (tokenTrialProblem(request, st.chosen) !== "")
        return false
    return true
}

/// Names 0.21: the trial run of a token call with the ticked account (`request.token_trials`,
/// by account), else the one with the account offered first (`request.token_trial`) when that is
/// the one ticked, else null.
export function tokenTrialFor(request, chosen) {
    if (!request || typeof request !== "object")
        return null
    var picked = Array.isArray(chosen) && chosen.length > 0 ? String(chosen[0] || "") : ""
    var trials = request.token_trials && typeof request.token_trials === "object" ? request.token_trials : null
    if (picked !== "" && trials && trials[picked] && typeof trials[picked] === "object")
        return trials[picked]
    var first = request.token_trial && typeof request.token_trial === "object" ? request.token_trial : null
    if (first && (picked === "" || String(first.signer || "") === picked))
        return first
    return null
}

/// Names 0.21: why a public call that reaches token accounts can't be approved yet with the ticked
/// account ("" when it can, or when it reaches none). Its sheet shows what the wallet's trial run
/// with that account moves (`{state, ok, signer, lines, why}`); Approve waits until it ran and
/// didn't fail.
export function tokenTrialProblem(request, chosen) {
    if (!request || request.kind !== "call" || request.reaches_tokens !== true)
        return ""
    var trial = tokenTrialFor(request, chosen)
    var picked = Array.isArray(chosen) && chosen.length > 0 ? String(chosen[0] || "") : ""
    if (!trial && picked !== "")
        return "The wallet hasn't tried this call with " + picked + ". Choose an account it tried, or reject it."
    if (!trial || trial.state === "trying")
        return "Waiting for the wallet's trial run of this call (it shows what moves)."
    if (trial.ok !== true)
        return String(trial.why || "The wallet's trial run doesn't show what this call moves, so it can't be approved.")
    return ""
}

/// Names 0.21: what a public call that reaches token accounts moves with the ticked account, for
/// its sheet: the trial run's lines when it is ready, one line while it runs, and none when it
/// failed (its reason is shown once, as the red line: `tokenTrialProblem`; round 6, R6-4). Never
/// fewer lines than the trial shows.
export function tokenTrialLines(request, chosen) {
    if (!request || request.kind !== "call" || request.reaches_tokens !== true)
        return []
    var trial = tokenTrialFor(request, chosen)
    if (!trial || trial.state === "trying")
        return ["The wallet is trying this call to see what it moves…"]
    if (trial.ok !== true)
        return []
    var lines = Array.isArray(trial.lines) ? trial.lines.map(function(line) { return String(line) }) : []
    return lines.length > 0 ? lines : ["The trial run moves no tokens."]
}

/// Names 0.21 round 6 (R6-1): whether the ticked account's trial of a token call failed because
/// the names tool in use can't try calls or is older than the token report (`needs_prover`): the
/// sheet then offers the one-time proving tool download private claims use.
export function tokenTrialNeedsProver(request, chosen) {
    if (!request || request.kind !== "call" || request.reaches_tokens !== true)
        return false
    var trial = tokenTrialFor(request, chosen)
    return !!trial && trial.ok !== true && trial.needs_prover === true
}

/// Whether the Add box's failure says the name isn't this wallet's (not registered, or held by
/// someone else): then the box offers Register instead of the CLI's words.
export function addNameNotYours(line) {
    return /doesn't hold|does not hold|is not registered|isn't registered|not registered/i.test(String(line || ""))
}

/// The one line shown under a name in My names when its NFT tier could not be
/// checked. `reason` is the module's plain error sentence, or why the read never
/// finished. A trailing full stop is removed so the line has just one.
/// A name's tied NFT (registry v8) from a `resolve` answer, in the shape the app's name cards
/// use (`nameDeeds[name].deed`): `{definition, nft_program, token_account, shielded}` with
/// `definition` the token id; null when the answer carries none.
export function nameNftOf(record) {
    var nft = record && typeof record === "object" ? record.nft : null
    if (!nft || typeof nft !== "object" || !nft.token_id)
        return null
    return {
        definition: String(nft.token_id),
        nft_program: String(nft.program || "").replace(/^Public\//, ""),
        token_account: String(nft.token_account || ""),
        shielded: nft.shielded === true
    }
}

export function deedCheckLine(name, reason) {
    var why = String(reason || "").trim().replace(/[.!?]+$/, "")
    return "Couldn't check whether " + name + " can have an NFT: " + (why || "the check didn't finish") + ". Open Names again to retry."
}

/// The accounts a request's sheet offers. A program declaration for the claim this app's own
/// screen is running offers only the claim's account (`hint`) when the wallet offers it: another
/// one can't be the claim's (15 Nov, the owner picked another and the claim didn't go on).
export function sheetChoices(request, hint) {
    var choices = request && Array.isArray(request.choices) ? request.choices : []
    // A program call from another app: only the accounts shared with that app are offered. The
    // app built the call for one of them (Vest's claim must be signed by the account the schedule
    // pays); an account it was never given can't be right, and would show it that account.
    if (request && (request.kind === "call" || request.kind === "relayed_call")) {
        var shared = choices.filter(function(c) { return !!(c && c.granted) })
        if (shared.length > 0)
            return shared
    }
    if (!request || request.kind !== "programs" || typeof hint !== "string" || hint === "")
        return choices
    var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "") }
    var only = choices.filter(function(c) { return bare(c.account) === bare(hint) })
    return only.length > 0 ? only : choices
}

// What the request sheet warns about, as a set (sorted, no repeats): its warnings' texts, and a
// failed publisher check by its status. Compared as a set, so a warning that replaces another
// at the same count is still new (M-2).
export function requestWarnings(request, publisherFailed) {
    if (!request)
        return []
    var out = []
    var add = function(w) {
        var text = typeof w === "string" ? w : JSON.stringify(w)
        if (out.indexOf(text) < 0)
            out.push(text)
    }
    ;((request.sheet && request.sheet.warnings) || []).forEach(add)
    ;(request.warnings || []).forEach(add)
    if (publisherFailed)
        add("publisher failed: " + String(request.publisher && request.publisher.status || ""))
    return out.sort()
}

// What the request sheet's ticks were set for: the request, and what the wallet knows about it
// (the publisher check, whether the Program Registry is still being asked, its warnings). Any
// change runs tickStep.
export function requestTickKey(request) {
    if (!request)
        return ""
    var publisher = request.publisher && typeof request.publisher === "object" ? String(request.publisher.status || "") : ""
    var warnings = requestWarnings(request, false)
    // The accounts offered too (round 8 C2): one the wallet lists a moment later (a non-main public
    // account) changes the key, so an untouched sheet is ticked again and ticks it if it should be.
    var offered = (Array.isArray(request.choices) ? request.choices : []).map(function(c) { return c && c.account ? String(c.account) + (c.shared_before ? "*" : "") : "" }).join(",")
    return [request.id, publisher, request.checking === true ? "checking" : "", warnings.length, warnings.join("\u241E"), offered].join("|")
}

// What the sheet does with the ticks when a read of the requests comes back. `last`: what they
// were set for ({key, id, warnings}, or null); `touched`: the person changed them since.
// {action, key, id, warnings}, `action` one of:
//   "same"  nothing the sheet knows changed;
//   "keep"  the same request, ticked by the person, and nothing it warns about is new (the
//           publisher check flipping "checking" ↔ "unavailable"): their ticks stay;
//   "reset" a new request, untouched ticks, or anything new to warn about (a warning, a failed
//           publisher check, one coming back): ticked again from preTicked, and the "I've read
//           the warnings" box unticked (M-2).
// The new warnings are always what the next step compares with, so a warning that goes and
// comes back counts as new.
export function tickStep(last, request, publisherFailed, touched) {
    var key = requestTickKey(request)
    var warnings = requestWarnings(request, publisherFailed)
    var id = request ? String(request.id) : ""
    if (last && last.key === key && last.id === id && sameList(last.warnings, warnings))
        return { action: "same", key: key, id: id, warnings: warnings }
    var sameRequest = !!last && last.id === id && id !== ""
    var nothingNew = sameRequest && warnings.every(function(w) { return (last.warnings || []).indexOf(w) >= 0 })
    return { action: sameRequest && touched && nothingNew ? "keep" : "reset", key: key, id: id, warnings: warnings }
}

function sameList(a, b) {
    return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every(function(x, i) { return x === b[i] })
}

// Whether an access sheet is the short one ("<app> asks to see an account", that account
// ticked): only when an account was named for it, by the app (`account_hint`, `adding`) or by
// this app's own screen (`hint`), and it was ticked when the sheet opened (`preTicked`). Fixed
// for the request when the sheet opens: the person's own ticks never change which sheet it is.
export function connectShort(request, hint, preTicked) {
    if (!request || request.kind !== "connect")
        return false
    var named = typeof request.account_hint === "string" || request.adding === true || (typeof hint === "string" && hint !== "")
    // Accounts the app had before it dropped its access are ticked again (0.21.1): the full sheet,
    // so none of them (a private one included) is shared again out of sight under Details.
    var again = (request.choices || []).some(function(choice) { return choice && choice.shared_before === true })
    return named && !again && Array.isArray(preTicked) && preTicked.length > 0
}

// The name to show for app `app` (its module name), cleaned and cut to 40 characters.
/// `titles`: what appTitlesWith collected; without a title, the id itself.
export function appLabel(app, titles) {
    var title = titles && typeof titles[app] === "string" && app !== "names_ui" && !isPhoneApp(app) ? titles[app] : ""
    var id = clean(String(title || app || "").replace(/[\r\n\u000B\u000C\u0085\u2028\u2029]+/g, " ")).replace(/\s+/g, " ").trim()
    // The wallet's own requests say "Names Wallet", not its module id (0.23.1, Jef: "wtf is names_ui").
    if (id === "names_ui")
        return "Names Wallet"
    if (isPhoneApp(id))
        return phoneLabel("")
    if (id.length > 40)
        id = id.substr(0, 39) + "…"
    return id
}

// ── Names Remote: a phone paired by QR code (docs/remote/REMOTE-V1.md) ──

/// Why an approval didn't go through, for the approval sheet. A send to an account that is new on LEZ
/// needs that account's initial key, and the sheet has nowhere to paste one: it says where to instead.
export function approvalRefusedWords(message, app) {
    var text = String(message || "")
    if (text.indexOf(UNSEEN_ACCOUNT_MSG) < 0)
        return text
    return "Nothing was sent: this account is new on LEZ, and its first payment needs its initial key (shown on its owner's Receive page). Reject this, then "
        + (isPhoneApp(app) ? "ask again from your phone with that key as the address." : "send it from Wallet > Send with that key.")
}

/// Whether a request's `app` is a paired phone ("phone:" and 16 hex), not a Basecamp app.
export function isPhoneApp(app) {
    return /^phone:[0-9a-f]{16}$/.test(String(app || ""))
}

/// A phone as the wallet names it: always marked as a phone, since it chose its own name.
export function phoneLabel(name) {
    var shown = clean(String(name || "").replace(/[\r\n\u000B\u000C\u0085\u2028\u2029]+/g, " ")).replace(/\s+/g, " ").trim()
    if (shown.length > 40)
        shown = shown.substr(0, 39) + "…"
    return shown === "" ? "Your phone" : shown + " (your phone)"
}

/// The start of a phone's key, to tell two of the same name apart: "0123 4567".
export function phoneKeyShort(id) {
    var text = String(id || "").replace(/^phone:/, "")
    return /^[0-9a-f]{16}$/.test(text) ? text.substr(0, 4) + " " + text.substr(4, 4) : ""
}

/// `phone` as named beside the others: with its short key when another has the same name.
export function phoneNamed(phone, phones) {
    var label = phoneLabel(phone ? phone.name : "")
    var same = (Array.isArray(phones) ? phones : []).some(function(p) { return p && phone && p.id !== phone.id && phoneLabel(p.name).toLowerCase() === label.toLowerCase() })
    return same ? label + ", key " + phoneKeyShort(phone.id) : label
}

/// `app` (a phone's identity) as shown: its name from the phones paired now, else from a request
/// that carries it, else just "Your phone".
export function phoneShown(app, phones, requests) {
    var id = String(app || "").replace(/^phone:/, "")
    var phone = (Array.isArray(phones) ? phones : []).filter(function(p) { return p && p.id === id })[0]
    if (phone)
        return phoneNamed(phone, phones)
    var request = (Array.isArray(requests) ? requests : []).filter(function(r) { return r && r.app === app && r.phone_name })[0]
    return phoneLabel(request ? request.phone_name : "")
}

// ── Nearby phones: this computer's nodes for phones on the same Wi-Fi (docs/MESH-SHARE-V1.md) ──

/// The three choices, in the order shown.
export var MESH_CHOICES = [
    { mode: "off", label: "Off" },
    { mode: "share", label: "Share my network" },
    { mode: "local", label: "Local only" }
]

/// What the choice does, under the three.
export function meshModeWords(mode) {
    if (mode === "share")
        return "Phones on your Wi-Fi reach the Logos Blockchain and Names messages through this computer's online nodes."
    if (mode === "local")
        return "This computer runs its Logos Blockchain node and messages for phones on your Wi-Fi, and connects them to no other node on the internet. "
            + "That covers only those two, not the rest of this computer, and the Logos Blockchain node can still ask an internet time server for the time. Phones get only the blocks this computer already has. "
            + "Names, balances and sends on LEZ still need the internet."
    return "Nothing is shared, and nothing extra runs."
}

/// Said beside the choices, before one is made.
export var MESH_WIFI_LINE = "The phones must be on the same Wi-Fi as this computer. Anyone on that Wi-Fi can connect to these nodes, not only phones you paired, so use this only on your own Wi-Fi."
/// This computer's own Wi-Fi, for when there is none around.
export var MESH_OWN_WIFI_LINE = "This computer can make its own Wi-Fi. On a Mac: System Settings, General, Sharing, Internet Sharing, to devices using Wi-Fi, with WPA2/WPA3 security. "
    + "While it does, the Mac leaves the Wi-Fi it was on. Type the same name and password here, and phones join by scanning the code. Anyone who sees the code can join too."

/// Whether this computer's own Wi-Fi is in the code: {kind, text}.
export function meshWifiLine(status) {
    var wifi = meshOf(status, "wifi")
    if (!wifi.name)
        return { kind: "", text: "" }
    return wifi.on ? { kind: "done", text: "This computer's Wi-Fi is on, and the code has \u201c" + clean(String(wifi.name)) + "\u201d in it. A phone joins it by the scan." }
        : { kind: "caution", text: "This computer's Wi-Fi isn't on, so \u201c" + clean(String(wifi.name)) + "\u201d isn't in the code. Turn on Internet Sharing, and it is added by itself." }
}

/// Agreed to before the first start.
export var MESH_DISK_LINE = "This starts a Logos Blockchain node, which keeps the chain on this computer. That takes several GB of disk and keeps growing."

function meshOf(status, part) {
    return status && typeof status === "object" && status[part] ? status[part] : {}
}

/// The Logos Blockchain node in a line: {kind, text, action: "", "start", "stop_node" or "open", label}.
export function meshChainLine(status) {
    var mode = status ? status.mode : "off"
    var chain = meshOf(status, "chain")
    var line = function(kind, text, action, label) { return { kind: kind, text: text, action: action || "", label: label || "" } }
    // The node hands out its blocks only about an hour after each start.
    var wait = chain.serving === false ? " It starts giving phones its blocks about an hour after it starts." : ""
    switch (chain.state) {
    case "running":
        return line("done", chain.runs === "local"
            ? "Logos Blockchain node: running, local only." + wait
            : "Logos Blockchain node: running online, " + (Number(chain.peers) === 1 ? "1 peer." : (Number(chain.peers) || 0) + " peers.") + wait)
    case "starting":
        return line("working", "Logos Blockchain node: starting… It first reads the blocks kept on this computer, which can take several minutes.")
    case "stopping":
        return line("working", "Logos Blockchain node: stopping…")
    case "reading":
        return line("working", "Logos Blockchain node: checking what runs…")
    case "stopped":
        return line("caution", "Logos Blockchain node: stopped.", "start", "Start it")
    case "failed":
        return line("problem", clean(String(chain.error || "The Logos Blockchain node didn't start.")), "start", "Try again")
    case "needs_stop":
        return line("caution", "Not local only yet: " + (chain.runs === "online" ? "your Logos Blockchain node is running online" : "a Logos Blockchain node that Names didn't start is running")
            + ". It has to stop first. Mining stops with it, until you start it again.", "stop_node", "Stop it and go local only")
    case "unreadable":
        return line("caution", mode === "local"
            ? "Logos Blockchain node: it runs, but Names can't confirm it is local only, so there is no code."
            : "Logos Blockchain node: it runs, but Names can't read its address, so there is no code. Stop it in the Blockchain app, then start it here.", "start", "Try again")
    case "no_module":
        return line("caution", "Basecamp's Blockchain app doesn't answer: it isn't open, isn't installed, or is still starting its node. Open it once, and this carries on when it answers.", "open", "Open the Blockchain app")
    }
    return line("", "")
}

/// The messaging node in a line, the same way. It can change only when Basecamp is opened again.
export function meshMessagesLine(status) {
    var mode = status ? status.mode : "off"
    var messages = meshOf(status, "messages")
    var line = function(kind, text) { return { kind: kind, text: text } }
    var now = messages.runs === "local" ? "local only" : messages.runs === "other" ? "in a way another app chose" : "online as usual"
    switch (messages.state) {
    case "running":
        return line("done", messages.runs === "local" ? "Messages: running, local only." : "Messages: running online.")
    case "starting":
        return line("working", "Messages: starting…")
    case "reopen":
        return line("caution", "Messages still run " + now + ". Quit Basecamp and open it again to " + (mode === "local" ? "make them local only" : "share them")
            + ". Until then the code connects a phone to the Logos Blockchain node alone.")
    case "until_reopen":
        return line("caution", messages.runs === "local"
            ? "Messages stay local only until you quit Basecamp and open it again, so none arrive or leave over the internet."
            : "Messages stay reachable by nearby phones until you quit Basecamp and open it again.")
    case "no_module":
        return line("caution", "Messages: Basecamp's messaging module isn't running.")
    }
    return line("", "")
}

/// How many devices of the Wi-Fi are connected (another Basecamp counts too: they can't be told apart); "" while it can't be told.
export function meshPhonesLine(status) {
    if (!status || meshOf(status, "chain").state !== "running")
        return ""
    if (typeof status.phones !== "number")
        return "Names can't tell yet how many devices are connected."
    return status.phones === 0 ? "No device on your Wi-Fi is connected now." : status.phones === 1 ? "1 device on your Wi-Fi is connected now." : status.phones + " devices on your Wi-Fi are connected now."
}

/// Whether something is still changing, so Settings looks again soon.
export function meshMoving(status) {
    var moving = ["starting", "stopping", "reading"]
    return moving.indexOf(meshOf(status, "chain").state) >= 0 || meshOf(status, "messages").state === "starting"
}

/// Which part of Settings, Your phone shows: "off" (messages are off), "waiting" (a phone scanned
/// the code), "code", "phones" (some are connected) or "none"; "reading" before the first answer.
export function phonePart(status, code) {
    if (!status || typeof status !== "object")
        return "reading"
    if (status.waiting)
        return "waiting"
    if (status.offer && code)
        return "code"
    if (status.messages_on !== true)
        return "off"
    return Array.isArray(status.phones) && status.phones.length > 0 ? "phones" : "none"
}

/// How long the code still works: "Works for 9 more minutes, for one phone."
export function phoneCodeLine(expires, now) {
    var left = Number(expires) - Number(now)
    if (!(left > 0))
        return "This code has ended. Make a new one."
    var minutes = Math.ceil(left / 60000)
    return "Works for " + (minutes === 1 ? "1 more minute" : minutes + " more minutes") + ", for one phone."
}

/// The six digits in two halves, easier to compare: "493 201".
export function phoneDigits(code) {
    var text = String(code || "")
    return /^\d{6}$/.test(text) ? text.substr(0, 3) + " " + text.substr(3) : ""
}

/// The answer to the phone waiting, or a changed phone, as the module takes it (options_json).
export function phoneOptions(read, ask, accounts) {
    return JSON.stringify({ read: read === true, ask: ask === true, accounts: read === true ? (accounts || []) : [] })
}

/// `account` ticked or not in `chosen` (a new list), at most 8 as the module allows.
export function phoneAccountToggled(chosen, account) {
    var list = (chosen || []).slice()
    var at = list.indexOf(account)
    if (at >= 0)
        list.splice(at, 1)
    else if (list.length < 8)
        list.push(account)
    return list
}

/// Why the choices for a phone can't be saved yet, or "".
export function phoneChoiceWhy(read, accounts) {
    return read === true && !(accounts && accounts.length > 0) ? "Choose at least one account it may see." : ""
}

/// What a connected phone may do, in one line.
export function phoneCanLine(phone) {
    if (!phone)
        return ""
    if (phone.paused)
        return "Paused: everything it asks is refused."
    var count = (phone.accounts || []).length
    var sees = phone.read ? "sees the balance of " + (count === 1 ? "1 account" : count + " accounts") : ""
    var asks = phone.ask ? "asks for payments you approve here" : ""
    if (sees === "" && asks === "")
        return "Connected; allowed nothing yet."
    var line = sees !== "" && asks !== "" ? sees + ", and " + asks : sees + asks
    return line.charAt(0).toUpperCase() + line.substr(1) + "."
}

/// Whom a payment request pays, as its sheet says it: a bare initial key as the account it is of
/// (`pays_account`, worked out by the module), so a person can compare it.
export function paysTo(request) {
    if (!request)
        return ""
    return String(request.pays_account || request.destination || "")
}

/// Said under "To" when a payment names an initial key instead of an account.
export function paysKeyLine(request) {
    var key = request && request.pays_account ? String(request.destination || "").replace(/^.*\+/, "") : ""
    return /^[0-9a-f]{66}$/i.test(key) ? "Asked for by its initial key " + key.substr(0, 8) + "…" + key.substr(58) + ", as for an account new on LEZ. The key belongs to the account above." : ""
}

// What to do once an approve or reject of an app's request has an outcome: `outcome` is
// `request_outcome`'s value (null when it couldn't be read), `approve` whether the person
// approved, `label` what the app is called. {settled, back, notice, tone}:
//   settled  false: the wallet hasn't decided it yet (still `pending`: the approve didn't take);
//   back     go back to the app that asked (it was sent, given, or rejected);
//   notice   a line for the person, with tone false (done), "waiting" or true (a problem).
// A call that failed keeps the person here, with the whole reason: it is said only in Names.
export function answerOutcome(outcome, approve, label) {
    var who = label || "the app"
    if (!outcome || typeof outcome !== "object")
        return { settled: false, back: false, notice: "", tone: true }
    var state = String(outcome.state || "")
    if (state === "pending")
        return { settled: false, back: false, notice: "", tone: true }
    if (state === "failed") {
        // Sent and waiting for its block, or held back by this account's last send still waiting:
        // said amber, and back to the app (blockWaitNotice). `failure`: the red sheet (appFailure).
        var waits = blockWaitNotice(String(outcome.problem || "") + "\n" + String(outcome.error || ""), who)
        if (waits !== null)
            return { settled: true, back: true, tone: "waiting", notice: waits }
        return { settled: true, back: false, tone: true, failure: true,
                 notice: "Couldn't send it for " + who + ": " + bridgeText(outcome.problem || outcome.error || "it wasn't sent", 300) }
    }
    if (state === "rejected" || state === "cancelled" || state === "expired")
        return { settled: true, back: !approve || state === "rejected", notice: "", tone: false }
    if (state === "done")
        return { settled: true, back: true, tone: false, notice: (outcome.kind === "call" ? "Sent for " : "Done for ") + who + "." }
    if (state === "sent") {
        var tx = shortTx(outcome.tx)
        return { settled: true, back: true, tone: "waiting",
                 notice: "Sent for " + who + (tx !== "" ? " (" + tx + ")" : "") + "; waiting for its block…" }
    }
    // approved (access), running (a payment under way): the app follows it itself.
    return { settled: true, back: true, notice: "", tone: false }
}

/// The sheet's line for the one LNS change a batch of calls leads to (`then`, Names 0.24.1), or ""
/// when there is none. Approving the calls approves it: the app sets it once the calls are in,
/// with no second sheet (Jef, 2026-12-15: "then it did a second sig for the NAMES thats stupid").
export function followUpLine(then) {
    if (!then || typeof then !== "object" || then.kind !== "set_text")
        return ""
    var name = clean(String(then.name || ""))
    var key = clean(String(then.key || ""))
    if (name === "" || key === "")
        return ""
    var what = key === "cid" ? "point it at the stored file (its cid record)" : "set its " + key + " record"
    return then.action === "register_and_set"
        ? "Register " + name + " if it's free (paid from your main public account, as when you register it yourself) and " + what + ". Nothing else is asked of you."
        : "Change " + name + ": " + what + ". Nothing else is asked of you."
}

// A send made but not in a block yet (the batch runner's "<hash> was sent but not confirmed in a
// block yet", a payment job's "not seen yet"), or one the mempool refused because the account's
// last send still waits ("Account <who>'s nonce N is already pending"). Neither is a failure to
// show in red: the testnet is slow or stopped for a while (block 18510 for minutes, 2026-12-15).
// Jef: "it all looks like it DIDNT work". The answer to the app that asked doesn't change.
const SENT_NOT_LANDED = /was sent but not confirmed in a block yet|not seen yet|was not applied: it was not in a block/i
const LAST_SEND_PENDING = /nonce \d+ is already pending/i

/// The amber line for a send that waits on a block (see above), or null for anything else.
/// `problem`: the request's problem (and error); `who`: the app it was for.
export function blockWaitNotice(problem, who) {
    var text = String(problem || "")
    var app = who || "the app"
    if (LAST_SEND_PENDING.test(text)) {
        var named = /Account\s+(.+?)'s nonce \d+ is already pending/i.exec(text)
        var account = named ? clean(named[1]).trim() : ""
        return "Your last send from " + (account !== "" ? account : "this account") + " is still waiting for a block. Try again once it lands (check Activity)."
    }
    if (SENT_NOT_LANDED.test(text))
        return "Sent for " + app + ", waiting for the testnet to put it in a block. " + app.charAt(0).toUpperCase() + app.substr(1) + " will carry on once it lands."
    return null
}

/// The sidebar's sections and the Wallet's views, as Main.qml shows them.
export const SECTIONS = ["wallet", "activity", "collectibles", "messages", "profile", "posts", "search", "settings"]
export const WALLET_VIEWS = ["home", "send", "receive", "stake", "add", "bridge", "bridgemove", "ethreceive", "sendback", "claim", "pclaim", "account", "names"]

/// Where a page change goes (go, openWallet). `kind`: "section" or "view"; `target`: what was
/// asked; `name`: a name known to the caller, if any. {ok, section, view, name}: `ok` false for
/// an undefined, empty or unknown target, which QML would refuse on its string property and so
/// leave the last page showing (Jef: "the target is undefined", 2026-12-15). Then it falls back
/// to the name's page (`name` set: Search with that name), else the Wallet's home.
export function navTarget(kind, target, name) {
    var asked = typeof target === "string" ? target : ""
    if (kind === "view" && WALLET_VIEWS.indexOf(asked) >= 0)
        return { ok: true, section: "wallet", view: asked, name: "" }
    if (kind !== "view" && SECTIONS.indexOf(asked) >= 0)
        return { ok: true, section: asked, view: "", name: "" }
    var known = typeof name === "string" ? name.trim().toLowerCase().replace(/\.lez$/, "") : ""
    if (/^[a-z0-9-]{1,32}$/.test(known))
        return { ok: false, section: "search", view: "", name: known }
    return { ok: false, section: "wallet", view: "home", name: "" }
}

/// The page an app's request is about, shown under its sheet and its result: Names otherwise
/// stayed on whatever page was open last (Jef answered a ChunkTech request and was left on
/// Collectibles, 2026-12-15). {section, view, name}, or null to stay put (access, secrets,
/// programs, token lists: the sheet is the whole of it).
///   set_text (point, register and set)  its name's page (Search with the name), else Names
///   payments and program calls          Activity
///   NFT requests                        Collectibles
export function requestPage(request) {
    if (!request || typeof request !== "object")
        return null
    var kind = String(request.kind || "")
    if (kind === "set_text") {
        var name = String(request.name || request.display || "").trim().toLowerCase().replace(/\.lez$/, "")
        return /^[a-z0-9-]{1,32}$/.test(name) ? { section: "search", view: "", name: name } : { section: "wallet", view: "names", name: "" }
    }
    if (["call", "calls", "transfer", "relayed_call", "private_call"].indexOf(kind) >= 0)
        return { section: "activity", view: "", name: "" }
    if (["nft_list", "nft_transfers", "membership_proof"].indexOf(kind) >= 0)
        return { section: "collectibles", view: "", name: "" }
    return null
}

/// While the module still reads the name a set_text changes (0.26.3): the sheet's calm line, else "".
export function setTextCheckingLine(request) {
    if (!request || request.kind !== "set_text" || request.point_checking !== true)
        return ""
    return request.main_name === true && !request.name ? "Checking your main name…" : "Checking your name…"
}

/// On the sheet of an app that asks to write one entry without having access (`quiet`, 0.26.2):
/// what approving tells it, and what it doesn't give.
export function setTextAccessLine(request) {
    if (!request || request.kind !== "set_text" || request.quiet !== true)
        return ""
    return (request.main_name === true ? "The app isn't told which name this is unless you approve. " : "")
        + "Approving writes this one entry"
        + ((request.granted || []).length > 0 ? "; the app gets no new access." : "; the app gets no access to your accounts.")
}

/// Shortens a transaction hash for a one-line notice ("deadbe…ef42").
function shortTx(tx) {
    var text = clean(String(tx || "")).trim()
    return text.length > 14 ? text.substr(0, 6) + "…" + text.substr(text.length - 4) : text
}

// ── LNS names for accounts on a request sheet ──
//
// An account is shown by its LNS name only when the names module's `reverse` gives one: the
// name the account published for itself, checked against that name's own record (so it can't
// be spoofed). Never with ".lez", never a name that fails the name grammar.

/// The name to show from a `reverse` answer (`{name, display}` or null), or "".
export function reverseShown(value) {
    var name = value && typeof value === "object" ? String(value.name || "") : ""
    name = name.replace(/\.lez$/i, "")
    return /^[a-z0-9-]{1,32}$/.test(name) ? name : ""
}

/// The names to show for accounts: `reverse` ({id: name or ""}, from reverseShown), and for the
/// wallet's own public accounts the name each holds (`mine`: [{name, owner, lapsed}], the chain
/// read that the account is the name's holder) when it has no reverse name: the main name if it
/// holds it, else the first by name. {id: name}, names that fail the grammar left out.
export function accountNameMap(reverse, mine, mainName) {
    var out = {}
    var ok = function(name) { return /^[a-z0-9-]{1,32}$/.test(String(name || "")) }
    ;(Array.isArray(mine) ? mine : []).forEach(function(entry) {
        if (!entry || entry.lapsed === true || !ok(entry.name) || !/^Public\//.test(String(entry.owner || "")))
            return
        var id = String(entry.owner).replace(/^Public\//, "")
        if (!out[id] || entry.name === mainName || (out[id] !== mainName && entry.name < out[id]))
            out[id] = entry.name
    })
    Object.keys(reverse || {}).forEach(function(id) {
        if (ok(reverse[id]))
            out[id] = reverse[id]
    })
    return out
}

/// The account IDs (base58, 32-44 characters) in `text`, without their Public/, each once. A
/// `Private/<id>` is left out: its name is never asked of the network, which would learn the
/// private account's ID (deep review B3).
export function accountIdsIn(text) {
    var out = []
    var re = /(Public\/|Private\/)?([1-9A-HJ-NP-Za-km-z]{32,44})/g
    var m
    while ((m = re.exec(String(text || ""))) !== null)
        if (m[1] !== "Private/" && out.indexOf(m[2]) < 0)
            out.push(m[2])
    return out
}

/// "jefdiesel · Bawxwq…9mu7" for an account (`Public/<id>`, `Private/<id>` or bare) whose name
/// is in `names` ({id: name}, names from reverseShown), else "".
export function namedAccount(account, names) {
    var id = String(account || "").replace(/^(Public|Private)\//, "")
    var name = names && Object.prototype.hasOwnProperty.call(names, id) ? String(names[id] || "") : ""
    return name !== "" ? name + " · " + keyShown(id) : ""
}

/// `text` with each full account ID that has a name in `names` written "name · Bawxwq…9mu7"
/// (its Public/ or Private/ dropped); every other ID as it was.
export function withAccountNames(text, names) {
    return String(text || "").replace(/(?:Public\/|Private\/)?([1-9A-HJ-NP-Za-km-z]{32,44})/g, function(whole, id) {
        var shown = namedAccount(id, names)
        return shown !== "" ? shown : whole
    })
}

// ── Why an app's call wasn't sent, in plain words ──

/// `problem` (the names CLI's or the wallet's own words, Names only) as the person reads it:
/// {plain, raw}. `raw` is the text as it came, for a folded Details ("" when `plain` is it).
/// A call the program refuses is refused by the wallet's own trial run (`names module send`
/// simulates before sending), so nothing was sent and no fee was paid; an account short of its
/// fee reserve is refused before sending too.
export function callProblemShown(problem) {
    var raw = String(problem || "").trim()
    var tail = " Nothing was sent; no fee was paid."
    if (LAST_SEND_PENDING.test(raw))
        return { plain: blockWaitNotice(raw, ""), raw: raw }
    if (SENT_NOT_LANDED.test(raw))
        return { plain: "It was sent and is waiting for the testnet to put it in a block. Check Activity before trying again.", raw: raw }
    if (/refused:\s*Program violated execution rules/i.test(raw))
        return { plain: "The program refused it when the wallet tried it first: usually the account doesn't hold enough LEZ for the amount and the fee." + tail, raw: raw }
    if (/Public\/[1-9A-HJ-NP-Za-km-z]{32,44} holds \d+;/.test(raw))
        return { plain: "The account doesn't hold enough LEZ for this and the fee held while it runs." + tail, raw: raw }
    if (/the chain's fees are too high right now/i.test(raw))
        return { plain: "The network's fees are above what this wallet pays for one call right now; try again later." + tail, raw: raw }
    var refused = /(?:^|:\s*)refused:\s*(.+)$/i.exec(raw)
    if (refused)
        return { plain: "The wallet's trial run of this call failed, so it wasn't sent." + tail, raw: raw }
    return { plain: raw === "" ? "It wasn't sent." : sentenceOf(raw), raw: "" }
}

// Requests other than `answeredId` still waiting in a fresh read of pending_requests, or -1 when
// the read failed (then the person stays in Names).
export function othersWaiting(fresh, answeredId) {
    if (!Array.isArray(fresh))
        return -1
    return fresh.filter(function(r) { return r && String(r.id) !== String(answeredId) }).length
}

// ── The Logos Blockchain (chain_* in the names module) ─────────────────

/// About how long `seconds` is, in words.
export function durationWords(seconds) {
    var s = Math.max(0, Math.round(Number(seconds) || 0))
    if (s < 90) return s + " s"
    if (s < 5400) return Math.round(s / 60) + " min"
    if (s < 172800) return (s / 3600).toFixed(1) + " h"
    return (s / 86400).toFixed(1) + " days"
}

/// A key or account ID cut down for a line of text: `66ecf4bc…a81b`. An account written
/// with its kind keeps it whole and cuts only the ID (`Public/CCVd76Tk…pKnk`), so the
/// prefix never eats what tells two accounts apart (account-page-address-line-useless).
export function keyShown(key) {
    var text = String(key || "")
    var account = /^(Public|Private)\/(.+)$/.exec(text)
    if (account)
        return account[1] + "/" + keyShown(account[2])
    return text.length > 16 ? text.substr(0, 8) + "…" + text.substr(text.length - 4) : text
}

/// Where a checked Logos Blockchain send goes: the key the plan showed (`plan.to`, the name read
/// once at Check), never the name again, which its holder could point elsewhere in between (deep
/// review A4). `typed` only when the plan has no key.
export function chainSendTo(plan, typed) {
    var key = plan && plan.to ? String(plan.to) : ""
    return /^[0-9a-f]{64}$/.test(key) ? key : String(typed || "")
}

/// Why `text` isn't something a Logos Blockchain send can go to (a 64-hex key, or a
/// name), or "" if it is one. Names are checked by the module; this catches typos.
/// A LEZ account says so (`opts.lezFrom === false`: Send's From offers no LEZ account).
export function chainToProblem(text, opts) {
    var lez = chainToLezProblem(text, !(opts && opts.lezFrom === false))
    if (lez !== "") return lez
    var to = String(text === null || text === undefined ? "" : text).trim().replace(/^0x/i, "")
    if (to === "") return "Enter a key or a name."
    if (/^[0-9a-fA-F]+$/.test(to) && to.length > 32)
        return to.length === 64 ? "" : "A Logos Blockchain key is 64 hex characters; that one has " + to.length + "."
    return /^@?[a-zA-Z0-9-]{1,32}(\.lez)?$/.test(to) ? "" : "Enter a key (64 hex characters) or a name."
}

/// The stake, as `chain_stake` gives it, in lines for the Stake part.
export function stakeLines(stake) {
    if (!stake) return []
    var keys = stake.keys || []
    var lines = []
    if (keys.length === 0)
        lines.push("Nothing staked yet: LOGOS on your node's keys join at an epoch boundary.")
    else if (keys.length === 1)
        lines.push(grouped(stake.staked) + " staked in " + stake.notes + (stake.notes === 1 ? " note" : " notes") + " on " + keyShown(keys[0]) + ".")
    else
        lines.push(grouped(stake.staked) + " staked in " + stake.notes + " notes on " + keys.length + " keys.")
    var epoch = "Epoch " + stake.epoch
    if (stake.next_epoch_in_s !== null && stake.next_epoch_in_s !== undefined)
        epoch += "; the next starts in about " + durationWords(stake.next_epoch_in_s)
    lines.push(epoch + ". New LOGOS join the stake at an epoch boundary, up to two epochs after they arrive.")
    return lines
}

/// The rewards line: what a claim would cash out, or that there's nothing.
export function rewardsLine(stake) {
    if (!stake || !stake.vouchers) return "Nothing to claim. Each block your node leads earns a reward to claim here."
    var line = grouped(stake.claimable) + " to claim from " + stake.vouchers + (stake.vouchers === 1 ? " block" : " blocks") + " your node led."
    // The node's claim cashes one voucher a time and pays its own fee from the leader funding key.
    if (stake.reward_per_voucher)
        line += " Each claim cashes one block's reward (" + grouped(stake.reward_per_voucher) + ") and pays its own fee, which can be more than that."
    return line
}

/// `1234567` (decimal text or a number) as `1,234,567`.
export function grouped(digits) {
    var text = String(digits === null || digits === undefined ? "" : digits)
    return /^\d+$/.test(text) ? text.replace(/\B(?=(\d{3})+(?!\d))/g, ",") : text
}

/// Two amounts in decimal text added, exactly (they pass what a JS number holds).
export function addDigits(a, b) {
    var x = String(a || "0").replace(/^0+(?=\d)/, ""), y = String(b || "0").replace(/^0+(?=\d)/, "")
    if (!/^\d+$/.test(x) || !/^\d+$/.test(y)) return null
    var out = "", carry = 0
    for (var i = x.length - 1, j = y.length - 1; i >= 0 || j >= 0 || carry; i--, j--) {
        var sum = (i >= 0 ? x.charCodeAt(i) - 48 : 0) + (j >= 0 ? y.charCodeAt(j) - 48 : 0) + carry
        out = String(sum % 10) + out
        carry = sum >= 10 ? 1 : 0
    }
    return out
}

/// Everything the wallet holds, one row per asset and account, for the Wallet
/// screen: `[{id, kind, title, where, balance, definition, fromPrivate,
/// stakable}]`. `kind` is `lez`, `token` or `chain`; `balance` decimal text, or
/// null while unknown. `cliBalance` is cli_balance's reply ({balance, public}),
/// `holdings` cli_token_holdings', `watched` the token IDs added by address,
/// `chainAccounts` chain_accounts' ([{key, balance}]) and `chainDown` whether the
/// node couldn't be read.
export function walletAssets(cliBalance, holdings, watched, tokenNames, chainAccounts, chainDown) {
    var rows = []
    if (cliBalance && typeof cliBalance === "object") {
        rows.push({ id: "lez-private", kind: "lez", title: "LEZ", where: "Private", balance: cliBalance.balance === undefined ? null : String(cliBalance.balance), definition: "", fromPrivate: true, stakable: false })
        if (cliBalance["public"])
            rows.push({ id: "lez-public", kind: "lez", title: "LEZ", where: "Public", balance: String(cliBalance["public"].balance), definition: "", fromPrivate: false, stakable: false })
    }
    var held = {}
    ;(holdings || []).forEach(function(h) {
        held[h.definition] = true
        var priv = h.account_kind === "private"
        rows.push({ id: "token-" + h.definition + "-" + (priv ? "private" : "public"), kind: "token", title: tokenShown(h.name), where: priv ? "Private" : "Public",
                    balance: String(h.balance), definition: h.definition, fromPrivate: priv, stakable: false })
    })
    ;(watched || []).forEach(function(definition) {
        if (held[definition]) return
        held[definition] = true
        var name = tokenNames && tokenNames[definition]
        rows.push({ id: "token-" + definition, kind: "token", title: name ? tokenShown(name) : keyShown(definition), where: "None yet",
                    balance: "0", definition: definition, fromPrivate: true, stakable: false })
    })
    if (chainAccounts || chainDown) {
        var total = chainAccounts ? (chainAccounts || []).reduce(function(sum, a) { return a.balance === null || sum === null ? sum : addDigits(sum, a.balance) }, "0") : null
        rows.push({ id: "chain", kind: "chain", title: "Logos Blockchain", where: chainDown ? "Node not running" : "On your node",
                    balance: chainDown ? null : total, definition: "", fromPrivate: false, stakable: true })
    }
    return rows
}

/// `a - b` for amounts in decimal text, exactly; null when b > a or either isn't digits.
export function subDigits(a, b) {
    var x = String(a || "0").replace(/^0+(?=\d)/, ""), y = String(b || "0").replace(/^0+(?=\d)/, "")
    if (!/^\d+$/.test(x) || !/^\d+$/.test(y) || !atLeast(x, y)) return null
    var out = "", borrow = 0
    for (var i = x.length - 1, j = y.length - 1; i >= 0; i--, j--) {
        var d = (x.charCodeAt(i) - 48) - (j >= 0 ? y.charCodeAt(j) - 48 : 0) - borrow
        borrow = d < 0 ? 1 : 0
        out = String(d < 0 ? d + 10 : d) + out
    }
    return out.replace(/^0+(?=\d)/, "")
}

/// The Wallet home: one group per chain (LEZ, tokens on LEZ, the Logos
/// Blockchain), each with its total and one row per address. `accounts` is
/// cli_accounts' list (every LEZ account) or null, then `cliBalance` gives the
/// two default ones; `stake` is chain_stake's reply or null. A row:
/// `{id, kind, title, sub, address, balance, fromPrivate, definition, key,
/// canSend, account}`; `canSend` is false for a LEZ account that isn't the
/// default of its kind (the CLI pays from the default).
export function walletGroups(cliBalance, accounts, holdings, watched, tokenNames, chainAccounts, chainDown, stake, namesByNpk, mainName, mainLabel) {
    // Accounts are named by registered names only: the account a name is paid into carries
    // it; the paying account is "Private account" unless a name is paid into it too.
    var groups = []
    var lez = []
    var named = 0
    if (Array.isArray(accounts) && accounts.length > 0) {
        accountsShown(accounts).forEach(function(a) {
            var priv = a.kind === "private"
            var label = String(a.label === null || a.label === undefined ? "" : a.label).trim()
            // The names this account receives for: their profiles publish its npk.
            var names = priv && a.npk && namesByNpk && namesByNpk[String(a.npk).toLowerCase()] ? namesByNpk[String(a.npk).toLowerCase()] : []
            named += names.length
            // Only a registered name names an account (the one its payments arrive at).
            var title = names.length > 0 ? names.join(", ") : (priv ? "Private account" : "Public account")
            var sub = (priv ? "Private" : "Public")
                + (names.length > 0 ? " · receives payments to " + names.join(", ") : "")
                + (a["default"] ? (priv ? " · pays and registers" : " · your main public account") : names.length > 0 ? "" : " · " + keyShown(a.account.replace(/^(Public|Private)\//, "")))
            lez.push({ id: "lez-" + a.account, kind: "lez", title: title, sub: sub, name: names.length > 0 ? names[0] : "",
                       address: a.account, balance: a.balance === null || a.balance === undefined ? null : String(a.balance), fromPrivate: priv, definition: "", key: "",
                       canSend: !!a["default"], account: a.account })
        })
    } else if (cliBalance && typeof cliBalance === "object") {
        // No default private account (account null): only the public one is shown.
        if (cliBalance.account)
            lez.push({ id: "lez-private", kind: "lez", title: "Private account", name: "", sub: "Private · pays and registers", address: "Private/" + cliBalance.account,
                       balance: cliBalance.balance === undefined || cliBalance.balance === null ? null : String(cliBalance.balance), fromPrivate: true, definition: "", key: "", canSend: true, account: "" })
        if (cliBalance["public"])
            lez.push({ id: "lez-public", kind: "lez", title: "Public account", sub: "Public · your main public account", address: "Public/" + cliBalance["public"].account,
                       balance: String(cliBalance["public"].balance), fromPrivate: false, definition: "", key: "", canSend: true, account: "" })
    }
    if (lez.length > 0) {
        var lezTotal = lez.reduce(function(sum, r) { return sum === null || r.balance === null ? sum : addDigits(sum, r.balance) }, "0")
        groups.push({ id: "lez", title: "LEZ", letter: "L", total: lezTotal, tone: "plain", rows: lez,
                      note: (lez.length === 1 ? "1 account" : lez.length + " accounts") + (named === 0 ? "" : named === 1 ? " · 1 name" : " · " + named + " names") })
    }

    var tokens = walletAssets(null, holdings, watched, tokenNames, null, false).map(function(r) {
        return { id: r.id, kind: "token", title: r.title, sub: r.where + " · token on LEZ", address: r.definition, balance: r.balance, fromPrivate: r.fromPrivate,
                 definition: r.definition, key: "", canSend: r.balance !== "0", account: "" }
    })
    if (tokens.length > 0)
        groups.push({ id: "tokens", title: "Tokens on LEZ", letter: "T", total: null, note: tokens.length === 1 ? "1 token" : tokens.length + " tokens", tone: "plain", rows: tokens })

    if (chainAccounts || chainDown) {
        var keys = (chainAccounts || []).map(function(a) {
            return { id: "chain-" + a.key, kind: "chain", title: chainKeyTitle(a), sub: chainKeySub(a), address: a.key,
                     balance: a.balance === null || a.balance === undefined ? null : String(a.balance), fromPrivate: false, definition: "", key: a.key, canSend: a.ready !== false,
                     later: a.ready === false, account: "" }
        })
        var later = keys.filter(function(r) { return !r.canSend }).length
        var total = chainAccounts ? keys.reduce(function(sum, r) { return sum === null || r.balance === null ? sum : addDigits(sum, r.balance) }, "0") : null
        var waiting = stake && total !== null ? subDigits(total, stake.staked) : null
        var note = chainDown ? "Node not running" : (keys.length === 1 ? "1 key on your node" : keys.length + " keys on your node")
            + (later === 0 ? "" : " · " + later + " from its next start")
            + (stake === null || stake === undefined || total === null ? "" : waiting === "0" ? " · all staked" : waiting !== null ? " · " + grouped(waiting) + " not counted yet" : " · " + grouped(stake.staked) + " staked")
        groups.push({ id: "chain", title: "Logos Blockchain", letter: "B", total: total, note: note, tone: chainDown ? "alarm" : stake ? "stake" : "plain", rows: keys })
    }
    return groups
}

/// A Logos Blockchain account's title: its label, else what it is.
/// `a` is a chain_accounts row ({key, balance, label?, title?, ready?}).
export function chainKeyTitle(a) {
    var label = String(a && a.label ? a.label : "").trim()
    return label !== "" ? label : a && a.title ? "Account" : "Node key"
}

/// A Logos Blockchain account's second line: the key, and when the node uses it.
export function chainKeySub(a) {
    return "Public · " + keyShown(a.key) + (a.ready === false ? " · your node uses it from its next start" : "")
}

/// Why an account the node takes at its next start offers no address, Receive or Bridge yet.
export function chainLaterNote() {
    return "Your node uses this account from its next start: stop and start it in Basecamp's Blockchain app. "
        + "Until then it can't send, and don't have anything sent to it: what reaches it before your node uses it isn't seen. "
        + "Its address, Receive and Bridge show here once your node uses it."
}

/// The chain_accounts rows the node uses now (not one it takes at its next start), or
/// null while they haven't been read.
export function chainUsable(chainAccounts) {
    return chainAccounts ? chainAccounts.filter(function(a) { return a.ready !== false }) : null
}

/// The Staking table: what the node holds, what is staked, what isn't counted yet.
export function stakeTable(stake, chainAccounts) {
    if (!stake) return null
    var held = (chainAccounts || []).reduce(function(sum, a) { return sum === null || a.balance === null ? sum : addDigits(sum, a.balance) }, "0")
    var waiting = held === null ? null : subDigits(held, stake.staked)
    return { held: held, staked: String(stake.staked), waiting: waiting === null ? "0" : waiting, claimable: String(stake.claimable || "0"), vouchers: stake.vouchers || 0 }
}

// ── The Wallet's history (activity in the module) ─────────────────────

/// An account, key or name in an activity line: short.
function whoShown(text) {
    var t = String(text || "")
    var m = /^(Public|Private)\/(.+)$/.exec(t)
    if (m)
        return m[1] + " " + keyShown(m[2])
    return /^[0-9a-f]{64}$/.test(t) ? "key " + keyShown(t) : t
}

/// How long ago `at` (ms) was, from `now` (ms).
export function agoShown(at, now) {
    // The module keeps seconds; milliseconds are taken too.
    var when = Number(at) < 1e12 ? Number(at) * 1000 : Number(at)
    var s = Math.max(0, Math.round((Number(now) - when) / 1000))
    if (s < 60) return "just now"
    if (s < 3600) return Math.round(s / 60) + " min ago"
    if (s < 86400) return Math.round(s / 3600) + " h ago"
    return Math.round(s / 86400) + " d ago"
}

/// Whether a LEZ entry is proven on this computer: a move to private and a claim always
/// are; anything else when it is marked private or paid from a private account.
function proven(e) {
    if (e.chain !== "lez") return false
    if (e.kind === "shield" || e.kind === "receive" || e.kind === "app_private_call") return true
    return e["private"] === true || /^Private\//.test(String(e.from || ""))
}

/// How long a bridge takes to reach LEZ once it is in a block.
var BRIDGE_ARRIVES_MS = 12 * 3600 * 1000

/// One history entry in words: {title, sub, amount, sign, state, tone}. `sign` is "-" for
/// what left, "+" for what came in, "" for a move between your own accounts; `tone` is
/// "good", "warn", "bad" or "plain" for the state. `account`, when given, is the account
/// whose page shows the entry: the direction and amount are then that account's own
/// (incoming-payment-shown-as-outgoing-on-receiving-accounts-page,
/// claim-entry-not-on-credited-accounts-page-and-shown-as-credit-on-payer).
/// How long a Logos Blockchain block takes to be final, in hours, as the node says (`chain_status`:
/// slot − lib_slot, 1 s slots); 12 until the node has answered. Set by the app (`setFinality`).
export var FINALITY_HOURS = 12
/// From `chain_status` ({slot, lib_slot}): the hours a block takes to be final, at least 1; the
/// last known value when the status has no slots.
export function setFinality(status) {
    var slot = Number(status && status.slot), lib = Number(status && status.lib_slot)
    if (isFinite(slot) && isFinite(lib) && slot >= lib && lib > 0)
        FINALITY_HOURS = Math.max(1, Math.round((slot - lib) / 3600))
    return FINALITY_HOURS
}

/// The full transaction hash an Activity row opens to (its `tx`, or a bridge's `hash`; 0.21.1), or ""
/// for a row with none (it doesn't open).
export function activityTx(entry) {
    var e = entry || {}
    var text = String(e.tx || e.hash || "").trim()
    return /^(0x)?[0-9A-Za-z]{8,128}$/.test(text) ? text : ""
}

export function activityLine(entry, now, account, labelOf, asItWas, finalityHours, known) {
    var e = entry || {}
    var page = String(account || "")
    var kind = String(e.kind || "")
    var hours = Number(finalityHours) > 0 && isFinite(Number(finalityHours)) ? Math.max(1, Math.round(Number(finalityHours))) : FINALITY_HOURS
    if (page !== "") {
        var own = accountSide(e, kind, page)
        if (own)
            return lezNamed(own(activityLine(e, now, "", undefined, true, finalityHours)), e)
    }
    var amount = e.amount ? grouped(e.amount) : ""
    var title = "", sub = "", sign = "-"
    var payFromText = function(entry) {
        return (entry["private"] ? "on LEZ, from your private account" : "on LEZ, from your public account")
            + (!entry["private"] && /^Public\//.test(String(entry.from || "")) ? " " + keyShown(String(entry.from).replace(/^Public\//, "")) : "")
    }
    switch (kind) {
    case "send": title = "Sent on the Logos Blockchain"; sub = "to " + (e.name ? e.name : whoShown(e.to)); break
    case "inscribe": title = "Inscribed a testimonial"; sub = "on the Logos Blockchain, from " + whoShown(e.from); sign = ""; break
    case "split": title = "Made a note of exactly " + amount; sub = "on " + whoShown(e.from) + (e.fee ? " · fee " + grouped(e.fee) : ""); sign = ""; break
    case "bridge": title = "Bridge to LEZ"; sub = "from " + whoShown(e.from) + " into " + whoShown(e.to); break
    case "pay": title = "Paid " + (e.name || "a name"); sub = payFromText(e); break
    case "app_call": title = (e.state === "failed" ? "Couldn't send for " : "Sent for ") + (e.app ? (typeof labelOf === "function" ? labelOf(e.app) : clean(e.app)) : "an app")
        // The wallet's own set-up of an account to receive a token (Names 0.21.2, Add a token).
        if (e.app === "names_ui" && e.token_setup)
            title = (e.state === "failed" ? "Couldn't set up to receive " : "Set up to receive ") + clean(e.token_name || ("token " + idShort(e.token_setup)))
        sub = e.state === "failed" ? bridgeText(callProblemShown(e.problem).plain, 240) : "on LEZ, signed by " + whoShown(e.from) + (e.tx ? " · " + idShort(clean(e.tx)) : "")
        // What its trial run moved for the signer, in each token's own units (round 8 C9).
        if (e.state !== "failed" && activityTokenMoves(e.tokens, known) !== "")
            sub = activityTokenMoves(e.tokens, known) + " · " + sub
        sign = ""
        // Its network fee, in LEZ: the amount paid once known, else the trial run's figure (0.21.7:
        // round 3 found app-call rows with no amount at all).
        var callFee = e.fee && typeof e.fee === "object" ? e.fee : { paid: e.fee }
        if (e.state !== "failed" && callFee.paid !== null && callFee.paid !== undefined && /^\d+$/.test(String(callFee.paid))) {
            amount = grouped(String(callFee.paid)); sign = "-"
        } else if (e.state !== "failed" && callFee.about && /^\d+$/.test(String(callFee.about)))
            sub += " · fee about " + grouped(String(callFee.about))
        break
    case "app_private_call": title = (e.state === "failed" ? "Couldn't send privately for " : "Private call for ") + (e.app ? (typeof labelOf === "function" ? labelOf(e.app) : clean(e.app)) : "an app")
        sub = e.state === "failed"
            ? bridgeText(callProblemShown(e.problem).plain, 240)
            : "on LEZ"
                + (e.to ? ", for " + whoShown(e.to) : "")
                + (e.from && e.from !== e.to ? ", fee paid by " + whoShown(e.from) : e.from ? ", signed by " + whoShown(e.from) : "")
                + (e.tx ? " · " + idShort(clean(e.tx)) : "")
        sign = ""; break
    case "app_calls":
        title = (e.state === "failed" ? "Batch stopped for " : "Program batch for ") + (e.app ? (typeof labelOf === "function" ? labelOf(e.app) : clean(e.app)) : "an app")
        sub = (e.count ? String(e.count) + (Number(e.count) === 1 ? " transaction" : " transactions") : "on LEZ") + (e.from ? " · paid by " + whoShown(e.from) : "")
        sign = ""; break
    case "set_text":
        title = "Updated " + clean(e.name || "a name")
        sub = (e.action === "register_and_set" ? "registered and set " : "set ") + clean(e.key || "record") + (e.app ? " · for " + (typeof labelOf === "function" ? labelOf(e.app) : clean(e.app)) : "")
        sign = ""; break
    case "resign": title = "Signed again for " + (e.app ? (typeof labelOf === "function" ? labelOf(e.app) : clean(e.app)) : "an app"); sub = "on LEZ 0.4, without asking: only the payer's nonce had moved (payer nonce " + clean(e.payer_nonce) + ", re-sign " + clean(e.resigns) + " of 3)"; sign = ""; break
    // Which of your accounts, shortened (0.21.8: with three public accounts, "your public account" didn't say).
    case "pay_account": title = "Paid " + whoShown(e.to); sub = payFromText(e); break
    case "shield": title = "Moved to private"; sub = "on LEZ, from your public account"; sign = ""; break
    case "receive": title = e.claimed === false ? "Nothing claimed" : landedIn(e) ? "Claimed waiting payments" : "Claim of waiting payments"; sub = e.claimed === false ? "on LEZ, what waits is worth less than claiming it costs" : "on LEZ, into your private accounts"; sign = "+"
        if (e.claimed !== false && e.left && typeof e.left === "object" && Object.keys(e.left).length > 0)
            sub += " · some still wait"
        break
    case "token_send": title = "Sent a token"; sub = e.not_sent ? "not sent: a step before the transfer didn't finish" : "to " + whoShown(e.to)
        // A profile token in whole units and its symbol (Names 0.22): "1.5 TKNA".
        if (/^[0-9]+$/.test(String(e.amount || "")) && e.token && (Array.isArray(known) ? known : []).some(function(t) { return t && t.definition === String(e.token).replace(/^.*:/, "") }))
            amount = tokenAmountShown(known, String(e.token).replace(/^.*:/, ""), String(e.amount), "")
        break
    case "swap": title = "Swapped " + clean(String(e.amount || "tokens")); sub = "on LEZ" + (e.least ? ", for at least " + clean(String(e.least)) : ""); sign = ""; amount = ""; break
    case "transfer": title = "Gave " + (e.name || "a name") + " away"; sub = "to " + whoShown(e.to); sign = ""; break
    case "transfer_via_nft": title = "Transferred " + (e.name || "a name") + " via NFT"; sub = "to " + whoShown(e.to); sign = ""; break
    case "renew": title = "Renewed " + (e.name || "a name"); sub = "on LEZ" + (e.term ? " (" + termLabel(e.term) + ")" : ""); break
    case "list": title = "Listed " + (e.name || "a name") + " for sale"; sub = "on LEZ"; sign = ""; break
    case "cancel": title = "Cancelled listing for " + (e.name || "a name"); sub = "on LEZ"; sign = ""; break
    case "buy": title = "Bought " + (e.name || "a name"); sub = "on LEZ"; break
    case "subname_create": title = "Created subname " + (e.name || ""); sub = "on LEZ"; sign = ""; break
    case "subname_revoke": title = "Revoked subname " + (e.name || ""); sub = "on LEZ"; sign = ""; break
    case "subname_sale": title = "Updated subname sales for " + (e.name || "a name"); sub = "on LEZ"; sign = ""; break
    case "subname_buy": title = "Bought subname " + (e.name || ""); sub = "on LEZ"; break
    case "set_discover": title = "Updated site listing for " + (e.name || "a name"); sub = "on LEZ"; sign = ""; break
    case "receive_privately": title = "Private payments to " + (e.name || "a name"); sub = "on LEZ, new receiving keys"; sign = ""; break
    case "deed_claim": title = "Claimed the NFT of " + (e.name || "a name"); sub = "on LEZ 0.4, its LNS name card"; sign = ""; break
    case "handover": title = "Asked to move " + (e.name || "a name") + " to the LEZ testnet"; sub = "pointed the old name at " + whoShown(e.to); sign = ""; break
    // Names did this by itself: the name had no account to be paid at (handed to this wallet,
    // or registered before Names wrote it), so its profile now points at its holder.
    case "address_repair": title = (e.name || "A name") + " now points at your account"; sub = "on LEZ, done by Names: people can pay and message it" + (e.from ? ", from " + whoShown(e.from) : ""); sign = ""; break
    // A name's profile, one entry, or its page saved (0.21.6): only the fee leaves the payer.
    case "name_profile":
    case "name_text":
    case "name_page":
        // The "pay" entry is the account people pay the name at, written when it is made main (0.21.7).
        var payEntry = kind === "name_text" && e.key === "pay"
        var msgEntry = kind === "name_text" && e.key === "msg"
        title = payEntry ? "Recorded where to pay " + (e.name || "a name")
            : msgEntry ? "Turned on messages for " + (e.name || "a name")
            : (kind === "name_profile" ? "Saved the profile of " : kind === "name_page" ? "Published the page of " : "Saved an entry on ") + (e.name || "a name")
        sub = "on LEZ" + (payEntry ? ", so people can pay it by name" : msgEntry ? ", so people can message it by name" : kind === "name_text" && e.key ? ", " + clean(e.key) : "") + (e.from ? " · from " + whoShown(e.from) : "")
        var saveFee = e.fee && typeof e.fee === "object" ? e.fee.paid : e.fee
        amount = saveFee ? grouped(saveFee) : ""
        sign = saveFee ? "-" : ""
        break
    case "name_commit":
        // Included but reverted (0.21.12): its fee was charged, nothing else applied.
        if (e.state === "failed") {
            title = "Step 1 for " + (e.name || "a name") + " reverted on chain"
            sub = "Its network fee was charged and nothing else applied; register it again" + (e.from ? " · from " + whoShown(e.from) : "")
            amount = ""
            sign = ""
            break
        }
        title = (e.state === "sending" && e.replaced === true ? "Checking step 1 again for " : "Committed ") + (e.name || "a name")
        sub = "on LEZ, step 1 of 2" + (e.from ? " · from " + whoShown(e.from) : "") + (e.note ? " · " + String(e.note) : "")
        var commitFee = e.fee && typeof e.fee === "object" ? e.fee.paid : e.fee
        amount = commitFee ? grouped(commitFee) : ""
        sign = commitFee ? "-" : ""
        break
    case "name_reveal":
        // The network not answering is not a refusal: that try is told as such, and step 2 is asked
        // again by itself (0.21.10: "Reveal refused" stood above the name's "Registered" row).
        if (e.state === "failed" && revealRetrySoon(e.problem)) {
            title = "Step 2 for " + (e.name || "a name") + ": no answer from the network"
            sub = "If it got through, the name shows as Registered; if not, step 2 is asked again by itself while Names is open"
            amount = ""
            sign = ""
        } else if (e.state === "failed") {
            title = "Reveal refused for " + (e.name || "a name")
            sub = (e.problem ? bridgeText(callProblemShown(e.problem).plain, 200) + " · " : "") + (e.charge === "fee" ? "Registration fee not taken; only the commitment fee was spent" : "Deposit not taken; only the commitment fee was spent")
            amount = ""
            sign = ""
        } else if (e.state === "expired") {
            title = "Registration expired for " + (e.name || "a name")
            var why = e.problem ? String(e.problem).trim() : ""
            if (why !== "")
                why = why.charAt(0).toUpperCase() + why.slice(1).replace(/\.$/, "") + "."
            sub = (why !== "" ? why + " · " : "") + (e.charge === "fee" ? "Registration fee not taken; only the commitment fee was spent" : "Deposit not taken; only the commitment fee was spent")
            amount = ""
            sign = ""
        } else {
            title = "Registered " + (e.name || "a name")
            sub = "on LEZ, " + (e.charge === "fee" ? "registration fee" : "deposit held") + (e.from ? " · from " + whoShown(e.from) : "")
            sign = amount ? "-" : ""
        }
        break
    case "name_release":
        title = "Released " + (e.name || "a name")
        sub = "on LEZ, " + (amount ? "deposit refunded" : "released") + (e.to ? " into " + whoShown(e.to) : "")
        sign = "+"
        break
    case "arrived":
        // Seen on the first read after Names was opened, against the balance last seen before it
        // was closed (0.21.6): told as such, with the window, never as money that came just now.
        title = e.while_closed ? "Arrived while Names was closed" : "Arrived"
        sub = "in " + whoShown(e.to) + (e.chain === "logos" ? " on the Logos Blockchain" : e.chain === "lez-0.4" ? " on the LEZ testnet" : " on LEZ")
        if (e.while_closed && e.since)
            sub += " · between " + whenShown(e.since) + " and " + whenShown(e.at)
        // On the bridge test network a token's rise is told in its own units.
        if (e.chain === "lez-0.4" && e.token) {
            var units = e.amount ? e.amount : e.at_least
            amount = units ? decimalShown(units, e.decimals) + " " + String(e.symbol || "") : ""
            if (!e.amount && e.at_least) { sub += " · at least " + amount; amount = "" }
        } else if (!e.amount && e.at_least)
            sub += " · at least " + grouped(e.at_least)
        sign = "+"; break
    default: title = kind; sub = ""
    }
    var stateText = "", tone = "plain"
    switch (String(e.state || "")) {
    // Only a private change is proven; a public one on LEZ is only sent (activity-public-send-says-proving).
    case "sending":
        stateText = kind === "bridge" && e.hash
            ? "On its way — LEZ credits it once the Logos block is final (about " + hours + " h)"
            : proven(e) ? "Proving…" : "Sending…"
        tone = "warn"; break
    case "in_block":
        // Past its window a bridge is overdue, not still "about 12 h" away (activity-bridge-row-wording).
        var sent = Number(e.at) < 1e12 ? Number(e.at) * 1000 : Number(e.at)
        stateText = kind !== "bridge" ? "In a block"
            : e.followed === false ? "In a block · its arrival on LEZ can't be followed here"
            : Number(now) - sent > Math.max(BRIDGE_ARRIVES_MS, hours * 5400000) ? "In a block · should have arrived by now; check the balance"
            : "On its way — LEZ credits it once the Logos block is final (about " + hours + " h)"
        tone = kind === "bridge" ? "warn" : "good"; break
    // Several bridges matched by one credit can't be told from one payment of their total
    // (single-bridge-false-arrival-on-foreign-credit-at-least-amount): said so.
    // A bridge arrives when LEZ mints its own deposit; `maybe` is kept by entries an older
    // version matched by amount.
    case "arrived": stateText = kind !== "bridge" ? "" : e.maybe === true ? "A credit of the same total as your bridges reached LEZ" : e.late === true ? "Arrived on LEZ, late" : "Arrived on LEZ"; tone = "good"; break
    // A bridge LEZ hasn't credited within 2 days; it is still followed, and arrives if LEZ credits it.
    // A name registration commitment whose 24-hour reveal window passed.
    case "expired":
        stateText = kind === "name_reveal" ? "Expired"
            : e.followed === false ? "Not seen on LEZ after 2 days · check the balance" : "Not credited on LEZ after 2 days · still followed; check the balance"
        tone = "warn"; break
    case "done": stateText = "Done"; tone = "good"; break
    // A reveal try the network didn't answer is no refusal: plain, not red (0.21.12: five red
    // "Refused" rows stood above the name's "Registered").
    case "failed":
        if (kind === "name_reveal" && revealRetrySoon(e.problem)) { stateText = "No answer · tried again"; tone = "warn" }
        else { stateText = kind === "name_reveal" ? "Refused" : "Didn't go through"; tone = "bad" }
        break
    // Some of its steps landed and the rest stopped (partial-claim-job-and-pages-say-nothing-true).
    case "partial": stateText = "Partly done · see what's left"; tone = "warn"; break
    // The module restarted while it ran, or its record is gone: it may have gone through.
    case "unknown": stateText = "Outcome unknown · check the balance"; tone = "warn"; break
    }
    // A LEZ job's fee is {about, at_most, paid}; a Logos Blockchain send's is the paid fee itself.
    var fee = e.fee && typeof e.fee === "object" ? e.fee.paid : e.fee
    if (fee && kind !== "split" && kind !== "name_commit" && !/^name_(profile|text|page)$/.test(kind) && e.state !== "sending")
        sub += " · fee " + grouped(fee)
    // Money came in only once it landed; a failed or unknown change moved nothing known.
    if ((sign === "+" && !landedIn(e)) || e.state === "failed" || e.state === "unknown")
        sign = ""
    // What this wallet sent shows what left the balance on the right, as a minus: the fee plus
    // any amount or deposit sent (activity-spend-in-amount-column), once the
    // change landed; nothing is shown while it is still sending, failed, expired or unknown,
    // and never added to token quantities (`token_send`).
    // An account's own page tells its side itself (accountSide), from the line as it was.
    var paidOut = asItWas !== true && /^[0-9]+$/.test(String(fee || "")) && e.state !== "sending" && e.state !== "unknown" && e.state !== "failed" && e.state !== "expired"
        && sign !== "+" && kind !== "token_send" && kind !== "swap" && kind !== "receive" && kind !== "arrived" && kind !== "name_release"
    if (paidOut) {
        var sentOut = sign === "-" && /^[0-9]+$/.test(String(e.amount || "")) ? String(e.amount) : "0"
        amount = grouped(addDigits(sentOut, String(fee)))
        sign = "-"
    }
    // Which zone, once there is more than one to tell apart (the module gives `zone_name`
    // then; null for a zone removed since).
    if (typeof e.zone_name === "string" && e.zone_name !== "")
        sub += (sub ? " · " : "") + "zone " + e.zone_name
    else if (e.zone_name === null && e.zone)
        sub += (sub ? " · " : "") + "a zone removed since"
    // The bridge test network's rows are new UI: told in ink, never in green (`quiet`).
    var quiet = e.chain === "lez-0.4"
    if (quiet && tone === "good") tone = "plain"
    var line = { title: title, sub: sub, amount: amount, sign: amount === "" ? "" : sign, state: stateText, tone: tone, ago: agoShown(e.at, now) }
    if (quiet) line.quiet = true
    return lezNamed(line, e)
}

/// `line` of entry `e` with its LEZ named: a home-zone entry is on LEZ 0.3, the public Logos
/// testnet. Another zone names itself (`zone …`), and the bridge test network's entries
/// already say LEZ 0.4. Saying it twice changes nothing.
function lezNamed(line, e) {
    // An entry made while the names network was LEZ 0.4 carries that network's home id.
    // "lez-0.4.1": the official testnet's home (0.19.5, #11).
    var on04 = e.zone === "bridge-0.4" || e.zone === "lez-0.4.1"
    var net = on04 ? "LEZ 0.4" : "LEZ 0.3"
    if (!(e.chain === "lez" || e.kind === "bridge") || (e.zone && !on04))
        return line
    var named = function(text) { return String(text).replace(/\b(on|to) LEZ\b(?! 0\.)/g, "$1 " + net) }
    line.title = named(line.title)
    line.sub = named(line.sub)
    line.state = named(line.state)
    return line
}

/// Whether entry `e`'s money landed: a change done, a bridge arrived on LEZ, a Logos
/// Blockchain send in a block, an arrival. Only then is it received.
function landedIn(e) {
    var state = String(e.state || "")
    switch (String(e.kind || "")) {
    case "arrived": return true
    case "bridge": return state === "arrived"
    case "send": return state === "in_block" || state === "done"
    // A claim that stopped partway credited the accounts in its `received`: those landed.
    case "receive": return state === "done" || state === "partial"
    }
    return state === "done"
}

/// How `page` (an account or key) sees entry `e` when that differs from the wallet's view:
/// a function that turns the wallet's line into the page's, or null.
function accountSide(e, kind, page) {
    var received = e.received && typeof e.received === "object" ? e.received : {}
    var fee = e.fee && typeof e.fee === "object" ? e.fee.paid : e.fee
    var left = e.left && typeof e.left === "object" ? e.left : {}
    if (kind === "receive" && left[page] && !received[page])
        // A credit to this account the claim left for later: it still waits, nothing moved.
        return function(line) {
            line.title = "Still waiting to be claimed"
            line.sub = "on LEZ, not claimed yet: claim it with Receive"
            line.amount = grouped(left[page])
            line.sign = ""
            return line
        }
    // Sending, failed or unknown, money into the page isn't called received and carries
    // no "+"; its state says what happened (payee-page-failed-or-pending-payment-reads-received-plus).
    var landed = landedIn(e)
    if (kind === "receive" && e.claimed !== false) {
        var credit = received[page]
        if (credit)
            // Credited here: this account's own amount; the fee is told only where it was paid.
            return function(line) {
                line.amount = grouped(credit)
                line.sign = landed ? "+" : ""
                if (!landed)
                    line.title = "Claim of waiting payments"
                if (e.from !== page && fee)
                    line.sub = line.sub.replace(" · fee " + grouped(fee), "")
                return line
            }
        if (e.from === page)
            // The payer only paid the claim's fee.
            return function(line) {
                line.title = "Paid the fee to claim waiting payments"
                line.sub = "on LEZ, into your other private accounts"
                line.amount = fee ? grouped(fee) : ""
                line.sign = fee ? "-" : ""
                return line
            }
        return null
    }
    if (kind === "app_private_call" && e.to === page && e.from !== page)
        // Receiving private account's page: the fee was paid by another account.
        return function(line) {
            if (fee)
                line.sub = line.sub.replace(" · fee " + grouped(fee), "")
            line.amount = ""
            line.sign = ""
            return line
        }
    var incoming = kind === "pay_account" || kind === "token_send" || kind === "bridge" || kind === "send"
    if (incoming && e.to === page && e.from !== page)
        // Money into this account: received, and its fee was the payer's.
        return function(line) {
            var from = e.from ? " from " + whoShown(e.from) : ""
            if (kind === "pay_account")
                line.title = (landed ? "Received" : "Payment") + from
            else if (kind === "token_send")
                line.title = (landed ? "Received a token" : "Token payment") + from
            else if (kind === "send")
                line.title = landed ? "Received on the Logos Blockchain" : "Payment on the Logos Blockchain"
            if (kind === "pay_account" || kind === "token_send")
                line.sub = "on LEZ"
            else if (fee)
                line.sub = line.sub.replace(" · fee " + grouped(fee), "")
            line.amount = e.amount ? grouped(e.amount) : ""
            line.sign = line.amount === "" || !landed ? "" : "+"
            return line
        }
    return null
}

/// What happened to a registration whose step 1 the chain refused (`refused`: {fee, block,
/// replaced}), and what it cost.
export function registerRefusedLine(item) {
    var r = item && item.refused ? item.refused : {}
    var fee = /^[0-9]+$/.test(String(r.fee || "")) ? "Its network fee of " + grouped(String(r.fee)) + " LEZ was charged" : "Its network fee was charged"
    return (r.replaced === true
        ? "Step 1 of 2 was on the chain, but the network replaced that block and didn't take the step the second time. "
        : "The chain refused step 1 of 2. ") + fee + "; nothing else was. Register it again."
}

/// What is said of a registration that is no longer under way: `dropped` ({name, free}) from the
/// module's `mine`, or nothing known.
export function registerDroppedLine(name, dropped) {
    var d = Array.isArray(dropped) ? dropped.find(function(e) { return e && e.name === name }) : null
    if (!d)
        return name + ": its registration ended without finishing. Register it again."
    return name + ": step 1 of 2 never got onto the chain" + (d.free === true ? ", so nothing was charged" : "") + ". Register it again."
}

/// Whether a registration can only be made again (step 1 didn't take): pressed once, with the
/// account and term it had.
export function registerCanRepeat(item) {
    return !!item && !!item.owner && item.landed === false && item.may_land === false && (!!item.refused || item.gone === true)
}

/// One line on a name in My names while its two-step registration is under way,
/// and the result after the reveal lands or fails.
/// `behind`: the module holds step 2 back because the network's server is behind.
export function registerProgressLine(item, clock, result, now, behind) {
    if (result && typeof result === "object" && result.text)
        return String(result.text)
    if (!item || typeof item !== "object")
        return ""
    if (item.refused)
        return registerRefusedLine(item)
    if (item.gone === true)
        return item.may_land === false
            ? "Step 1 of 2 was on the chain, but the network replaced that block and it hasn't come back. Register it again."
            : "Step 1 of 2 was on the chain, but the network replaced that block. Names is watching for it to come back; nothing to do yet."
    if (item.landed === false) {
        if (item.may_land === false)
            return "Step 1 of 2 didn't land on the chain. Register it again."
        return "Step 1 of 2 sent; waiting for it to show on the chain. Keep Names open."
    }
    if (behind)
        return "Step 1 of 2 sent. The network's server is behind. Step 2 goes out as soon as it catches up. Keep Names open."
    // More than a minute past its time: step 2 is still being tried, so don't leave a stale time up.
    if (item.ready_at && typeof now === "number" && now > Number(item.ready_at) + 60000)
        return "Step 1 of 2 sent. Step 2 goes out by itself: it waits for the network's next block, or for the wallet to finish something else. Keep Names open."
    var at = item.ready_at ? (typeof clock === "function" ? String(clock(Number(item.ready_at))) : "") : ""
    return at !== "" ? "Step 1 of 2 sent. Finishing at " + at + ". Keep Names open." : "Step 1 of 2 sent. Finishing soon. Keep Names open."
}

/// Plain note shown beside a never-used public account's address when receiving on it.
export const FIRST_RECEIVE_KEY_NOTE = "This public account hasn't been used on the chain yet. A first payment needs its initial key (66 characters starting 00)."

/// Whether the chain has `account`, from the Assets read's rows: true, false, or null when it
/// isn't read yet or isn't listed.
export function accountFound(rows, account) {
    var raw = String(account || "").trim()
    if (raw === "" || !Array.isArray(rows))
        return null
    var bare = raw.replace(/^Public\//, "")
    for (var i = 0; i < rows.length; i++) {
        var row = rows[i]
        if (!row)
            continue
        var rowBare = String(row.account || "").trim().replace(/^Public\//, "")
        if (rowBare === bare) {
            if (row.unread === true)
                return null
            if (row.found === true)
                return true
            if (row.found === false)
                return false
            return null
        }
    }
    return null
}

/// The receiving key (`public_key`) of `account` when it is a never-used public account in
/// `cliAccounts`, or "" otherwise.
export function publicReceivingKey(cliAccounts, account, balance, found) {
    var raw = String(account || "").trim()
    if (raw === "" || raw.indexOf("Private/") === 0)
        return ""
    var full = raw.indexOf("Public/") === 0 ? raw : "Public/" + raw
    var list = Array.isArray(cliAccounts) ? cliAccounts : []
    var row = null
    for (var i = 0; i < list.length; i++) {
        if (list[i] && list[i].account === full && list[i].kind !== "private") {
            row = list[i]
            break
        }
    }
    if (!row || !row.public_key)
        return ""
    var bal = balance !== undefined && balance !== null ? String(balance) : (row.balance !== undefined && row.balance !== null ? String(row.balance) : "")
    var neverUsed = found === false || (found === undefined && (bal === "0" || bal === ""))
    return neverUsed ? String(row.public_key) : ""
}

/// Exact decimal subtraction `a - b` for non-negative integer strings (no big-integer type in QML).
/// Unlike `subDigits` (null when b > a), returns `"0"` when `a <= b` or either input is not decimal digits.
export function subDigitsOrZero(a, b) {
    var x = String(a || "").replace(/^0+(?=\d)/, "")
    var y = String(b || "").replace(/^0+(?=\d)/, "")
    if (!/^[0-9]+$/.test(x) || !/^[0-9]+$/.test(y) || !atLeast(x, y))
        return "0"
    var i = x.length - 1, j = y.length - 1, borrow = 0, out = []
    while (i >= 0) {
        var d = (x.charCodeAt(i) - 48) - (j >= 0 ? y.charCodeAt(j) - 48 : 0) - borrow
        if (d < 0) { d += 10; borrow = 1 } else { borrow = 0 }
        out.push(String(d))
        i -= 1; j -= 1
    }
    return out.reverse().join("").replace(/^0+(?=\d)/, "")
}

/// The gas limit a v8 reveal is sent with when the tool can't try it first (no proving tool):
/// 3 × (165,000 + 150,000 for the name's NFT). Mirrors cli/src/main.rs unchecked_limit(REVEAL_CYCLES + NFT_CYCLES).
export const REVEAL_UNCHECKED_LIMIT = 945000
/// The same when the tool can try the call first: 1.5 × 315,000.
export const REVEAL_CHECKED_LIMIT = 472500
/// The bytes a registry call is billed besides its cycles (512 message + 1,000 envelope).
export const REGISTRY_CALL_BYTES = 1512

/// What registering holds from the paying account, as digit text: `{reveal, commit, fees, limit}`.
/// `reveal`: held while the reveal runs = limit × the next block's base-fee ceiling + bytes.
/// `commit`: about what the commit pays. `fees`: about what both steps pay in the end.
/// null when the fee quote isn't read yet.
export function registerHold(tool, feeQuote) {
    if (!feeQuote)
        return null
    var baseE = Number(feeQuote.base_fee_exec)
    if (!isFinite(baseE) || baseE <= 0)
        return null
    var baseS = Number(feeQuote.base_fee_stor)
    if (!isFinite(baseS) || baseS <= 0)
        baseS = baseE
    var ceilE = Number(feeQuote.next_base_fee_exec_ceiling)
    if (!isFinite(ceilE) || ceilE <= 0)
        ceilE = baseE + 1
    var ceilS = Number(feeQuote.next_base_fee_stor_ceiling)
    if (!isFinite(ceilS) || ceilS <= 0)
        ceilS = baseS + 1
    var toolLim = tool && tool.unchecked_gas_limit && tool.unchecked_gas_limit.register !== undefined && tool.unchecked_gas_limit.register !== null
        ? String(tool.unchecked_gas_limit.register).trim() : ""
    var limit = /^[0-9]+$/.test(toolLim) && Number(toolLim) > 0
        ? Number(toolLim)
        : (tool && tool.run === true ? REVEAL_CHECKED_LIMIT : REVEAL_UNCHECKED_LIMIT)
    var reveal = limit * ceilE + REGISTRY_CALL_BYTES * ceilS
    var commit = CALL_CYCLES.commit * baseE + REGISTRY_CALL_BYTES * baseS
    var fees = Math.ceil(CALL_CYCLES.register * baseE / 1000) * 1000
    return {
        reveal: String(Math.ceil(reveal)),
        commit: String(Math.ceil(commit)),
        fees: String(Math.ceil(fees)),
        limit: String(Math.ceil(limit))
    }
}

/// "Registering holds about 8,519,000 LEZ for a few minutes; all but the fee (about 2,349,000) comes back." "" when not known.
export function registerHoldNote(tool, feeQuote) {
    var hold = registerHold(tool, feeQuote)
    if (!hold)
        return ""
    var roundedReveal = String(Math.ceil(Number(hold.reveal) / 1000) * 1000)
    return "Registering holds about " + grouped(roundedReveal) + " LEZ for a few minutes; all but the fee (about " + grouped(hold.fees) + ") comes back."
}

/// Checks before committing a public registration whether `balance` holds the deposit, about the
/// commit's fee, and what the reveal holds while it runs (`registerHold`). Returns
/// `{enough, needed, short, deposit, revealMax, line}`.
export function registerShortfall(balance, deposit, tool, feeQuote) {
    var bal = balance !== undefined && balance !== null ? String(balance).trim() : ""
    var depRaw = deposit && deposit.deposit !== null && deposit.deposit !== undefined ? String(deposit.deposit)
        : (deposit && deposit.fee !== null && deposit.fee !== undefined ? String(deposit.fee) : "0")
    var dep = /^[0-9]+$/.test(depRaw) ? depRaw : "0"
    var hold = registerHold(tool, feeQuote)
    var revealMax = hold ? hold.reveal : "0"
    var needed = addDigits(addDigits(dep, hold ? hold.commit : "0"), revealMax)
    if (!/^[0-9]+$/.test(bal))
        return { enough: true, needed: needed, short: "0", deposit: dep, revealMax: revealMax, line: "" }
    if (hold !== null) {
        if (!atLeast(bal, needed)) {
            var short = subDigitsOrZero(needed, bal)
            var word = deposit && deposit.mode === "fee" ? "registration fee" : "deposit"
            var back = subDigitsOrZero(subDigitsOrZero(needed, dep), hold.fees)
            return {
                enough: false,
                needed: needed,
                short: short,
                deposit: dep,
                revealMax: revealMax,
                line: "Not enough to register yet: this account needs about " + grouped(needed) + " LEZ and holds " + grouped(bal) + ". Add about " + grouped(short) + " more. (" + grouped(dep) + " " + word + ", about " + grouped(hold.fees) + " in fees, and about " + grouped(back) + " held for a few minutes and given back.)"
            }
        }
        return { enough: true, needed: needed, short: "0", deposit: dep, revealMax: revealMax, line: "" }
    }
    if (dep !== "0" && !atLeast(bal, addDigits(dep, "1"))) {
        var minShort = subDigitsOrZero(addDigits(dep, "1"), bal)
        return {
            enough: false,
            needed: addDigits(dep, "1"),
            short: minShort,
            deposit: dep,
            revealMax: "0",
            line: "Not enough to finish: needs at least " + grouped(minShort) + " more (holds " + grouped(bal) + ", needs " + grouped(dep) + " plus the reveal fee). Add funds first."
        }
    }
    return { enough: true, needed: needed, short: "0", deposit: dep, revealMax: revealMax, line: "" }
}

/// Plain-words reason and next step for a failed name registration entry (`cliPending` / `myNames`).
/// Never shows only "didn't register".
export function failedNameLine(entry) {
    var e = entry || {}
    var raw = clean(e.problem || e.state || "")
        .replace(/^NOT registered\s*:?\s*/i, "")
        .replace(/^the names CLI failed\s*:?\s*/i, "")
        .replace(/^Error\s*:?\s*/i, "")
        .trim()
    if (/^Not enough to finish:/i.test(raw)) {
        var cleaned = raw.replace(/[.!?]+$/, "") + "."
        return /try again|register.*again|add funds/i.test(cleaned) ? cleaned : cleaned + " Add funds and register it again."
    }
    var heldFeeMatch = /holds\s+([0-9,]+)[^0-9]+takes\s+([0-9,]+)[^0-9]+about\s+([0-9,]+)\s+more/i.exec(raw)
    if (heldFeeMatch) {
        var h0 = heldFeeMatch[1].replace(/,/g, "")
        var t0 = heldFeeMatch[2].replace(/,/g, "")
        var f0 = heldFeeMatch[3].replace(/,/g, "")
        if (/^[0-9]+$/.test(h0) && /^[0-9]+$/.test(t0) && /^[0-9]+$/.test(f0)) {
            var totalNeed = addDigits(t0, f0)
            if (!atLeast(h0, totalNeed))
                return "Not enough to finish: needs about " + grouped(subDigitsOrZero(totalNeed, h0)) + " more. Add funds and register it again."
        }
        return "Not enough funds to finish. Add funds and register it again."
    }
    var shortMatch = /holds\s+([0-9,]+)[^0-9]+(?:takes|needs|less than)\s+([0-9,]+)/i.exec(raw)
    if (shortMatch) {
        var held = shortMatch[1].replace(/,/g, "")
        var req = shortMatch[2].replace(/,/g, "")
        if (/^[0-9]+$/.test(held) && /^[0-9]+$/.test(req) && !atLeast(held, req)) {
            return "Not enough to finish: needs " + grouped(subDigitsOrZero(req, held)) + " more. Add funds and register it again."
        }
        return "Not enough funds to finish. Add funds and register it again."
    }
    if (/not enough|insufficient|no funds|balance/i.test(raw))
        return "Not enough funds to finish. Add funds and register it again."
    if (/already registered/i.test(raw))
        return "Already registered to someone else. Pick another name."
    if (/expired|window|too old/i.test(raw))
        return "The 24-hour window passed before it finished. Register it again."
    if (raw !== "") {
        var first = raw.charAt(0).toUpperCase() + raw.slice(1).replace(/[.!?]+$/, "") + "."
        return first + " Open it to register again."
    }
    return "Registration stopped before it finished. Open it to try again."
}

/// About how many fee units (paid ÷ the chain's base fee) each kind of registry call costs on LEZ
/// 0.4. Measured on 24 Nov, and for registering again on 9 Dec 2026 with registry v8, whose reveal
/// also makes the name's NFT: commit 230,088 + reveal 2,118,576 paid at a base fee of 8 (the
/// panel had said about 1,604,000).
export const CALL_CYCLES = { register: 293600, commit: 28800, deed: 153600, transfer: 52000, change: 52000, release: 52000 }

/// Fee estimate line shown before a button that sends (never says "free"): the chain's base
/// fee now times what the call runs (`CALL_CYCLES`), for a public call; a private one uses the
/// quote's private estimate. The tool's `unchecked_max_fee` is a safety cap, not a fee, and is
/// never shown as a fee or added to what is needed (24 Nov: "Fee: at most 38,080,000" for a ~1.6M registration).
export function actionFeeNote(feeQuote, tool, kind, fromPrivate) {
    var k = String(kind || "change")
    if (fromPrivate) {
        var est = feeQuote ? feeQuote.private_transfer : null
        var about = est && est.about !== null && est.about !== undefined ? String(est.about) : ""
        return /^[0-9]+$/.test(about) ? "Network fee: about " + grouped(about) + "." : "Plus a network fee."
    }
    var base = feeQuote ? Number(feeQuote.base_fee_exec) : NaN
    var cycles = CALL_CYCLES[k] || CALL_CYCLES.change
    if (base > 0 && isFinite(base))
        return "Network fee: about " + grouped(String(Math.ceil(cycles * base / 1000) * 1000)) + (k === "register" ? ", for both steps." : ".")
    return "Plus a network fee."
}

/// The entries that involve `who` (a LEZ account, a node key or a name): as payer, payee,
/// name, or an account a claim credited.
/// The activity list with one arrival told once: the zone's watcher and the bridge test
/// network's watcher can each record the same credit to the same account (a "lez" entry in
/// zone bridge-0.4 and a "lez-0.4" one). The bridge-network copy is dropped when the zone's
/// entry has the same account and amount within 10 minutes (activity-arrival-told-twice).
export function activityDeduped(rows) {
    var list = Array.isArray(rows) ? rows : []
    var secs = function(at) { var n = Number(at); return n > 1e12 ? n / 1000 : n }
    return list.filter(function(e) {
        if (!e || e.kind !== "arrived" || e.chain !== "lez-0.4" || !e.amount) return true
        return !list.some(function(o) {
            return o !== e && o && o.kind === "arrived" && o.chain === "lez" && o.to === e.to
                && String(o.amount) === String(e.amount)
                && (!o.zone || !e.network || o.zone === e.network || (o.zone === "lez-0.4.1" && e.network === "bridge-0.4"))
                && Math.abs(secs(o.at) - secs(e.at)) <= 600
        })
    })
}

export function activityFor(rows, who, zone) {
    var list = Array.isArray(rows) ? rows : []
    // The same keys make the same LEZ account ID on every zone, and what it holds there
    // is other money: a LEZ account's page lists the zone in use (`zone`) only.
    var lezPage = zone !== undefined && /^(Public|Private)\//.test(String(who))
    return list.filter(function(e) {
        if (lezPage && (e.chain === "lez" || e.kind === "bridge") && (e.zone || "home") !== zone)
            return false
        var credited = e.received && typeof e.received === "object" && Object.prototype.hasOwnProperty.call(e.received, who)
        var waiting = e.left && typeof e.left === "object" && Object.prototype.hasOwnProperty.call(e.left, who)
        return e.from === who || e.to === who || e.name === who || credited || waiting
    })
}


/// A Logos Blockchain plan's fee for its confirm step: the node's own figure for this
/// very transaction (`fee_about`, decimal text, from chain_send / chain_split / chain_bridge
/// plans) or, without one, when the fee will be known.
export function chainFeeLine(plan) {
    if (!plan)
        return ""
    if (plan.in_flight === true)
        return "Another transfer from this key is still waiting to land, and its notes can't be spent twice. Wait a minute for it to land, then try again."
    if (plan.cannot_pay_fee === true)
        return "That key's notes can't pay this amount and its fee: send a little less."
    if (/^\d+$/.test(String(plan.fee_about)))
        return "About " + groupDigits(plan.fee_about) + ", paid from the key's notes: your node's figure at its gas prices now. The fee paid is shown once it's sent."
    return "Your node couldn't say in advance. The fee paid is shown once it's sent."
}

/// What one leader-reward claim costs, from chain_claim's plan: its `fee_about` beside the
/// one reward it cashes, with the module's `warning` when the fee is more.
export function claimFeeLine(plan) {
    if (!plan || !/^\d+$/.test(String(plan.fee_about)))
        return ""
    var line = "Each claim costs about " + groupDigits(plan.fee_about) + " in fees and cashes one reward of " + groupDigits(plan.reward_per_voucher || "0") + "."
    return plan.warning ? line + " " + plan.warning : line
}

// ── An app's inscription request (Wallet Provider SDK, LP-0022) ───────

/// The heading of an inscription request's sheet.
export function inscribeTitle(request, label) {
    return request ? (label || String(request.app || "An app")) + " asks you to inscribe a testimonial on the Logos Blockchain" : ""
}

/// One chain account offered for an inscription, in words: {title, sub}.
export function inscribeChoice(choice) {
    var c = choice || {}
    return { title: chainKeyTitle(c), sub: keyShown(c.key) + " · holds " + grouped(c.balance || "0") }
}

/// The account ticked when an inscription request is first seen: the first that holds
/// anything (an empty one can't pay the fee), or none.
export function inscribeFirstChoice(choices) {
    var holding = (choices || []).filter(function(c) { return /^\d+$/.test(String(c.balance)) && !/^0+$/.test(String(c.balance)) })
    return holding.length > 0 ? holding[0].key : ""
}

/// The sheet's fee line for the chosen account: {text, tone}. `plan` is chain_inscribe's
/// plan for it (null while it is read), `problem` why the node refused the plan.
export function inscribeFee(chosen, plan, problem) {
    if (!chosen)
        return { text: "Choose the account that pays it", tone: "plain" }
    if (problem)
        return { text: String(problem), tone: "bad" }
    if (!plan)
        return { text: "Asking your node…", tone: "plain" }
    if (/^\d+$/.test(String(plan.fee_estimate)))
        return { text: "About " + groupDigits(plan.fee_estimate) + ", paid from this account: your node's figure at its gas prices now. The fee paid is shown once it's sent.", tone: "plain" }
    return { text: "Your node couldn't say in advance. The fee paid is shown once it's sent.", tone: "plain" }
}

/// Whether the inscription on the sheet may be approved: an account is chosen, the node
/// priced it for that account (or couldn't say), and nothing is on its way.
export function inscribeCanApprove(state) {
    var s = state || {}
    if (!s.request || s.busy || !s.chosen || s.request.node)
        return false
    if (s.risky && !s.understood)
        return false
    return !!s.plan && !s.problem
}

// ── The bridge test network (LEZ 0.4), read only ─────────────────────────

/// What the two networks are called, everywhere in the app.
export var NET_03 = { id: "0.3", version: "LEZ 0.3", name: "old testnet" }
export var NET_04 = { id: "0.4", version: "LEZ 0.4.1", name: "LEZ testnet" }

// ── Settings, Network (wallet-1121): the one network switch, and a custom network ───────────

/// The three choices in Settings, Network: `id` is get_config's `network_choice`.
export const NETWORK_CHOICES = [
    { id: "lez-0.4", version: "LEZ 0.4.1 · LEZ testnet", note: "Logos's LEZ testnet (testnet.lez.logos.co, 60 s blocks), the default: public names, and LEZ bridged from Logos." },
    { id: "lez-0.3", version: "LEZ 0.3 · old testnet", retired: true, note: "Retired: the public testnet now runs LEZ 0.4.1. Only to look at names and balances kept there." },
    { id: "custom", version: "Custom network", note: "A LEZ 0.4 chain by its RPC URL and chain id: one that isn't built in, or ours after a reset." }
]

/// Where a chain's network file is published (docs/wallet/NETWORKS.md).
export const NETWORK_FILE_BASE = "https://nameswallet.app/networks/"

/// A chain id as typed (64 hex, `0x` allowed), in lower case, or "" when it isn't one.
export function chainIdTyped(text) {
    var t = String(text || "").trim().replace(/^0x/, "")
    return /^[0-9a-fA-F]{64}$/.test(t) ? t.toLowerCase() : ""
}

/// A chain id shortened for a sentence: `2da7f7df…5374`.
export function chainShort(id) {
    var t = String(id || "")
    return t.length > 12 ? t.substr(0, 8) + "…" + t.substr(t.length - 4) : t
}

/// The network file the wallet reads for `chainId` when no other address is given ("" while the
/// chain id isn't one).
export function defaultNetworkFile(chainId) {
    var id = chainIdTyped(chainId)
    return id === "" ? "" : NETWORK_FILE_BASE + id + ".json"
}

/// What's missing or wrong in a custom network typed in, said before the module is asked: ""
/// when it can be checked. The module checks again (and asks the RPC).
export function customNetworkProblem(rpc, chainId, fileUrl) {
    var r = String(rpc || "").trim(), c = String(chainId || "").trim(), f = String(fileUrl || "").trim()
    var url = function(u) { return /^https:\/\/[^\s@\/?#]+/.test(u) || /^http:\/\/(127\.0\.0\.1|localhost|\[::1\])([:\/?#]|$)/.test(u) }
    if (r === "") return "Enter the network's RPC URL."
    if (!url(r) || /\s/.test(r)) return "The RPC URL starts with https:// (http:// only for this computer)."
    if (c === "") return "Enter the network's chain id."
    if (chainIdTyped(c) === "") return "A chain id is 64 hex characters (0-9 and a-f)."
    if (f !== "" && (!url(f) || /\s/.test(f))) return "The network file's address starts with https:// (http:// only for this computer)."
    return ""
}

/// The name a network goes by on this screen and in the reset line: a custom network's own,
/// else the built-in one's.
export function networkName(choice, custom) {
    if (choice === "custom" && custom && custom.name) return String(custom.name)
    return choice === "lez-0.3" ? "the old LEZ 0.3 testnet" : "the LEZ testnet"
}

/// What "Runs on" says for LEZ 0.4 (rich text): our network's words, or a custom network's own
/// name, escaped (it comes from a network file).
export function net04Html(choice, custom) {
    var words = choice === "custom" && custom && custom.name ? String(custom.name).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;") : "LEZ testnet"
    return "<b>LEZ 0.4</b> · " + words
}

/// How far the wallet's catch-up with the chain is (`cli_status.catching_up`), in a sentence ("" with none).
export function catchingUpLine(c) {
    if (!c || !(c.to > c.from) || !(c.at >= c.from)) return ""
    return "Your wallet is catching up with the chain: " + grouped(String(c.at - c.from)) + " of " + grouped(String(c.to - c.from)) + " blocks. Private balances, private claims and changing accounts wait for it. You can keep using the rest of Names."
}

/// A reset of LEZ 0.4 seen at `resetAt` (seconds), in a sentence ("" with none).
export function networkResetLine(resetAt, name, clock) {
    if (!resetAt) return ""
    var n = String(name || "the LEZ testnet")
    return n.charAt(0).toUpperCase() + n.slice(1) + " was reset at " + clock(resetAt) + ". What was held there before is gone; everything shown was read again."
}

/// The details of a `network_custom` check, one line each, for the card that offers the switch.
export function networkFoundLines(found) {
    if (!found) return []
    var out = ["Chain " + chainShort(found.chain_id) + " · block " + grouped(String(found.height || 0)) + " · RPC " + String(found.rpc || "")]
    out.push(found.file_missing ? "No network file is published for it: our LEZ 0.4's built-in ids are used." : "Network file: " + String(found.file_url || ""))
    out.push("LNS registry " + keyShown(String(found.registry || "")))
    var bridges = Array.isArray(found.bridge_programs) ? found.bridge_programs.length : 0
    out.push(bridges === 0 ? "No bridges" : bridges === 1 ? "1 bridge" : bridges + " bridges")
    var file = found.file || {}
    var nfts = Array.isArray(file.nft_programs) ? file.nft_programs.length : 0
    if (nfts > 0) out.push(nfts === 1 ? "1 NFT program, added to Collectibles" : nfts + " NFT programs, added to Collectibles")
    if (file.faucet) out.push("Test-LEZ faucet: " + String(file.faucet))
    return out
}

/// The plain result of a `network_custom` check: `{line, kind, offer}`. `offer`: a switch makes
/// sense (another network, or new ids for the one in use).
export function networkCheckResult(found) {
    if (!found) return { line: "", kind: "", offer: false }
    var at = grouped(String(found.height || 0))
    if (found.reset)
        return { line: "This chain was reset: same chain id, but its block height went down (from " + grouped(String(found.reset.before)) + " to " + grouped(String(found.reset.now)) + "). Everything shown was read again." + (found.differs ? " Its network file lists new ids: switch to use them." : ""), kind: "waiting", offer: !!found.differs }
    if (found.in_use && found.differs)
        return { line: "Same chain, at block " + at + ", but its network file lists other ids than the ones in use. Switch to use them.", kind: "waiting", offer: true }
    if (found.in_use)
        return { line: "Same chain, at block " + at + ". Nothing has changed.", kind: "done", offer: false }
    return { line: "The RPC serves chain " + chainShort(found.chain_id) + ", the one you entered. Check the details, then switch.", kind: "done", offer: true }
}

/// Every public account the wallet lists, as `Public/<id>`, once each, in order: from
/// `cli_accounts`, else from `cli_balance` (its `accounts`, then its default public one).
/// Empty accounts count too: what one holds on LEZ 0.3 says nothing about LEZ 0.4.
export function publicAccounts(cliBalance, accounts) {
    var out = []
    function add(text) {
        var id = String(text || "").replace(/^Public\//, "")
        if (/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(id) && out.indexOf("Public/" + id) < 0)
            out.push("Public/" + id)
    }
    ;(Array.isArray(accounts) ? accounts : []).forEach(function(a) { if (a && a.kind === "public") add(a.account) })
    if (cliBalance && Array.isArray(cliBalance.accounts))
        cliBalance.accounts.forEach(function(a) { if (a && a.kind === "public") add(a.account) })
    if (cliBalance && cliBalance["public"] && cliBalance["public"].account)
        add(cliBalance["public"].account)
    return out
}

/// `first`, then those of `more` it doesn't have, each `Public/<id>` once.
export function mergedAccounts(first, more) {
    var out = (Array.isArray(first) ? first : []).slice()
    ;(Array.isArray(more) ? more : []).forEach(function(a) { if (typeof a === "string" && out.indexOf(a) < 0) out.push(a) })
    return out
}

/// Why `text` isn't a public account ID to watch, or "": base58 of 32 to 44 characters,
/// with an optional `Public/`. The module checks it decodes to exactly 32 bytes.
export function publicIdProblem(text) {
    var id = String(text === null || text === undefined ? "" : text).trim()
    if (id === "") return "Paste a public account ID."
    if (/^Private\//.test(id)) return "A private account can't be read on the LEZ testnet yet."
    id = id.replace(/^Public\//, "")
    return /^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(id) ? "" : "That isn't a public account ID: 32 to 44 letters and digits, without 0, O, I or l."
}

/// `digits` base units (decimal text) shown with `decimals` places, trailing zeros cut:
/// `100000000000000000`, 18 → `0.1`; `123456789`, 6 → `123.456789`; whole part grouped.
export function decimalShown(digits, decimals) {
    var text = String(digits === null || digits === undefined ? "" : digits).replace(/^0+(?=\d)/, "")
    var places = Number(decimals) || 0
    if (!/^\d+$/.test(text)) return text
    if (places <= 0) return grouped(text)
    while (text.length <= places) text = "0" + text
    var whole = text.substr(0, text.length - places), part = text.substr(text.length - places).replace(/0+$/, "")
    return grouped(whole) + (part ? "." + part : "")
}

/// How many of the wallet's own (not watched, not view-only) blocks haven't been read yet:
/// `{unread: n, of: m}`.
export function assetsReading(blocks) {
    var list = (Array.isArray(blocks) ? blocks : []).filter(function(b) {
        return b && b.watched !== true && b.viewOnly !== true && b.isPrivate !== true
    })
    var unread = list.filter(function(b) { return b.unread === true }).length
    return { unread: unread, of: list.length }
}

/// The amount text shown for an Assets row: "Checking…" while an unread own account may still
/// hold it, else the row's amount.
export function assetAmountShown(row) {
    if (!row)
        return ""
    return row.checking === true ? "Checking…" : String(row.amount === undefined || row.amount === null ? "" : row.amount)
}

/// The status lines of a `bridge_net_balances` answer: `{line, tone, reset}`. `clock` turns
/// seconds into a time of day. `tone` is "plain", "warn" or "bad"; `reset` is "" or the
/// sentence telling the network was reset. `name`: a custom network's name (Settings, Network),
/// else the bridge test network. `reading`: optional `assetsReading(blocks)`.
///
/// Names 0.26.10: the accounts are read one by one, minutes apart, so the time is that of the
/// balances shown, each row's own (`balanceTimes`), never the last round's. `main`: the main
/// account, said first when the others were read at another time.
export function bridgeNetStatus(value, clock, name, reading, main) {
    var v = value || {}, read = v.read || null, error = String(v.error || "")
    var out = { line: "", tone: "plain", reset: "" }
    if (read && read.reset_at)
        out.reset = networkResetLine(read.reset_at, name, clock) + " Settings → Network says whether it has new ids."
    if (!read) {
        out.line = error ? "Can't read the LEZ testnet: " + plainNetworkWords(error.replace(/^can't reach the (bridge test network|LEZ testnet): /, "")) : "Reading the LEZ testnet…"
        out.tone = error ? "bad" : "plain"
        return out
    }
    if (error) {
        out.line = "Can't reach the LEZ testnet now. Showing what it said " + timesShown(balanceTimes(read, ""), clock, "at ") + "."
        out.tone = "warn"
        return out
    }
    var prog = reading && typeof reading === "object"
        ? { unread: Number(reading.unread) || 0, of: Number(reading.of) || 0 }
        : assetsReading(Array.isArray(read.accounts) ? read.accounts : [])
    if (prog.unread > 0 && prog.of > 0) {
        out.line = "Reading your accounts: " + Math.max(0, prog.of - prog.unread) + " of " + prog.of + " so far · block " + grouped(read.height)
        return out
    }
    var all = balanceTimes(read, ""), mine = balanceTimes(read, main)
    if (mine.from + mine.unknown > 0 && timesShown(all, clock, "") !== timesShown(mine, clock, "")) {
        var others = balanceTimes(read, main, true)
        out.line = "Main account updated " + timesShown(mine, clock, "") + (mine.height ? " · block " + grouped(mine.height) : "")
            + ". Other accounts: " + timesShown(others, clock, "") + "."
    } else
        out.line = "Updated " + timesShown(all, clock, "") + (all.height ? " · block " + grouped(all.height) : "")
    return out
}

/// When the balances of `read` (a `bridge_net_balances` read) were read themselves: `{from, to,
/// unknown, height}`, seconds. `account`: that one alone, or with `others` all but it. Each row has
/// its own `read_at`; its LEZ may be newer (`native_at`), which counts when it holds nothing else.
/// A row an earlier version kept has no time: `unknown`. Without rows, the round's own time.
/// `height` is the block of the newest row, "" when its LEZ is newer than that block.
export function balanceTimes(read, account, others) {
    var out = { from: 0, to: 0, unknown: 0, height: "" }
    var want = String(account || "").replace(/^Public\//, "")
    var rows = (read && Array.isArray(read.accounts) ? read.accounts : []).filter(function(row) {
        if (!row || row.unread === true) return false
        return want === "" || (String(row.account || "").replace(/^Public\//, "") === want) !== (others === true)
    })
    if (rows.length === 0 && want === "" && read && read.read_at)
        return { from: Number(read.read_at), to: Number(read.read_at), unknown: 0, height: read.height || "" }
    rows.forEach(function(row) {
        var at = rowReadAt(row)
        if (!(at > 0)) { out.unknown++; return }
        if (out.from === 0 || at < out.from) out.from = at
        if (at >= out.to) { out.to = at; out.height = at > Number(row.read_at || 0) ? "" : (row.height || "") }
    })
    return out
}

/// When what an account row shows was read (seconds, 0 unknown).
export function rowReadAt(row) {
    if (!row || row.unread === true) return 0
    var at = Number(row.read_at) || 0, native = Number(row.native_at) || 0
    var more = [].concat(Array.isArray(row.tokens) ? row.tokens : [], Array.isArray(row.canonical) ? row.canonical : []).length > 0 || Number(row.other_tokens) > 0
    return more ? at : Math.max(at, native)
}

/// When `account`'s row was last read whole (seconds, 0 when it isn't there): its tokens with its LEZ.
export function accountReadAt(read, account) {
    var want = String(account || "").replace(/^Public\//, "")
    var row = (read && Array.isArray(read.accounts) ? read.accounts : []).filter(function(r) { return r && String(r.account || "").replace(/^Public\//, "") === want })[0]
    return row && row.unread !== true ? Number(row.read_at) || 0 : 0
}

function timesShown(times, clock, at) {
    if (times.from === 0)
        return "some time ago"
    var a = clock(times.from), b = clock(times.to)
    return (times.unknown > 0 ? b + " or earlier" : a === b ? at + a : "between " + a + " and " + b)
}

/// A copy of `object` without `key`. Basecamp's Qt 6.9.2 can crash on deleting an object's key, or lose
/// another one, so the app never does (a test refuses it in every file): a table that loses keys
/// is a Map, or is copied with this.
export function withoutKey(object, key) {
    var out = {}
    Object.keys(object || {}).forEach(function(k) { if (k !== String(key)) out[k] = object[k] })
    return out
}

/// The balance known last of one account: `row` ({balance, at}, what the wallet lists) or `check`
/// ({balance, at}, read because the person asked). `{balance, at}`, balance null when neither says.
export function newestBalance(row, check) {
    var of = function(x) {
        return x && /^[0-9]+$/.test(String(x.balance === undefined || x.balance === null ? "" : x.balance)) ? { balance: String(x.balance), at: Number(x.at) || 0 } : null
    }
    var a = of(row), b = of(check)
    if (a === null) return b === null ? { balance: null, at: 0 } : b
    return b !== null && b.at >= a.at ? b : a
}

/// Why no account can pay, from the wallet's list: nothing held, or an account nobody has read yet.
/// One not read is never said to be empty (0.26.10).
export function walletProblemOf(accounts) {
    var list = Array.isArray(accounts) ? accounts : []
    if (list.some(function(a) { return a && a.funded }))
        return ""
    return list.some(function(a) { return a && (a.balance === null || a.balance === undefined) }) ? WALLET_NOT_READ : WALLET_NO_FUNDS
}

/// When a balance that refuses something was read: "Read at 14:05." or "" when not known.
export function readAtLine(at, clock) {
    return Number(at) > 0 ? "Read at " + clock(Number(at)) + "." : ""
}

/// When `account`'s LEZ in a `bridge_net_balances` read was read (seconds, 0 unknown).
export function lezReadAt(read, account) {
    var want = String(account || "").replace(/^Public\//, "")
    var row = (read && Array.isArray(read.accounts) ? read.accounts : []).filter(function(r) { return r && String(r.account || "").replace(/^Public\//, "") === want })[0]
    return row && row.unread !== true ? Math.max(Number(row.read_at) || 0, Number(row.native_at) || 0) : 0
}

/// What the page without a funded account says under its title. `problem`: why the wallet couldn't be
/// read ("" none); `balance`: what the account is known to hold, null when nobody knows.
export function registerEmptyText(state, problem, balance) {
    if (!state) return ""
    if (state.unfunded !== true) return state.text
    if (problem !== "" && problem !== WALLET_NO_FUNDS && problem !== WALLET_NOT_READ) return problem
    return balance === null && problem !== WALLET_NO_FUNDS ? "The network didn't answer, so what your account holds isn't known yet." : state.text
}

/// Whether the register page reads its payer's balance now (0.26.10): once when the page opens, once
/// more for each term that looks too dear, and whenever the person presses Check again. Never because a
/// fee, a price or the wallet's list was read again. `o`: {person, looksShort (the payer looks short of `term`),
/// key ("name|payer"), term, looks (ids already looked at on this visit), checkedMs (how long ago the payer
/// was read on an ask, -1 never), payer, firstPayer (read first on this visit, "" none), byHand (the
/// person chose the payer)}. `{act, id}`: "read", "fresh" (read a moment ago) or "keep".
export function registerLook(o) {
    var id = o.key + (o.looksShort ? "|" + o.term : "")
    if (o.person) return { act: "read", id: id }
    if (o.looks && o.looks[id]) return { act: "keep", id: id }
    if (o.checkedMs >= 0 && o.checkedMs < 30000) return { act: "fresh", id: id }
    // The app moved to another account by itself: a second account isn't read for that.
    if (o.firstPayer !== "" && o.firstPayer !== o.payer && !o.byHand) return { act: "keep", id: id }
    return { act: "read", id: id }
}

/// What the register page says of a balance that is too small: the account is read once more first
/// (0.26.10). `look`: {reading, settled, ok}. "checking" (say nothing of the balance, Register off),
/// "short" (read just now) or "kept" (the network didn't answer: what it held at `at`).
export function registerBalanceState(enough, look) {
    if (enough) return "enough"
    if (!look || look.reading || look.settled !== true) return "checking"
    return look.ok ? "short" : "kept"
}
/// The line under a "kept" verdict. `asked` false: nobody asked about this account just now.
export function registerKeptLine(at, clock, asked) {
    if (asked === false)
        return readAtLine(at, clock)
    return "The network didn't answer just now" + (Number(at) > 0 ? ": that is what the account held at " + clock(Number(at)) + "." : ", so this may be out of date.")
}

/// The line right under the account that pays (0.26.11): "Checking…" while it is read, then whether it
/// holds enough and when that was read. Enough is said only after a press of Check again.
/// `state`: registerBalanceState; `look`: {ok, asked, byPerson}.
export function registerHeldLine(state, reading, look, at, clock) {
    if (reading || state === "checking") return "Checking…"
    if (state === "short" || state === "kept")
        return ("Too little for this. " + registerKeptLine(at, clock, state === "kept" && look.asked === true)).trim()
    return state === "enough" && look.byPerson === true && look.ok === true ? ("Enough for this. " + readAtLine(at, clock)).trim() : ""
}

/// The same line for an account with nothing in it (0.26.11). `held`: newestBalance; `listed`: the wallet's
/// list says it is empty. An account nobody could read is never said to hold 0.
export function registerEmptyHeldLine(reading, look, held, listed, clock) {
    if (reading) return "Checking…"
    if (held.balance === null && !listed) return "The network didn't answer, so what your account holds isn't known yet."
    return ("Your account holds 0 LEZ. " + registerKeptLine(held.at, clock, look.asked === true && look.ok !== true)).trim()
}
/// The unasked reads are 5 to 10 minutes apart, and this page asks for the list every 3 to 5: about 15 at most.
export const REGISTER_ARRIVES = "LEZ that arrives shows here by itself within about 15 minutes, or at once with Check again."

/// The blocks of `bridgeNetRows` the LEZ 0.4 card shows: every account that holds something
/// there, and every watched one; the wallet's accounts the network has never seen are folded
/// into one line (`empty`, how many) unless `showEmpty`.
/// `keep`: accounts shown even with nothing there yet (where a receive arrives), `Public/` or bare.
/// Whether an account block holds anything: an amount that isn't 0 (LEZ, a bridged token, a
/// token of the token program), or one not read yet. A block with no amounts at all is taken as
/// holding something (nothing to judge by).
export function blockHolds(r) {
    if (!r)
        return false
    var amounts = [].concat(Array.isArray(r.assets) ? r.assets : [], Array.isArray(r.canonical) ? r.canonical : [])
    if (!Array.isArray(r.assets) && !Array.isArray(r.canonical))
        return true
    return amounts.some(function(a) {
        var t = String(a && a.amount !== undefined && a.amount !== null ? a.amount : "")
        return t === "" || /[1-9]/.test(t) || !/^[0-9.,\s]*$/.test(t)
    }) || Number(r.other) > 0
}

/// The public account blocks shown on the Assets card's balance list, and how many are left out:
/// shown are those that hold something, the main (Pays) account (`main`, even at 0, so the list is
/// never blank and Receive works), watched ones and the ones a receive keeps in view (`keep`);
/// with `showEmpty`, all. Since 0.21.17 an account the network has seen that holds nothing is
/// left out too, as one never seen was.
export function bridgeNetShown(rows, showEmpty, keep, main) {
    var list = Array.isArray(rows) ? rows : []
    var bare = function(a) { return String(a || "").replace(/^Public\//, "") }
    var kept = (Array.isArray(keep) ? keep : []).map(bare)
    var mainId = bare(main)
    // An account the network hasn't seen can still have tokens waiting at its receive address (0.22),
    // and an unread account isn't known to be empty yet (so assetRows sees it is still being read).
    var shows = function(r) { return r.unread === true || ((r.found || (Array.isArray(r.canonical) && r.canonical.length > 0)) && blockHolds(r)) || r.watched || kept.indexOf(bare(r.account)) >= 0 || (mainId !== "" && bare(r.account) === mainId) }
    var empty = list.filter(function(r) { return !shows(r) })
    return { shown: showEmpty ? list : list.filter(shows), empty: empty.length }
}

/// One block per public account of a `bridge_net_balances` read: `{account, title, found,
/// assets: [{symbol, name, amount}]}`, native LEZ first, then each bridged token with its
/// decimals. An account the network has never seen has no assets (`found` false).
/// What a module call's raw reply means: `{kind, value, error}`. `kind` is "ok", "error" (the
/// module answered with an error), "busy" (no answer in time, or the host's "timeout") or
/// "missing" (the host says the module or the method isn't there, as "Module not connected" or
/// "Module not reachable"). Only "missing" asks for an install:
/// a busy module must never be taken for an absent one.
export function replyKind(reply) {
    if (reply === undefined || reply === null || String(reply) === "")
        return { kind: "busy", value: null, error: "" }
    var text = typeof reply === "string" ? reply : ""
    var parsed = reply
    for (var depth = 0; depth < 2 && typeof parsed === "string"; depth++) {
        try { parsed = JSON.parse(parsed) } catch (error) { break }
    }
    // The module's own busy answer: the call came while another was waiting on the node or the
    // Program Registry, and was NOT taken (nothing happened; ask again). `notTaken` tells it from
    // no answer at all (a timeout), after which the call may have been taken.
    if (parsed && typeof parsed === "object" && parsed.busy === true)
        return { kind: "busy", value: null, error: String(parsed.error || ""), notTaken: true }
    if (parsed && typeof parsed === "object" && parsed.success !== undefined)
        return parsed.success ? { kind: "ok", value: parsed.value, error: "" } : { kind: "error", value: null, error: String(parsed.error) }
    var said = text !== "" ? text : JSON.stringify(parsed)
    // After a module was unloaded or reinstalled, this open window's token is no longer
    // recognised: every call is refused until Names is opened again.
    if (/auth token|unauthori[sz]ed/i.test(said))
        return { kind: "stale", value: null, error: said }
    // The host's own words for a module that isn't there (LogosQmlBridge: "Module not connected",
    // "Module not reachable", "Module not reachable yet"); "timeout" and no answer are busy.
    if (/module not connected|module not reachable|no such (module|method)|unknown (module|method)|method not found|module not found|not loaded|is not installed/i.test(said))
        return { kind: "missing", value: null, error: said }
    return { kind: "busy", value: null, error: said }
}

/// What `normalize`'s raw reply means: it answers the name as plain text ("" for text that isn't
/// a name), not an envelope, so it is sorted here: `{kind: "ok", value: name}`, or "busy" (the
/// module's busy answer, or no answer) or "missing" as replyKind says. Never "[object Object]".
export function normalizedReply(reply) {
    // Through callModuleAsync, Basecamp 0.3.2 hands a plain string reply JSON-encoded, once or
    // twice ("\"jef04\""): unwrapped first (the blocking callModule gave it bare; read as "busy"
    // every time on the M2, 15 Nov).
    for (var depth = 0; depth < 2 && typeof reply === "string" && reply.length >= 2 && reply.charAt(0) === '"'; depth++) {
        try { reply = JSON.parse(reply) } catch (error) { break }
    }
    if (reply === "")
        return { kind: "ok", value: "", error: "" }
    if (typeof reply === "string" && /^[a-z0-9-]{1,32}$/.test(reply))
        return { kind: "ok", value: reply, error: "" }
    var answer = replyKind(reply)
    return answer.kind === "ok" && typeof answer.value === "string" ? answer : { kind: answer.kind === "missing" ? "missing" : "busy", value: null, error: answer.error, notTaken: answer.notTaken === true }
}

/// Whether `cli_status` says plainly that there is no wallet on this network (the only thing that
/// opens Welcome): `wallet: false`. Not yet read (null), a busy or failed read, or a wallet with
/// no name never does.
export function noWalletSaid(status) {
    return !!status && typeof status === "object" && status.wallet === false
}

/// Whether an answer to a read asked on network `askedOn` may be shown now that `nowOn` is in
/// use: only on the same network. A late answer to an ask made before a switch is dropped (S-A).
export function sameNetAnswer(askedOn, nowOn) {
    return String(askedOn || "") === String(nowOn || "")
}

/// `status` marked with the network it was read on ("0.3" or "0.4"), for mergeCliStatus.
export function onNet(status, net) {
    return status && typeof status === "object" ? Object.assign({}, status, { net: net }) : status
}

/// A new `cli_status` answer merged with the last one: a wallet seen stays seen unless the module
/// says plainly there is none (`wallet: false`, its store is gone). An answer that has the store
/// but couldn't read which account is the public one (its file was being written) keeps the
/// account last read, so a passing read never sends a person with a wallet back to Welcome.
export function mergeCliStatus(previous, next) {
    if (!next || typeof next !== "object")
        return previous
    var merged = Object.assign({}, next)
    // Only an answer read on the same network carries anything over (S-A): a 0.3 public account
    // is never shown as the 0.4 one.
    if (previous && (previous.net || "") !== (merged.net || ""))
        return merged
    if (previous && previous.wallet && merged.wallet && !merged["public"] && previous["public"])
        merged["public"] = previous["public"]
    if (previous && previous.wallet && merged.wallet && merged["public"] === previous["public"]) {
        if (!merged.public_key && previous.public_key)
            merged.public_key = previous.public_key
        if (!merged.payment_address && previous.payment_address)
            merged.payment_address = previous.payment_address
    }
    if (previous && previous.wallet && merged.wallet && !merged["private"] && previous["private"])
        merged["private"] = previous["private"]
    return merged
}

/// Which public registration to ask about next (`register_name`), or null: the first one whose
/// reveal is due (`ready_at` passed, by `now`), unless an ask is still out and younger than
/// `patienceMs`. An ask that never answered stops holding the rest after that.
export function revealNext(pending, now, askedAt, patienceMs, refused) {
    if (askedAt && now - askedAt < patienceMs)
        return null
    for (var i = 0; i < (pending || []).length; i++) {
        var item = pending[i]
        // Step 1 isn't on the chain (any more): there is nothing to reveal (0.26.2).
        if (item.refused || item.gone === true)
            continue
        if (item.ready_at !== null && item.ready_at !== undefined && now < item.ready_at)
            continue
        // One whose reveal was refused (its commitment never landed, or is too old) waits its
        // retry time, so the names behind it are still revealed (SF-A).
        if (refused && refused[item.name] && now < refused[item.name])
            continue
        return item
    }
    return null
}

/// After the module refused `name`'s reveal (not busy, not no answer): when to ask again for it.
export const REVEAL_REFUSED_RETRY_MS = 30 * 60 * 1000

/// Whether a reveal that failed only for want of an answer (the sequencer or the network didn't
/// answer, the call timed out) is asked again at the next due check rather than held as refused
/// for REVEAL_REFUSED_RETRY_MS (0.21.8: in a network outage a reveal waited 30 min per try and
/// its window passed). A refusal from the chain or the registry still waits.
export function revealRetrySoon(message) {
    return /didn't answer|did not answer|could not reach|couldn't reach|timed out|no answer|took more than \d+ s and was stopped|tls connection|temporarily unavailable|connection (refused|reset)/i.test(String(message || ""))
}

/// Whether a failed read is to be asked again soon: the module was busy or didn't answer.
export function askAgainAfter(message, busy, noAnswer) {
    return message === busy || message === noAnswer
}

/// Why a registration stopped, in plain words, from the reason the names tool recorded
/// (`failed` in `names mine`): a short account says how much more it needs.
export function registerFailedLine(reason) {
    var why = String(reason || "").trim()
    var short = /holds ([0-9]+); this takes ([0-9]+), and about ([0-9]+) more is held/.exec(why)
    if (short) {
        var more = Number(short[2]) + Number(short[3]) - Number(short[1])
        if (more > 0)
            return "Not enough to finish: needs about " + grouped(String(more)) + " more. Add funds, then press Register on it again."
    }
    if (why === "")
        return "Didn't register. Press Register on it to try again."
    why = why.split("\n")[0].replace(/^Error: */, "")
    if (why.length > 160) why = why.slice(0, 157) + "…"
    return "Didn't register: " + why + (/[.!?]$/.test(why) ? "" : ".") + " Press Register on it to try again."
}

/// A registration under way as a line: when its reveal goes out and by when it must have.
/// `clock` turns milliseconds into a time of day.
export function revealLine(item, now, clock) {
    var name = String(item.display || item.name)
    if (item.stage === "revealed")
        return name + ": the reveal was sent; it shows as yours once it lands."
    var line = name + ": "
    if (item.ready_at && now < item.ready_at)
        line += "the reveal goes out at " + clock(item.ready_at) + " (in " + Math.ceil((item.ready_at - now) / 60000) + " min)"
    else
        line += "the reveal is due now and goes out while Names is open"
    if (item.reveal_by) {
        var left = Math.max(0, Math.floor((item.reveal_by - now) / 60000))
        line += left > 120 ? ". If Names is closed, you can finish until " + clock(item.reveal_by) + (new Date(item.reveal_by).getDate() !== new Date(now).getDate() ? " tomorrow" : "") + "; after that, start again"
                           : ". It must be finished by " + clock(item.reveal_by) + " (" + left + " min left); after that, start again"
    }
    return line + "."
}

/// What the Welcome says when the names tool for `net` ("0.3" or "0.4") is too old for the
/// module (it has no `module` command). `line` is what the tool says its version is, or "".
/// It names the network, offers no install (none is published that would fix it), and says that
/// the other network is unaffected.
export function cliOutdatedLine(net, line) {
    var tool = line !== "" ? " (" + line + ")" : ""
    if (net === "0.4")
        return "The names tool set for LEZ 0.4" + tool + " is too old for it. Give the path of a LEZ 0.4 names tool in Settings, App settings. LEZ 0.3 is unaffected."
    return "The names tool this app uses for LEZ 0.3" + tool + " is too old for that network as it is now, so creating a wallet there doesn't work with it. LEZ 0.4 is unaffected: switch to it under Settings → Network."
}

export function bridgeNetRows(read, own, tokens) {
    if (!read || !Array.isArray(read.accounts)) return []
    // With more than one bridge, each token row says which bridge listed it.
    var many = Array.isArray(read.bridges) && read.bridges.length > 1
    // `own`: the LEZ 0.4 wallet's own public accounts (given on LEZ 0.4). An account read here
    // that isn't one of them and isn't watched is a LEZ 0.3 account this wallet can't sign for:
    // shown as view only, with no Copy, after the wallet's own (it nearly took a deposit once).
    // One the 0.4 wallet holds too (a restored phrase) is shown once, as its own.
    var mine = Array.isArray(own) ? own : null
    var rows = read.accounts.map(function(a) {
        var assets = []
        if (a.found) {
            assets.push({ symbol: "LEZ", name: "Native", amount: grouped(a.native) })
            ;(a.tokens || []).forEach(function(t) {
                var name = t.name ? String(t.name) : "Bridged token"
                // "bridge v2" / "bridge v3" from the module (its built-in labels), else the short ID.
                if (many && t.bridge) name += " · " + (t.bridge_label ? String(t.bridge_label) : "bridge " + keyShown(String(t.bridge)))
                assets.push({ symbol: cardSymbol(t, tokens), name: name, amount: decimalShown(t.amount, t.decimals),
                              bridge: String(t.bridge || ""), bridgeLabel: t.bridge_label ? String(t.bridge_label) : "", base: String(t.amount || "0"), decimals: Number(t.decimals) || 0, definition: String(t.definition || ""),
                              ethToken: String(t.eth_token || "") })
            })
        }
        var id = keyShown(String(a.account || "").replace(/^Public\//, ""))
        var written = "Public/" + String(a.account || "").replace(/^Public\//, "")
        var viewOnly = mine !== null && !a.watched && mine.indexOf(written) < 0
        var title = viewOnly ? "LEZ 0.3 account " + id + ", view only: your LEZ 0.4 wallet can't sign for it" : (a.watched ? "Watched account " : "Public account ") + id
        return { account: a.account, title: title, found: !!a.found, watched: !!a.watched, viewOnly: viewOnly, copyable: !viewOnly, unread: a.unread === true, kept: a.kept === true, other: Number(a.other_tokens) || 0, assets: assets,
                 canonical: canonicalAssets(a.found ? a.canonical : (a.canonical || []).filter(function(c) { return c && c.ata })) }
    })
    if (mine === null)
        return rows
    var rank = function(row) { return row.viewOnly ? 2 : row.watched ? 1 : 0 }
    return rows.map(function(row, at) { return { row: row, at: at } })
        .sort(function(x, y) { return rank(x.row) - rank(y.row) || x.at - y.at })
        .map(function(entry) { return entry.row })
}

/// An account's holdings of the network's token programs on the LEZ 0.4 card (a `bridge_net_balances`
/// row's `canonical`, or a private one's `cli_token_holdings` rows; Names 0.21.1 R6-3, Names 0.22
/// for older token programs): `[{symbol, name, amount, definition, program, older, canonical}]`, by
/// the token's own name (its definition below it), kept apart from the bridged `assets`: Move, Send
/// back and the receive lines read those by symbol, and a token named like a bridged one must never
/// pass for it.
export function canonicalAssets(list) {
    return (Array.isArray(list) ? list : []).filter(function(t) { return t && t.definition }).map(function(t) {
        var definition = String(t.definition)
        var name = typeof t.name === "string" ? t.name.trim() : ""
        var digits = String(t.amount === null || t.amount === undefined ? "0" : t.amount)
        return { symbol: name !== "" ? name : "Token " + keyShown(definition), name: "Token " + keyShown(definition), amount: grouped(digits), base: digits,
                 definition: definition, program: t.program ? String(t.program) : "", older: t.older === true, canonical: true,
                 ata: typeof t.ata === "string" ? t.ata : "" }
    })
}

/// The tokens an app call moved for the account that signed it, as its History line says them:
/// "+499,278 VESTTEST" ("about" when the call read the network clock), "" for none (round 8 C9).
export function activityTokenMoves(moves, known) {
    return (Array.isArray(moves) ? moves : []).filter(function(m) { return m && /^[+-][0-9]+$/.test(String(m.change || "")) }).map(function(m) {
        var change = String(m.change)
        return (m.about === true ? "about " : "") + change.charAt(0) + tokenAmountShown(known, m.definition, change.substr(1), m.token || "token")
    }).join(", ")
}

/// A token amount in base units as the person reads it (Names 0.22): for a token the profile
/// lists (`known`: {symbol, definition, decimals}), whole units and its symbol ("1.5 TKNA");
/// otherwise the base units grouped and the token's own name, cleaned ("420 Pepe").
export function tokenAmountShown(known, definition, base, name) {
    var k = (Array.isArray(known) ? known : []).filter(function(t) { return t && definition && String(t.definition) === String(definition) })[0] || null
    return k ? decimalShown(String(base), k.decimals) + " " + clean(String(k.symbol)) : grouped(String(base)) + " " + clean(String(name || "token"))
}

// ── Add a token (Names 0.21.2): a token of the network's token program, by its address ──

/// A token as "Add a token" names it: its own name, else "token <short address>".
export function addTokenName(info) {
    var name = info && typeof info.name === "string" ? clean(info.name).trim() : ""
    // At most 24 characters: it goes into button labels ("Set up to receive …") at 390 px.
    if (name.length > 24)
        name = name.substr(0, 23) + "…"
    return name !== "" ? name : "token " + idShort(info && info.definition ? String(info.definition) : "")
}

/// What "Add a token" says the token is, once checked: "VESTTEST · supply 1,000,000 · address A8gixP…bVzm".
export function addTokenSummary(info) {
    if (!info || !info.definition)
        return ""
    var supply = /^[0-9]+$/.test(String(info.supply || "")) ? " · supply " + grouped(String(info.supply)) : ""
    return addTokenName(info) + supply + " · address " + idShort(String(info.definition)) + (info.authority ? " · more can be made" : " · fixed supply")
}

/// The person's public accounts on the "Add a token" screen, from `token_slots`' read: each with its
/// nickname, what it holds for this token, and what can be done there (`can`): "add" (already
/// holds it: just add it to the list, no send), "set_up" (free, with LEZ for the fee: one approval)
/// or "" (with `line` saying why, in one sentence).
export function addTokenRows(slots, cliAccounts, info, added, main, feeAtMost) {
    // Names 0.22 (token-led Assets): a token gets an account of its own; the main public account
    // (`main`) stays for LEZ and is never set up for a token here.
    var mainId = String(main || "").replace(/^Public\//, "")
    var need = /^[1-9][0-9]*$/.test(String(feeAtMost || "")) ? String(feeAtMost) : ""
    var read = slots && slots.read && Array.isArray(slots.read.accounts) ? slots.read.accounts : []
    var name = addTokenName(info || (slots && slots.read ? slots.read.token : null))
    var token = info && info.definition ? String(info.definition) : slots && slots.read && slots.read.token && slots.read.token.definition ? String(slots.read.token.definition) : ""
    // Accounts already on the person's list for this token (`tokens_added`): nothing more to do there.
    var listed = {}
    ;(Array.isArray(added) ? added : []).forEach(function(t) { if (t && t.account && String(t.definition) === token) listed[String(t.account)] = t.state === "setting_up" ? "setting_up" : "ready" })
    var labels = {}
    ;(Array.isArray(cliAccounts) ? cliAccounts : []).forEach(function(a) { if (a && a.account && a.label) labels[String(a.account)] = clean(String(a.label)) })
    return read.map(function(r) {
        var account = String(r.account || "")
        var label = labels[account] || ""
        var title = (label !== "" ? label + " · " : "") + "Public " + idShort(account)
        var lez = /^[0-9]+$/.test(String(r.native || "")) ? String(r.native) : "0"
        var row = { account: account, title: title, slot: String(r.slot || ""), can: "", line: "", lez: lez }
        if (token !== "" && listed[account]) {
            row.listed = true
            row.line = listed[account] === "setting_up" ? "Being set up to receive " + name + ": waiting for your approval or its block."
                : "On your list" + (row.slot === "holds_this" && r.amount ? ": holds " + grouped(String(r.amount)) + " " + name : "") + "."
            return row
        }
        switch (row.slot) {
        case "holds_this":
            row.can = "add"
            row.line = "Already holds " + name + (r.amount ? ": " + grouped(String(r.amount)) : "") + ". Adding it sends nothing."
            break
        case "free":
            if (mainId !== "" && account.replace(/^Public\//, "") === mainId) {
                row.line = "Your main account stays for LEZ: " + name + " gets an account of its own."
            } else if (lez === "0") {
                row.line = "No LEZ here to pay the set-up fee."
            } else if (need !== "" && !atLeast(lez, need)) {
                row.line = "Holds " + grouped(lez) + " LEZ; setting it up can hold up to " + grouped(need) + " for the fee. Add LEZ first."
            } else {
                row.can = "set_up"
                row.line = "Free: it can be set up to receive " + name + " (one approval, a small network fee)."
            }
            break
        case "holds_other":
            row.line = "Holds " + (r.other_name ? clean(String(r.other_name)) : "token " + idShort(String(r.other || ""))) + ": an account can hold only one token of the network's token program."
            break
        case "definition":
            row.line = "This is a token's own address, so it can't hold tokens."
            break
        case "unseen":
            row.line = "Not on the network yet: no LEZ to pay the set-up fee."
            break
        default:
            row.line = "Holds token data this version can't read."
        }
        return row
    })
}

/// Whether "Make a new account for <TOKEN>" is offered: unless an account already holds it or it
/// is on the list (Names 0.22: a token gets its own account, so a free account no longer hides it).
export function addTokenNeedsNew(rows) {
    return Array.isArray(rows) && rows.length > 0 && !rows.some(function(r) { return r.can === "add" || r.listed === true })
}

/// The public accounts a new account for a token can be funded from: those holding at least
/// `fund` LEZ (decimal text) plus a little for the send's own fee, most LEZ first.
export function addTokenFunders(rows, fund) {
    var need = /^[0-9]+$/.test(String(fund || "")) ? String(fund) : ""
    if (need === "")
        return []
    return (Array.isArray(rows) ? rows : []).filter(function(r) { return r && atLeast(String(r.lez || "0"), need) && String(r.lez) !== need })
        .slice().sort(function(a, b) {
            var x = String(a.lez), y = String(b.lez)
            return x === y ? 0 : atLeast(x, y) ? -1 : 1
        })
}

/// Sentinel token identifier for native LEZ in Swap pairs (only paired with wrapped_native).
export const NATIVE_LEZ = "LEZ"

/// Whether the network profile configures an active wrapped native token (both program and
/// definition addresses are non-empty).
export function wrappedNativeActive(wrappedNative) {
    return !!wrappedNative && typeof wrappedNative === "object"
        && String(wrappedNative.program || "").trim() !== ""
        && String(wrappedNative.definition || "").trim() !== ""
}

/// The profile's wrapped native token entry ({symbol, name, definition, program, decimals: 0,
/// profile: true, wrappedNative: true, lookalikeWarning: ""}), or null when not configured.
export function wrappedNativeToken(wrappedNative) {
    if (!wrappedNativeActive(wrappedNative))
        return null
    var sym = clean(String(wrappedNative.symbol || "").trim()) || "wLEZ"
    return {
        symbol: sym,
        name: "Wrapped LEZ",
        definition: String(wrappedNative.definition).trim(),
        program: String(wrappedNative.program).trim(),
        decimals: 0,
        profile: true,
        wrappedNative: true,
        lookalikeWarning: ""
    }
}

/// Step 9 look-alike check: returns "Not the <sym> in this network's list. Check its address."
/// when an added/on-chain token's name matches (case-insensitively) a profile token's symbol or
/// name, or the profile's wrapped_native symbol, while having a DIFFERENT definition address.
/// Returns "" when the definition matches that profile entry or there is no collision.
export function tokenLookalikeWarning(definition, name, known, wrappedNative) {
    var def = String(definition || "").trim()
    var raw = clean(String(name === null || name === undefined ? "" : name)).trim()
    var lower = raw.toLowerCase()
    if (def === "" || lower === "")
        return ""
    var wn = wrappedNativeToken(wrappedNative)
    if (wn && wn.definition === def)
        return ""
    var list = Array.isArray(known) ? known : []
    for (var i = 0; i < list.length; i++) {
        var k = list[i]
        if (k && String(k.definition || "").trim() === def)
            return ""
    }
    if (wn && lower === wn.symbol.toLowerCase())
        return "Not the " + wn.symbol + " in this network's list. Check its address."
    for (var j = 0; j < list.length; j++) {
        var t = list[j]
        if (!t || !t.definition)
            continue
        var sym = clean(String(t.symbol || "").trim())
        var nm = clean(String(t.name || "").trim())
        if ((sym !== "" && lower === sym.toLowerCase()) || (nm !== "" && lower === nm.toLowerCase()))
            return "Not the " + (sym !== "" ? sym : nm) + " in this network's list. Check its address."
    }
    return ""
}

/// The added tokens on the LEZ 0.4 Assets card (`tokens_added`), each with the account that
/// receives it, its balance there from the card's read (0 until it holds some), whether its
/// set-up is still on its way, and whether it belongs to an older token program (Names 0.22):
/// [{definition, name, account, state, amount, receive, program, older, lookalikeWarning}].
export function addedTokenRows(added, blocks, known, wrappedNative) {
    var rows = Array.isArray(blocks) ? blocks : []
    return (Array.isArray(added) ? added : []).filter(function(t) { return t && t.definition && t.account }).map(function(t) {
        var block = rows.filter(function(b) { return b && b.account === t.account })[0]
        var program = t.program ? String(t.program) : ""
        var held = block && Array.isArray(block.canonical) ? block.canonical.filter(function(c) {
            return c && !c.ata && c.definition === t.definition && (program === "" || !c.program || c.program === program)
        })[0] : null
        var name = typeof t.name === "string" && clean(t.name).trim() !== "" ? clean(t.name).trim() : "token " + idShort(String(t.definition))
        var lookalike = t.older === true ? "" : tokenLookalikeWarning(t.definition, typeof t.name === "string" ? t.name : "", known, wrappedNative)
        return { definition: String(t.definition), name: name, account: String(t.account), state: t.state === "setting_up" ? "setting_up" : "ready",
                 amount: held ? String(held.amount) : "0", shown: !!held,
                 program: program, older: t.older === true,
                 lookalikeWarning: lookalike,
                 receive: t.state === "setting_up" ? "Being set up to receive it: waiting for your approval or its block." : "Receives " + name + " at " + keyShown(String(t.account)) + "." }
    })
}

/// The wallet's private accounts on the LEZ 0.4 card (Names 0.21.1), after the public ones: what
/// this wallet itself knows, since the network can't be asked about a private account. LEZ from
/// `cli_accounts` ("Not read yet" while its balance is unknown), then each token the names tool
/// lists for it (`cli_token_holdings`, `holdings`). Blocks shaped as `bridgeNetRows`', marked
/// `isPrivate` (no faucet, no Copy).
export function privateNetRows(accounts, holdings) {
    var held = Array.isArray(holdings) ? holdings : []
    var rows = []
    ;(Array.isArray(accounts) ? accounts : []).forEach(function(a) {
        if (!a || a.kind !== "private" || typeof a.account !== "string" || a.account === "") return
        var account = /^Private\//.test(a.account) ? a.account : "Private/" + a.account
        var known = a.balance !== null && a.balance !== undefined
        var tokens = held.filter(function(h) { return h && h.account_kind === "private" && h.account === account })
            .map(function(h) { return { definition: h.definition, name: h.name, amount: h.balance } })
        var label = String(a.label === null || a.label === undefined ? "" : a.label).trim()
        rows.push({ account: account, title: (label !== "" ? label + " · " : "") + "Private account " + keyShown(account.replace(/^Private\//, "")),
                    found: true, watched: false, viewOnly: false, copyable: false, isPrivate: true, other: 0,
                    assets: [{ symbol: "LEZ", name: "Native", amount: known ? grouped(String(a.balance)) : "Not read yet" }],
                    canonical: canonicalAssets(tokens) })
    })
    return rows
}

/// The wallet's private account blocks on the Assets card's balance list (0.21.17, Jef: "we
/// should hide empy wallets. there is zero point to show 10 rows of 0"): only those holding
/// something (LEZ, a token, or not read yet), with no line for the rest. {shown, empty}.
export function privateNetShown(rows) {
    var list = Array.isArray(rows) ? rows : []
    var shown = list.filter(blockHolds)
    return { shown: shown, empty: list.length - shown.length }
}

/// Whether an amount as shown holds something: a digit that isn't 0, or words ("Not read yet").
export function amountHolds(amount) {
    var t = String(amount === null || amount === undefined ? "" : amount).trim()
    return t !== "" && (/[1-9]/.test(t) || !/^[0-9.,\s]*$/.test(t))
}

/// The Assets list, token-led (Names 0.22, Jef: "not account ahahjfh291 holding Pepe, its account
/// Pepe with address ahahjfh291"; "we should hide empy wallets"): one row per token an account
/// holds, from the shown account blocks (`bridgeNetShown` then `privateNetShown`). A row:
/// {key, symbol, name, amount, priv, account, short, copyable, watched, viewOnly, lez, bridged,
/// canonical, definition, older, asset, block}. Rows with nothing are left out; an account kept in
/// view (watched, or in `keep`, where a receive arrives) that holds nothing shows its LEZ row at
/// 0, and so does the main account (`main`) when nothing else is listed. `known`: the profile's
/// tokens ({symbol, name, definition, decimals}), so a token of the network's token program reads
/// in whole units ("1.5 TKNA"). LEZ first (public, then private), then the rest by symbol.
///
/// `added` (Names 0.23.1, Jef: "dont say you added. move all the other shit to a settings gear icon
/// per coin"): the tokens added with Add a token ({definition, name, account, state}). Each is a
/// row of its own in this list, at 0 too, and its account's own LEZ (what pays that account's
/// network fees) isn't a second "LEZ" row: it rides on the token row as `fee`, shown in the gear.
/// Such rows carry `added: true` and `addedState` ("ready" | "setting_up").
export function assetRows(blocks, known, keep, main, wrappedNative, added, anyUnread, hold) {
    var byDef = {}
    ;(Array.isArray(known) ? known : []).forEach(function(k) { if (k && k.definition && !byDef[k.definition]) byDef[String(k.definition)] = k })
    var wn = wrappedNativeToken(wrappedNative)
    var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "") }
    var kept = (Array.isArray(keep) ? keep : []).map(bare)
    var mainId = bare(main)
    var reading = assetsReading(blocks).unread > 0 || anyUnread === true
    var addedList = (Array.isArray(added) ? added : []).filter(function(t) { return t && t.definition && t.account })
    var holdOf = {}
    addedList.forEach(function(t) { var h = bare(t.account); if (h !== "" && h !== mainId && !holdOf[h]) holdOf[h] = t })
    var addedName = function(t) {
        var def = String(t.definition), k = byDef[def] || null
        if (k && k.symbol) return String(k.symbol)
        if (wn && wn.definition === def) return wn.symbol
        var n = typeof t.name === "string" ? clean(t.name).trim() : ""
        return n !== "" ? n : "token " + idShort(def)
    }
    var covered = {}
    var rows = [], mainRow = null
    ;(Array.isArray(blocks) ? blocks : []).forEach(function(b) {
        if (!b) return
        var id = bare(b.account)
        var hold = holdOf[id] || null
        var fee = ""
        var base = { account: String(b.account || ""), priv: b.isPrivate === true, short: keyShown(id), copyable: b.copyable !== false && b.isPrivate !== true,
                     watched: b.watched === true, viewOnly: b.viewOnly === true, lookalikeWarning: "", block: b, added: false, addedState: "", fee: "", checking: false }
        var row = function(extra) { var r = {}; for (var k in base) r[k] = base[k]; for (var e in extra) r[e] = extra[e]; return r }
        var assets = Array.isArray(b.assets) ? b.assets : []
        var lezAsset = assets.filter(function(a) { return a && a.symbol === "LEZ" && !a.definition })[0] || null
        var lezRow = function(amount) { return row({ key: base.account + "|LEZ", symbol: "LEZ", name: "Native", amount: amount, lez: true, bridged: false, canonical: false, definition: "", older: false, asset: lezAsset }) }
        var mine = []
        assets.forEach(function(a) {
            if (!a || !amountHolds(a.amount)) return
            if (a === lezAsset && hold !== null) { fee = String(a.amount); return }
            if (a === lezAsset) { mine.push(lezRow(String(a.amount))); return }
            mine.push(row({ key: base.account + "|b|" + String(a.definition || a.symbol) + "|" + String(a.bridge || ""), symbol: String(a.symbol || "Token"), name: String(a.name || ""),
                            amount: String(a.amount), lez: false, bridged: true, canonical: false, definition: String(a.definition || ""), older: false, asset: a }))
        })
        ;(Array.isArray(b.canonical) ? b.canonical : []).forEach(function(c) {
            if (!c) return
            var def = String(c.definition)
            var k = byDef[def] || null
            var isWrapped = !k && !c.older && !!wn && wn.definition === def
            var digits = c.base !== undefined ? String(c.base) : String(c.amount || "")
            var amount = k ? decimalShown(digits, k.decimals) : isWrapped ? grouped(digits) : String(c.amount)
            if (!amountHolds(amount)) return
            var name = k && k.name ? String(k.name) : isWrapped ? wn.name : String(c.name || "")
            var symbol = k ? String(k.symbol) : isWrapped ? wn.symbol : String(c.symbol)
            var lookalike = (k || isWrapped || c.older) ? "" : tokenLookalikeWarning(def, c.symbol, known, wrappedNative)
            // Tokens sent to this account wait at its receive address for the token (its ATA, 0.22).
            var ata = typeof c.ata === "string" ? c.ata : ""
            mine.push(row({ key: base.account + "|t|" + def + "|" + String(c.program || "") + (ata !== "" ? "|ata" : ""), symbol: symbol,
                            name: name + (c.older ? " · older token program" : "") + (ata !== "" ? " · received" : ""),
                            amount: amount, lez: false, bridged: false, canonical: true, definition: def, older: c.older === true, ata: ata,
                            wrappedNative: isWrapped, lookalikeWarning: lookalike, asset: c }))
        })
        if (hold !== null) {
            var hdef = String(hold.definition)
            var hasRow = mine.some(function(r) { return r.canonical && r.definition === hdef && !r.ata })
            if (!hasRow)
                mine.push(row({ key: base.account + "|t|" + hdef + "|added", symbol: addedName(hold), name: "", amount: "0",
                                lez: false, bridged: false, canonical: true, definition: hdef, older: hold.older === true, ata: "",
                                wrappedNative: !!wn && wn.definition === hdef, lookalikeWarning: "", asset: null, checking: reading }))
            mine.forEach(function(r) {
                if (r.canonical && r.definition === hdef) { r.added = true; r.addedState = hold.state === "setting_up" ? "setting_up" : "ready"; r.fee = fee }
            })
            covered[hdef + "|" + id] = true
        }
        if (mine.length === 0 && (base.watched || kept.indexOf(id) >= 0))
            mine.push(lezRow(lezAsset ? String(lezAsset.amount) : "0"))
        if (mainId !== "" && id === mainId) {
            mainRow = lezRow(lezAsset ? String(lezAsset.amount) : "0")
            if (b.unread === true && !amountHolds(mainRow.amount))
                mainRow.checking = true
        }
        rows = rows.concat(mine)
    })
    // An added token whose account isn't read yet (being set up): its row, at 0.
    addedList.forEach(function(t) {
        var id = bare(t.account), def = String(t.definition)
        if (id === "" || id === mainId || covered[def + "|" + id] || holdOf[id] !== t) return
        rows.push({ key: "Public/" + id + "|t|" + def + "|added", symbol: addedName(t), name: t.state === "setting_up" ? "Being set up" : "", amount: "0",
                    account: "Public/" + id, priv: false, short: keyShown(id), copyable: t.state !== "setting_up", watched: false, viewOnly: false,
                    lookalikeWarning: "", block: null, lez: false, bridged: false, canonical: true, definition: def, older: t.older === true, ata: "",
                    wrappedNative: !!wn && wn.definition === def, asset: null, added: true, addedState: t.state === "setting_up" ? "setting_up" : "ready", fee: "", checking: reading })
    })
    // One token, one row (Jef 2026-12-12, "why two"): a token account made by Add a token that
    // still holds 0 isn't listed while the same token is held elsewhere in this wallet (its
    // receive address, usually); swaps and pools still use it and top it up from there.
    var heldDefs = {}
    rows.forEach(function(r) {
        if (r.canonical && r.definition && /[1-9]/.test(String(r.amount)))
            heldDefs[r.definition] = true
    })
    rows = rows.filter(function(r) {
        return !(r.added && r.canonical && heldDefs[r.definition] && !/[1-9]/.test(String(r.amount)) && r.addedState !== "setting_up")
    })
    // Combine a wallet's own public current-program holdings of the same token (e.g. a token
    // account holding 200 plus the main account's receive address holding 69,409,999,800) into
    // one row showing the wallet total, keeping `places` for the opened row and Send.
    var mergeable = function(r) {
        return r && r.canonical && !r.older && !r.priv && !r.watched && !r.viewOnly && r.definition
            && amountHolds(r.amount)
            && (!r.ata || (mainId !== "" && bare(r.account) === mainId))
    }
    var byMergeDef = {}
    rows.forEach(function(r) {
        if (!mergeable(r)) return
        if (!byMergeDef[r.definition]) byMergeDef[r.definition] = []
        byMergeDef[r.definition].push(r)
    })
    var emittedMerged = {}
    var combined = []
    rows.forEach(function(r) {
        if (!mergeable(r)) { combined.push(r); return }
        var grp = byMergeDef[r.definition]
        if (!grp || grp.length <= 1) {
            if (hold && hold.definition && String(hold.definition) === String(r.definition)) {
                var d1 = r.asset && r.asset.base !== undefined && r.asset.base !== null
                    ? String(r.asset.base)
                    : String(r.amount || "0").replace(/,/g, "")
                if (!/^\d+$/.test(d1)) d1 = "0"
                var capped1 = totalDuringSend(d1, r.definition, hold)
                if (capped1 !== d1) {
                    var k1 = byDef[r.definition] || null
                    var amt1 = k1 ? decimalShown(capped1, k1.decimals) : grouped(capped1)
                    var copy1 = {}
                    for (var prop1 in r) copy1[prop1] = r[prop1]
                    copy1.amount = amt1
                    copy1.asset = r.asset ? Object.assign({}, r.asset, { base: capped1, amount: amt1 }) : { base: capped1, amount: amt1, definition: r.definition, symbol: r.symbol }
                    combined.push(copy1)
                    return
                }
            }
            combined.push(r)
            return
        }
        if (emittedMerged[r.definition]) return
        emittedMerged[r.definition] = true
        var places = grp.map(function(x) {
            var d = x.asset && x.asset.base !== undefined && x.asset.base !== null
                ? String(x.asset.base)
                : String(x.amount || "0").replace(/,/g, "")
            if (!/^\d+$/.test(d)) d = "0"
            return {
                account: String(x.account),
                id: bare(x.ata ? x.ata : x.account),
                ata: String(x.ata || ""),
                base: d,
                amount: String(x.amount),
            }
        })
        var totalBase = places.reduce(function(sum, p) { return addDigits(sum, p.base) || sum }, "0")
        totalBase = totalDuringSend(totalBase, r.definition, hold)
        var k = byDef[r.definition] || null
        var isWrapped = !k && !!wn && wn.definition === r.definition
        var totalAmount = k ? decimalShown(totalBase, k.decimals) : grouped(totalBase)
        var ataRow = grp.filter(function(x) { return x.ata !== "" })[0] || null
        var holdRows = grp.filter(function(x) { return x.ata === "" }).slice().sort(function(a, b) {
            var ba = a.asset && a.asset.base !== undefined ? String(a.asset.base) : "0"
            var bb = b.asset && b.asset.base !== undefined ? String(b.asset.base) : "0"
            return ba === bb ? 0 : atLeast(ba, bb) ? -1 : 1
        })
        var holdRow = holdRows[0] || null
        var primary = holdRow || ataRow || grp[0]
        var merged = {}
        for (var prop in primary) merged[prop] = primary[prop]
        merged.key = (ataRow ? ataRow.account : primary.account) + "|t|" + r.definition + "|merged"
        merged.account = ataRow ? ataRow.account : primary.account
        merged.ata = ataRow ? ataRow.ata : ""
        merged.holdingAccount = holdRow ? holdRow.account : ""
        merged.short = holdRow ? keyShown(bare(holdRow.account)) : keyShown(bare(ataRow.ata || ataRow.account))
        merged.name = k && k.name ? String(k.name) : isWrapped ? wn.name : String(primary.name || "").replace(/\s*·\s*received$/, "")
        merged.amount = totalAmount
        merged.asset = { base: totalBase, amount: totalAmount, definition: r.definition, symbol: primary.symbol }
        merged.places = places
        merged.added = grp.some(function(x) { return x.added === true })
        merged.addedState = (grp.filter(function(x) { return x.addedState })[0] || {}).addedState || ""
        merged.fee = (grp.filter(function(x) { return x.fee })[0] || {}).fee || ""
        combined.push(merged)
    })
    rows = combined
    if (rows.length === 0 && mainRow !== null)
        rows.push(mainRow)
    var rank = function(r) { return r.lez ? (r.priv ? 1 : 0) : 2 }
    return rows.map(function(r, at) { return { r: r, at: at } }).sort(function(x, y) {
        return rank(x.r) - rank(y.r) || (rank(x.r) === 2 ? x.r.symbol.toLowerCase().localeCompare(y.r.symbol.toLowerCase()) : 0) || x.at - y.at
    }).map(function(e) { return e.r })
}

/// A token amount in base units shown with its decimals: ("100000000", 6) → "100".
export function withDecimals(base, decimals) {
    var digits = String(base === null || base === undefined ? "" : base)
    var places = Number(decimals) || 0
    if (!/^[0-9]+$/.test(digits) || places <= 0)
        return digits === "" ? digits : grouped(digits)
    while (digits.length <= places)
        digits = "0" + digits
    var whole = digits.substr(0, digits.length - places)
    var fraction = digits.substr(digits.length - places).replace(/0+$/, "")
    return grouped(whole) + (fraction === "" ? "" : "." + fraction)
}

/// The holdings of the token sources the person accepted (`token_source_holdings`), as wallet
/// groups: one per token program, a row per account and token. The names, symbols and
/// decimals are the app's words; the definition ID is always shown with them.
export function bridgedGroups(sources) {
    if (!Array.isArray(sources))
        return []
    var groups = []
    sources.forEach(function(source) {
        var rows = (source.holdings || []).map(function(h) {
            var label = String(h.symbol || h.name || h.chain_name || "Token")
            return { id: "bridged-" + h.account + "-" + h.definition, kind: "token", title: label,
                     sub: withDecimals(h.balance, h.decimals) + " " + label + " · " + (h.account_kind === "private" ? "Private" : "Public") + " · " + (h.origin ? h.origin + " · " : "") + keyShown(h.definition),
                     address: h.definition, balance: String(h.balance), shown: withDecimals(h.balance, h.decimals) + " " + label,
                     fromPrivate: h.account_kind === "private", definition: h.definition, key: "", canSend: false, account: h.account,
                     tokenProgram: source.token_program }
        })
        if (rows.length > 0 || source.error)
            groups.push({ id: "bridged-" + source.token_program, title: "Bridged tokens", letter: "E", total: null, tone: source.error ? "alarm" : "plain",
                          note: (source.app ? "from " + source.app + " · " : "") + keyShown(source.token_program) + (source.error ? " · " + source.error : ""), rows: rows })
    })
    return groups
}


// ── Untrusted text (from lez-program-registry/registry_browser/qml/logic.mjs, tested there) ──

/// Text an app or a chain wrote, safe to show as one plain line: line breaks become ⏎, and
/// control, bidi, zero-width and other invisible characters are dropped, and so are `<`, `>` and
/// `&`, so nothing in it can be read as markup (the text components draw plain text too).
export function clean(s) {
    return String(s === undefined || s === null ? "" : s).replace(/\r\n|[\n\r\u000B\u000C\u0085\u2028\u2029]/g, "\u23CE").replace(/[\u0000-\u001F\u007F-\u009F\u00AD\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2064\u2066-\u206F\uFEFF\uFFF9-\uFFFB<>&]|\uDB40[\uDC00-\uDC7F]/g, "")
}

/// Words the LEZ Bridge module (or its relay, or the bridge network behind it) wrote, as the
/// screen shows them: `clean`, then cut to `max` characters (300) with an ellipsis.
export function bridgeText(s, max) {
    var limit = max === undefined ? 300 : max
    var text = clean(s)
    return text.length > limit ? text.substr(0, limit - 1) + "…" : text
}

/// The lines of a relayed call's sheet, each cleaned: `{lines, warnings, privacy, after, says, why}`.
export function relayedSheet(sheet) {
    var s = sheet || {}
    var list = function(a) { return (Array.isArray(a) ? a : []).map(clean) }
    return { lines: list(s.lines), warnings: list(s.warnings), privacy: clean(s.privacy), after: clean(s.after),
             says: s.app_says ? clean(s.app_says) : "", why: list(s.why), refused: s.refused === true, hash: clean(s.hash) }
}

/// The burn a relayed call's sheet decoded (`sheet.burn`, provider_public.rs `burn_sheet`), or null.
function decodedBurn(request) {
    return request && request.kind === "relayed_call" && request.sheet && request.sheet.burn && typeof request.sheet.burn === "object" ? request.sheet.burn : null
}

/// Whether a request is a burn the wallet decoded.
export function isDecodedBurn(request) {
    return decodedBurn(request) !== null
}

/// Whether a decoded burn, asked by the LEZ Bridge, is for the send-back `focus` (the LEZ Bridge
/// names a send-back `sb-` and the first 16 hex digits of its exit commitment E). Only such a burn
/// is drawn inline on Bridge to Ethereum; any other is the sheet over the page.
export function burnMatchesSendBack(request, focus) {
    var burn = decodedBurn(request)
    if (!burn || request.app !== "lez_bridge")
        return false
    var e = String(burn.exit || "").toLowerCase().replace(/^0x/, "")
    return /^[0-9a-f]{64}$/.test(e) && focus === "sb-" + e.substr(0, 16)
}

/// Whether a decoded burn is this wallet's own send-back, the one case with no tick: drawn inline
/// on Bridge to Ethereum (`here`: {inline, view, focus, recorded, shown}) for the send-back in
/// focus (burnMatchesSendBack), which THIS wallet planned with the address read back and ticked at
/// step 2 (`recorded`, kept by Names when it planned it), and the address drawn above the sheet
/// (`shown`, the LEZ Bridge's row) is that one. A send-back the LEZ Bridge lists that this wallet
/// didn't plan and tick (another app's, or one from before Names was restarted) needs the tick.
export function burnIsOwnSendBack(request, here) {
    if (!burnIsTickedSendBack(request, here))
        return false
    // The address drawn is the LEZ Bridge's word, and so is the send-back's id: only the names
    // module's check of the burn's opening (burn_opening.rs) says the burn pays it (deep review A2).
    var o = request.burn_opening
    return !!o && o.checked === true && String(o.recipient || "").toLowerCase() === String(here.recorded || "").toLowerCase()
}

/// Whether a decoded burn is, by the LEZ Bridge's word, the send-back in focus that this wallet
/// planned and ticked, its address drawn above (`here` as burnIsOwnSendBack's). Without the names
/// module's check of its opening it still needs the tick (burnIsOwnSendBack), but the address
/// above is the one ticked, not only the LEZ Bridge's record.
export function burnIsTickedSendBack(request, here) {
    var h = here || {}
    if (h.inline !== true || h.view !== "sendback" || !burnMatchesSendBack(request, h.focus))
        return false
    var recorded = String(h.recorded || "").toLowerCase(), shown = String(h.shown || "").toLowerCase()
    return recorded !== "" && recorded === shown
}

/// The lines drawn above the inline burn sheet: this wallet's own send-back (`own`,
/// burnIsOwnSendBack) shows the checked address line, with the relay fee; any other decoded burn
/// all of burnDestination. Each line cleaned; [] when it isn't a decoded burn.
export function burnSheetLines(request, own, bridgeRecord) {
    if (!decodedBurn(request))
        return []
    if (own === true) {
        var line = burnAddressLine(request)
        return line !== "" ? [line] : []
    }
    return burnDestination(request, bridgeRecord)
}

/// Whether the sheet's request needs the second, deliberate tick. An app whose publisher check
/// failed may be a fake, whatever it asks (M-2). A decoded burn that isn't refused: only when it
/// isn't this app's own send-back (`ownSendBack`, burnIsOwnSendBack): another app's burn shows no
/// address the wallet checked. A call, private call, relayed call or declaration: when its sheet
/// warns; a token transfer: when it warns.
export function requestRisky(request, publisherFailed, ownSendBack) {
    if (!request)
        return false
    if (publisherFailed)
        return true
    // Exit keys for an Ethereum address the person hasn't approved for this app: always the tick.
    if (isExitAsk(request))
        return true
    if (decodedBurn(request) && request.sheet.refused !== true)
        return ownSendBack !== true
    if (request.kind === "private_call" || request.kind === "relayed_call" || request.kind === "programs")
        return !!request.sheet && (request.sheet.warnings || []).length > 0
    var token = request.kind === "transfer" && request.asset_kind === "token"
    return (request.kind === "call" || token) && (request.warnings || []).length > 0
}

/// Where a decoded burn goes, as far as the wallet can say: who asks, the bridge (label and
/// program), the amount out of which account, and that the Ethereum address is sealed in the exit
/// commitment (the call carries only E), so the wallet can neither show it nor check it. Each line
/// cleaned. [] when it isn't a decoded burn. `bridgeRecord`: an address is drawn above the sheet
/// from the LEZ Bridge's record of the send-back (not ticked in this wallet); the last line says so.
export function burnDestination(request, bridgeRecord) {
    var burn = decodedBurn(request)
    if (!burn)
        return []
    var e = clean(burn.exit)
    var exitShort = e.length > 14 ? e.substr(0, 10) + "…" + e.substr(e.length - 4) : e
    return [
        "Asked by " + clean(request.app) + ".",
        "Bridge: " + clean(burn.bridge_label || idShort(burn.bridge)) + " (" + clean(burn.bridge) + ").",
        "Amount: " + clean(burn.amount_text) + " " + clean(burn.symbol) + ", out of your account " + idShort(clean(request.account)) + ".",
        // F (names-roadmap-2, burn_opening.rs): the address the names module CHECKED against the exit
        // commitment, when the LEZ Bridge sent the burn's opening; else names-safety-b's sealed line.
        burnAddressLine(request) || (bridgeRecord === true
            ? "Ethereum address: not in the call. It is sealed in the exit commitment " + exitShort + "; the address above is the LEZ Bridge's record of it, not checked by this wallet."
            : "Ethereum address: not in the call. It is sealed in the exit commitment " + exitShort + ", which the wallet can't open, so the wallet can't show or check it."),
    ]
}

/// Whether a request asks for exit keys (`RFP022/exit`) for an Ethereum address the person hasn't
/// approved for that app and account (the module adds `exit`, exit_recipient.rs).
export function isExitAsk(request) {
    return !!request && request.kind === "secret" && !!request.exit && typeof request.exit === "object" && typeof request.exit.recipient === "string"
}

/// What the sheet shows of such an ask, made by the module from the context it decoded:
/// `{halves, words, why, bridge}` (the address in two halves, the four words or why there are
/// none, the bridge and its vault), each cleaned.
export function exitShown(request) {
    if (!isExitAsk(request))
        return { halves: [], words: "", why: "", bridge: "" }
    var e = request.exit
    var bridge = e.bridge_label
        ? "Bridge: " + clean(e.bridge_label) + " (vault " + clean(e.vault) + ", Ethereum chain " + clean(e.chain_id) + ")."
        : "Bridge: one this wallet doesn't know (configuration " + clean(String(e.cfg_id || "").substr(0, 14)) + "…)."
    return { halves: addressHalves(clean(e.recipient)), words: e.words_text ? clean(e.words_text) : "", why: e.words_why ? clean(e.words_why) : "", bridge: bridge }
}

/// The tick of an exit ask.
export function exitTickText(request) {
    var words = isExitAsk(request) && !!request.exit.words_text
    return "This is my Ethereum address: I compared it" + (words ? ", and its four words," : "") + " with where I'm sending to. Tokens sent back to it can't be taken back."
}

/// Whether `recipient` is approved for `account` in `approved` (`exit_recipients`: {account:
/// ["0x…"]}); accounts compared without their Public/ or Private/ mark, addresses in any case.
export function recipientApproved(approved, account, recipient) {
    var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "") }
    var want = String(recipient || "").toLowerCase()
    if (want === "" || !approved || typeof approved !== "object")
        return false
    return Object.keys(approved).some(function(key) {
        return bare(key) === bare(account) && Array.isArray(approved[key]) && approved[key].some(function(r) { return String(r).toLowerCase() === want })
    })
}

/// The tick of a burn that isn't this app's own send-back. `bridgeRecord`: as in burnDestination.
export function burnTickText(request, bridgeRecord, label) {
    if (bridgeRecord === true)
        return "The address above is the LEZ Bridge's record of this send-back; this wallet didn't read it back or tick it. Tick only if it is your address; the burn can't be undone."
    var app = request && request.app === "lez_bridge" ? "the LEZ Bridge" : label || clean(request ? request.app : "")
    return "The wallet can't check the Ethereum address. Tick only if you started this send-back in " + app + " and checked the address there; the burn can't be undone."
}


// ── Claim a bridge deposit (the lez_bridge module, called from names_ui) ──
// The module's calls and replies: rfp-022 modules/NAMES-EMBED.md, Part A.

/// A raw lez_bridge reply: `{ok, value}` or `{ok: false, error, kind}`. Basecamp 0.3.2 encodes the
/// module's JSON text twice. `kind`: "missing" (not installed, or an older package), "starting"
/// (the host is (re)starting: a read may be sent again), "busy" (the module is still answering an
/// earlier call: Basecamp's "timeout"), "error" (the module's own answer).
export function bridgeReply(reply) {
    if (reply === undefined || reply === null || String(reply) === "")
        return { ok: false, kind: "busy", error: "The LEZ Bridge module gave no answer yet." }
    if (/auth token|unauthori[sz]ed/i.test(String(reply)))
        return { ok: false, kind: "stale", error: "Close the Names tab and open Names again to reconnect to the bridge." }
    var r = reply
    for (var depth = 0; depth < 2 && typeof r === "string"; depth++) {
        try { r = JSON.parse(r) } catch (e) { return { ok: false, kind: "error", error: "The LEZ Bridge module answered something that isn't JSON." } }
    }
    // A refusal may carry a code beside its words (`send_back_prove`'s "prover_changed"): passed on.
    if (r && typeof r === "object" && "success" in r)
        return r.success ? { ok: true, value: r.value } : { ok: false, kind: "error", error: bridgeText(r.error || "The LEZ Bridge module did not say why."), code: typeof r.code === "string" ? r.code : "" }
    // Classified on the module's own words, shown cleaned and cut (bridgeText).
    var said = r && typeof r === "object" ? String(r.error || "") : String(r)
    if (/auth token|unauthori[sz]ed/i.test(said))
        return { ok: false, kind: "stale", error: "Close the Names tab and open Names again to reconnect to the bridge." }
    if (/timeout/i.test(said))
        return { ok: false, kind: "busy", error: "The LEZ Bridge module is still answering an earlier call." }
    if (/method not found|unknown_method|no such (module|method)|module not found|not installed/i.test(said))
        return { ok: false, kind: "missing", error: bridgeText(said) }
    if (/not connected|not reachable|unavailable|waiting for replica|crashed/i.test(said))
        return { ok: false, kind: "starting", error: bridgeText(said) }
    return { ok: false, kind: "error", error: bridgeText(said) }
}

/// What the claim screen shows, from what it knows. One of: "missing" (no LEZ Bridge package),
/// "looking" (the bridge module not heard from yet),
/// "start" (choose or paste the file), "checking", "refused" (the check's refusal), "elsewhere"
/// (the account isn't in this LEZ 0.4 wallet), "wrong_bridge" (a bridge the wallet doesn't read),
/// "ready" (Claim), "asking" (relayed_claim on its way), "needs" (a wallet sheet is up),
/// "uncertain" (a proposal got no answer), "running", "done", "failed".
export function claimStage(state) {
    var s = state || {}
    if (s.missing) return "missing"
    // The bridge module not heard from yet (it answers at once when it runs; a module that isn't
    // running takes the host's 10 s to say so).
    if (s.looking && !s.job && !s.check) return "looking"
    if (s.job) {
        if (s.job.state === "done") return "done"
        if (s.job.state === "failed" || s.job.state === "cancelled") return "failed"
        return "running"
    }
    if (s.uncertain) return "uncertain"
    if (s.needs) return "needs"
    if (s.asking) return "asking"
    if (s.checking) return "checking"
    if (!s.check) return "start"
    if (!s.check.ok) return "refused"
    if (s.accountProblem) return "elsewhere"
    if (s.bridgeProblem) return "wrong_bridge"
    return "ready"
}

/// Why the claim's account can't be used here, or "": it must be one of this LEZ 0.4 wallet's own
/// accounts (`accounts`: cli_accounts' list, or `Public/<id>` texts).
export function claimAccountProblem(account, accounts) {
    var want = String(account || "")
    if (want === "") return ""
    var held = (Array.isArray(accounts) ? accounts : []).map(function(a) { return typeof a === "string" ? a : String(a && a.account || "") })
    if (held.indexOf(want) >= 0) return ""
    return "This claim file pays " + want + ", which isn't in your LEZ 0.4 wallet, so the wallet can't sign its claim. "
        + "Add that account to this wallet, then check the file again."
}

/// Which bridge a claim is for (its bridge program) and whether this wallet reads it: `{label,
/// problem}`. `labels`: [[program, label]] (bridge_net's names); `bridges`: get_config's list.
export function claimBridge(program, bridges, labels) {
    var p = String(program || "")
    var label = ""
    ;(labels || []).forEach(function(pair) { if (pair[0] === p) label = pair[1] })
    if (label === "") label = p === "" ? "" : "bridge " + p.slice(0, 6) + "…"
    var listed = (Array.isArray(bridges) ? bridges : []).indexOf(p) >= 0
    return { label: label, problem: p !== "" && !listed ? "This claim file is for " + label + " (" + p + "), which your wallet doesn't read on LEZ 0.4. Add it in Settings, then check the file again." : "" }
}

/// The claim job of this check among `relayed_claims` (newest first): a running or finished one for
/// the same account and leaf, so a claim is never started twice.
export function claimJobFor(jobs, check) {
    if (!check || !check.deposit) return null
    var list = Array.isArray(jobs) ? jobs : []
    for (var i = 0; i < list.length; i++) {
        var j = list[i]
        // A cancelled or failed job is history: a new claim may start (the check id is the same
        // for every check of one deposit, so matching it forever looped "Try again", 15 Nov).
        if (j.state === "failed" || j.state === "cancelled") continue
        if (j.check === check.id) return j
        if (j.account === check.deposit.account && j.leaf_index !== undefined && j.leaf_index === check.deposit.leaf_index && j.state !== "failed" && j.state !== "cancelled") return j
    }
    return null
}

/// The running claim job among `relayed_claims`, for reopening the screen.
export function runningClaimJob(jobs) {
    var list = Array.isArray(jobs) ? jobs : []
    for (var i = 0; i < list.length; i++) if (list[i].state === "running") return list[i]
    return null
}

/// A claim job's steps, each with whether it is reached (the module's `phases`, else from `phase`).
export const CLAIM_PHASES = [
    { key: "approve", word: "Approved", hint: "You approve the claim in this app; your wallet signs it" },
    { key: "relay", word: "Relayed", hint: "The bridge's relay checks it, sends it and pays the fee" },
    { key: "confirm", word: "Confirmed", hint: "It waits for its block on the LEZ testnet" }
]
export function claimPhases(job) {
    var order = ["approve", "relay", "confirm", "done"]
    var at = order.indexOf(job && job.phase ? job.phase : "approve")
    return CLAIM_PHASES.map(function(p, i) {
        return { key: p.key, word: p.word, hint: p.hint, done: job && job.state === "done" ? true : i < at, now: i === at && !(job && job.state === "done") }
    })
}

/// What a failed `relayed_claim` said, as the screen's line and whether pressing Claim again is
/// safe: the wallet busy (nothing was sent) is; no answer (a request may be waiting) is not done
/// blindly: look at the confirmation first.
export function claimFailure(text) {
    var t = String(text || "")
    if (/Names Wallet is busy/i.test(t)) return { line: "The wallet was busy, so nothing was sent. Press Continue to try again.", again: true, kind: "waiting" }
    if (/didn't answer/i.test(t)) return { line: "No answer from the wallet yet: an approval for this claim may still come. If one shows on this page, answer it; if none does within a minute, press Continue.", again: false, kind: "waiting" }
    if (/still answering an earlier call/i.test(t)) return { line: "The LEZ Bridge module is still answering an earlier call; nothing new was sent. Try again in a moment.", again: true, kind: "waiting" }
    return { line: t, again: true, kind: "problem" }
}

/// The claim's refusal title (rfp-022 logic.mjs relayErrorTitle, the codes the check and the job
/// answer with).
export function claimErrorTitle(code) {
    var t = {
        bad_file: "That is not a usable claim file", private_account: "This deposit is for a private account",
        other_chain: "This deposit is on another chain", other_vault: "This deposit went to another vault",
        cfg_mismatch: "This deposit is for another bridge", token_not_registered: "Token not supported",
        bad_denomination: "Not a valid amount", wrong_amount: "Not a valid amount",
        wrong_leaf: "The claim file's leaf does not match", not_in_vault: "No such deposit in the vault",
        not_final: "Not final on Sepolia yet", root_not_attested: "Not recorded on the LEZ testnet yet",
        already_claimed: "Already claimed", minting_frozen: "Claims are paused", minting_frozen_token: "Claims of this token are paused",
        leaves_mismatch: "The vault's deposits don't add up here", no_bridge: "No bridge on this network",
        wrong_chain: "This bridge belongs to another network", bridge_unreadable: "The bridge's settings can't be read",
        bad_config: "The bridge module's settings are out of date", no_relay: "No claim relay for this bridge",
        relay_cap: "The relay's limit is reached", relay_funds: "The relay is out of funds", relay_once: "The relay already sent this claim",
        relay_refused: "The relay refused the claim", relay_other_bridge: "The relay no longer pays claims on this vault", relay_busy: "The relay is busy", relay_unavailable: "The relay is not answering",
        rate_limited: "Too many requests just now", unreachable: "The LEZ testnet can't be reached",
        eth_unreachable: "Sepolia can't be read", wrong_account: "Wrong account", busy: "The relay was busy",
        landed_or_used: "Your account was used since you approved", reverted: "Included, then refused",
        wallet_failed: "Your Names Wallet could not finish it", wallet_rejected: "Nothing was sent",
        wallet_no_answer: "Your Names Wallet didn't answer"
    }
    return t[code] || "The claim can't go on"
}

/// What the person gave: a claim file's text, a path, or nothing usable yet.
export function claimInput(text) {
    var t = String(text || "").trim()
    if (t === "") return { kind: "empty", problem: "" }
    if (t.charAt(0) === "{") return t.indexOf("logos-bridge-claim") >= 0 ? { kind: "json", problem: "" } : { kind: "json", problem: "This is not a bridge claim file." }
    if (t.indexOf("file://") === 0 || t.charAt(0) === "/") return { kind: "path", problem: "" }
    return { kind: "other", problem: "Paste the whole claim file (it starts with {), or choose the file." }
}

/// The bridge module's built-in deployments, newest first: v4 (the vault that releases by proof,
/// the bundled bridge's default since 0343cb0), v3, v2.
export const BRIDGE_DEPLOYMENTS = ["bridge-test-network-v5", "bridge-test-network-v4", "bridge-test-network-v3", "bridge-test-network"]
/// The deployment Receive makes new codes on: the bundled bridge's default (v4).
export const RECEIVE_DEPLOYMENT = BRIDGE_DEPLOYMENTS[0]
/// The next built-in deployment to try after `other_vault` (the file is for another vault): the
/// newest one that is neither `name` nor in `tried`; "" when none is left.
export function otherDeployment(name, tried) {
    var done = (Array.isArray(tried) ? tried : []).concat([name])
    return BRIDGE_DEPLOYMENTS.filter(function(d) { return done.indexOf(d) < 0 })[0] || ""
}

/// The v4 bridge program on LEZ 0.4 (rfp-022 deployments.json, bridge-test-network-v4).
export const BRIDGE_V4_PROGRAM = "BKXe3q5JcKeiSrKv9FUBjZw3AowbvYgyHZ3SYPgDxJBf"
/// The v5 bridge (no release delay; deployed 2026-11-15 evening), the default from then on.
export const BRIDGE_V5_PROGRAM = "CuV1ctZ2qJG4wQcXP4TBudVGKzNmdoYT3DpP1veHnDMA"
/// The v6 bridge (deposit roots from the light client; vault 0x95cea20e…427e, 2026-11-18).
export const BRIDGE_V6_PROGRAM = "4PxaLAfPZDvpfZaR8SsC2Y7pYMPNwPPGVGMpjEVPQWed"
/// The v7 bridge (v6's way in, out through a 2-of-3 signer gate; vault 0x4d7b360c…d23e, 2026-11-18).
export const BRIDGE_V7_PROGRAM = "CdijfhGnf1NjyCvYTZcGijQZzZ6soNJQ75Piex1ZTM93"
/// The bridges whose vault releases by proof: the ones a token can be bridged back from (the
/// module's bridge_net::BURN_BRIDGES, which is what decides).
export const BURN_BRIDGE_PROGRAMS = [BRIDGE_V4_PROGRAM, BRIDGE_V5_PROGRAM, BRIDGE_V6_PROGRAM, BRIDGE_V7_PROGRAM]
var BRIDGE_V2_PROGRAM = "JECKBkvoc2e3dC18Wm6zZJEC2BGMwUwLsdZiQzYTnUx7"
var BRIDGE_V3_PROGRAM = "4eaeK3yiqATXhpCEYEFMMtjUn1bS7HLxPwfrH31mXCvr"
/// The most bridges the wallet reads (the module's bridge_net::MAX_BRIDGES).
export const MAX_BRIDGES = 6
/// What each known bridge is called, by its program (the module's bridge_net::BRIDGE_LABELS).
export const BRIDGE_LABELS = [[BRIDGE_V2_PROGRAM, "bridge v2"], [BRIDGE_V3_PROGRAM, "bridge v3"], [BRIDGE_V4_PROGRAM, "bridge v4"],
                              [BRIDGE_V5_PROGRAM, "bridge v5"], [BRIDGE_V6_PROGRAM, "bridge v6"], [BRIDGE_V7_PROGRAM, "bridge v7"]]
/// The LEZ Bridge's ids for v6 and v7, which it knows as added bridges: "added-" and the first 6
/// bytes of the bridge's cfgId (rfp-022 bridge_code.rs `added_name`; v6's cfgId 0x7d1a304a12a4…,
/// v7's 0x7ef9153b69a3…, read from their Configs on 2026-11-18). Only for the name shown.
export const ADDED_BRIDGE_LABELS = [["added-7d1a304a12a4", "bridge v6"], ["added-7ef9153b69a3", "bridge v7"]]
/// The name to show for a bridge: by its program when the row has one (`bridge_program`), else by
/// the LEZ Bridge's id for it, else its own label or id. `row`: a bridges()/bridge_check row, or a
/// deployment view ({id, label}).
export function bridgeLabelOf(row) {
    if (!row || typeof row !== "object")
        return ""
    var program = String(row.bridge_program || "")
    var known = BRIDGE_LABELS.filter(function(e) { return program !== "" && e[0] === program })[0]
        || ADDED_BRIDGE_LABELS.filter(function(e) { return e[0] === String(row.id || "") })[0]
    return known ? known[1] : String(row.label || row.id || "")
}
/// The bridges the wallet must read for the bundled bridge's claims and burns, from get_config's
/// `bridge_programs`: the list with v4 to v7 added when a saved list lacks them (at most
/// MAX_BRIDGES: v2, whose vault is retired, makes room first, then v3), else null (nothing to
/// change). Built in here, never taken from the bridge's own answer.
export function bridgesToAdd(programs) {
    if (!Array.isArray(programs) || programs.length === 0)
        return null
    var out = programs.slice()
    BURN_BRIDGE_PROGRAMS.forEach(function(p) {
        if (out.indexOf(p) >= 0) return
        if (out.length < MAX_BRIDGES) out.push(p)
        else if (out.indexOf(BRIDGE_V2_PROGRAM) >= 0) out[out.indexOf(BRIDGE_V2_PROGRAM)] = p
        else if (out.indexOf(BRIDGE_V3_PROGRAM) >= 0) out[out.indexOf(BRIDGE_V3_PROGRAM)] = p
    })
    return out.join(",") === programs.join(",") ? null : out
}

/// Why Receive can't make a new code yet with the running bridge, or "". `config`: its config();
/// `programs`: the bridges the wallet reads. An older bridge than the one shipped makes codes for
/// the old vault; a bridge the wallet doesn't read would have its claim refused.
export function receiveHoldLine(config, programs) {
    if (!config || typeof config !== "object")
        return ""
    if (bridgeBehind(config))
        return "New codes come from the new LEZ Bridge. Update it first (above)."
    var program = config.deployment && config.deployment.bridge_program ? String(config.deployment.bridge_program) : ""
    if (program !== "" && Array.isArray(programs) && programs.length > 0 && programs.indexOf(program) < 0)
        return "This wallet doesn't read the LEZ Bridge's network yet. Close the Names tab and open Names again."
    return ""
}

/// Whether a code (a receive_request reply) was made for another vault than the one new receives
/// use: its `deployment` ({id, current} from the bridge, which knows the bridge chosen in Settings →
/// Bridge) is not current; a bare name (an older bridge) is compared with RECEIVE_DEPLOYMENT. A
/// fresh code has none: false.
export function codeOlderVault(code) {
    var d = code ? code.deployment : null
    if (d && typeof d === "object")
        return typeof d.current === "boolean" ? d.current === false : (!!d.id && d.id !== RECEIVE_DEPLOYMENT)
    return typeof d === "string" && d !== "" && d !== RECEIVE_DEPLOYMENT
}

// ── Settings → Bridge: the bridge new receives and sends use (the LEZ Bridge's bridges()) ──

/// Said once, where a bridge code is pasted.
export const BRIDGE_CODE_WARNING = "A bridge code decides where your deposits go: take it only from the bridge's own page."

/// A pasted bridge code (or the bridge page's link with it): {code, problem}. `code` is "" until it
/// looks like one; the bridge reads and checks it, this only spares a call for something else.
export function bridgeCodeInput(text) {
    var t = String(text || "").replace(/[\s\u200b\u200c\u200d\ufeff]+/g, "")
    var at = t.lastIndexOf("#")
    if (at >= 0)
        t = t.substr(at + 1)
    if (t === "")
        return { code: "", problem: "" }
    if (t.toLowerCase().indexOf("logosbr1") !== 0)
        return { code: "", problem: /^logos(wd|rel|dep)1/i.test(t) ? "That is another kind of code. A bridge code starts logosbr1." : "This is not a bridge code. A bridge code starts logosbr1." }
    return { code: t, problem: "" }
}

/// One bridge in a line: "bridge v4 · vault 0xC2c6…54Ed · built in" ("added · lez.example.org").
export function bridgeRowLine(row) {
    if (!row || typeof row !== "object")
        return ""
    var kind = row.kind === "added" ? "added" + (row.endpoint_host ? " · " + row.endpoint_host : "") : "built in"
    return bridgeLabelOf(row) + " · vault " + String(row.vault_short || "") + " · " + kind
}

/// The chosen bridge in a sentence, from bridges(): "New receives and sends to Ethereum use
/// bridge v5 (vault 0xAFbD…eD10, built in)."; "" until read.
export function bridgeActiveLine(list) {
    var row = list && list.active_row ? list.active_row : null
    if (!row)
        return ""
    return "New receives and sends to Ethereum use " + bridgeLabelOf(row) + " (vault " + String(row.vault_short || "") + ", " + (row.kind === "added" ? "added" : "built in") + ")."
}

/// What a bridge_check (or a refused bridge_add) answer says, for the Add a bridge box: {kind
/// ("done" | "problem" | "waiting"), line, words, use (whether "Use this bridge" is offered),
/// checks (each check's line, for Details)}. Never says more than the bridge answered.
export function bridgeCheckShown(reply) {
    var r = reply && typeof reply === "object" ? reply : {}
    var checks = Array.isArray(r.checks) ? r.checks.map(function(c) { return (c.ok ? "✓ " : "✕ ") + String(c.text || "") }) : []
    if (r.ok !== true) {
        var e = r.error && typeof r.error === "object" ? r.error : {}
        var wait = e.code === "unreachable" || e.code === "busy"
        return { kind: wait ? "waiting" : "problem", line: String(e.message || "The bridge code was refused."), words: "", use: false, checks: checks }
    }
    var where = r.builtin ? "This is " + bridgeLabelOf(r) + ", built into this app."
        : "Checked on Sepolia and on " + String(r.endpoint_host || "its network") + ": " + bridgeLabelOf(r) + ", vault " + String(r.vault_short || "") + "."
    if (r.current)
        return { kind: "done", line: where + " New receives already use it.", words: String(r.words_text || ""), use: false, checks: checks }
    return { kind: "done", line: where, words: String(r.words_text || ""), use: true, checks: checks }
}

/// The bridges the wallet must read so a chosen bridge's claims and burns aren't refused
/// (get_config `bridge_programs`, at most MAX_BRIDGES): `programs` with `program` added, or null when it is
/// there already, or "full" when no bridge can make room. Room is made from v2 and v3 first (their
/// vaults can't pay out), then from a bridge not in `keep` (the chosen one and every bridge this
/// computer has deposits or sends on).
export function bridgesWith(programs, program, keep) {
    if (!Array.isArray(programs) || !program)
        return null
    if (programs.indexOf(program) >= 0)
        return null
    var out = programs.slice()
    if (out.length < MAX_BRIDGES) {
        out.push(program)
        return out
    }
    var kept = Array.isArray(keep) ? keep : []
    var order = [BRIDGE_V2_PROGRAM, BRIDGE_V3_PROGRAM].filter(function(p) { return out.indexOf(p) >= 0 && kept.indexOf(p) < 0 })
        .concat(out.filter(function(p) { return p !== BRIDGE_V2_PROGRAM && p !== BRIDGE_V3_PROGRAM && kept.indexOf(p) < 0 }))
    if (order.length === 0)
        return "full"
    out[out.indexOf(order[0])] = program
    return out
}

/// The line for a code that can't be shown again (`receive_request` refused): {line, detail}.
/// Never promises the link; the module's own reason goes under Details.
export function receiveCodeRefused(message) {
    var m = String(message || "")
    var older = /older build/i.test(m)
    return { line: older ? "This code can't be shown again: an older LEZ Bridge made it and didn't keep what's needed."
                         : "This code can't be shown again.",
             detail: m }
}

// ── The LEZ Bridge package metadata (build commit checked by bridgeBehind) ──

/// The LEZ Bridge build this app expects (`build` compared with the running module's
/// `config().build.commit`).
export const BUNDLED_BRIDGE = [
    { name: "lez_bridge", file: "lez_bridge.lgx", label: "LEZ Bridge module",
      sha256: "0f321ece9faac2244bfdbecd7db5638b42ea1b9fbe9ed2c68eb5cf1fcfa356dd",
      root: "7f534f09069a4eb9335d424ca5445e4e927250c425de0728141d0b1f16bd7bb0",
      // The commit the shipped bridge says it was built from (its config().build.commit): rfp-022
      // 27f7608 (branch next-1119b: imported-2, erc20-path, roadmap-2 and privacy-m5 merged on
      // fa75180, then bridge-sdk's gates: the secret calls answer only names_ui, lez_bridge_ui and
      // the host; the release prover is pinned in the module's data folder and a changed file
      // answers `prover_changed`; a withdraw-to code's fee choice is the only one its send-back
      // takes. Before it next-1118b fa75180 (imported accounts), v7-in-wallet, wallet-next-module
      // and v6-in-wallet; v5 the default).
      build: "27f7608" }
]

/// The LEZ 0.4 names tool this app ships in qml/bundled/ (built without in-process proving, so
/// small enough to ship): installed by the names module (`cli_install_bundled`) when LEZ 0.4 has
/// no tool set, after its SHA-256 checks. The build writes the checksum here (build-lgx).
export const BUNDLED_TOOL = { file: "names-lez04", sha256: "@TOOL_SHA256@" }
/// The rc3 names tool this app ships for "Move my names to the official testnet" (Names 0.19): the
/// 0.18 tool, run only against our old rc3 chain with the wallet 0.17-0.18 kept. The module runs
/// it only when it says it is a LEZ v0.4.0-rc3 one.
export const BUNDLED_RC3_TOOL = { file: "names-rc3" }

/// The rows the move card shows: each old name the rc3 wallet holds, with where it is now.
/// `names`: handover_names' list; `status`: handover_status' map; `sent`: {name: "sending"|"sent"|"failed: …"}.
/// The handover rows still to show: names already on LEZ 0.4.1 (this wallet's, or another wallet's) are left
/// out and only counted (Jef, 2026-12-05: "it should not show them if they are on the new chain").
export function handoverShown(rows) {
    var list = Array.isArray(rows) ? rows : []
    var shown = list.filter(function(r) { return r.state !== "done" && r.state !== "elsewhere" })
    return { rows: shown, already: list.length - shown.length }
}

export function handoverRows(names, status, sent) {
    var out = []
    ;(Array.isArray(names) ? names : []).forEach(function(n) {
        var name = String(n && n.name ? n.name : n || "").replace(/\.lez$/, "")
        if (name === "" || out.some(function(r) { return r.name === name })) return
        var st = status && typeof status === "object" ? status[name] : undefined
        var s = sent && typeof sent === "object" ? String(sent[name] || "") : ""
        var line = st === "done" ? "Moved: yours on LEZ 0.4.1"
            : st === "elsewhere" ? "On LEZ 0.4.1, held by another wallet"
            : st === "missing" ? "Not on LEZ 0.4.1 (it wasn't ported)"
            : s === "sending" ? "Pointing the LEZ 0.4.0-rc3 name at your account…"
            : s.indexOf("failed") === 0 ? "Didn't go through: " + s.slice(7).trim()
            : s === "sent" ? "Waiting for the transfer…"
            : "Not moved yet"
        out.push({ name: name, state: st === "done" ? "done" : st === "elsewhere" ? "elsewhere" : st === "missing" ? "missing" : s.indexOf("failed") === 0 ? "failed" : s !== "" ? "waiting" : "todo", line: line })
    })
    return out
}

/// Whether proving can be set up on first use: since Names 0.24.4, RISC Zero's prover (SHA-256-
/// pinned, about 50 MB) into the folder Logos apps share (`~/.config/logos-prover`), with which
/// the bundled LEZ 0.4.1 names tool proves. Enabled for apps' private claims on LEZ 0.4.1.
export const FULL_TOOL_DOWNLOAD = true

/// One-line plain explanation shown when a private claim needs the proving tool installed.
export const PROVER_DOWNLOAD_REASON = "Private claims are proven on this computer; Names needs RISC Zero's prover for that, a one-time download that other Logos apps share."

/// Label for the private account row on a private_call sheet: when a public signer signs and pays
/// the fee, the private account receives the claim rather than paying from it.
export function privateCallAccountLabel(request) {
    return request && request.signer ? "Receives into" : "From"
}

/// Label for the public signer's row: it pays only when the wallet's simulation found it does
/// (0.26.13: with the private account paying, the row still said that the signer pays).
export function privateCallSignerLabel(request) {
    var sheet = request && request.sheet ? request.sheet : null
    return sheet && sheet.fee_payer && sheet.fee_payer === request.signer ? "Signs and pays the fee" : "Signs"
}

/// Whether a private_call request is waiting for the one-time proving tool download.
export function privateCallNeedsProver(request) {
    return !!(request && request.kind === "private_call"
        && (request.check === "needs_prover" || request.check === "downloading_prover"))
}

/// Progress line for a LEZ 0.4.1 proving tool download: prefers the job's live `progress` string,
/// else scans the log tail for the latest proving-tool progress line.
export function proverInstallLine(log, progress) {
    var p = String(progress || "").trim()
    if (p !== "")
        return p
    var lines = String(log || "").split(/\r?\n/)
    for (var i = lines.length - 1; i >= 0; i--) {
        var line = lines[i].trim()
        if (line.indexOf("Downloading the proving tool") === 0 || line.indexOf("Verifying the proving tool") === 0)
            return line
    }
    return ""
}

/// The one line said before a public call when the LEZ 0.4 tool can't try it here first
/// (`cli_status().tool.bare`), or "". `kinds` is kept for the callers; no cap is shown.
export function uncheckedLine(tool, kinds) {
    if (!tool || tool.bare !== true)
        return ""
    // The cap is a safety limit, never the fee: one realistic figure is shown, beside the button
    // (actionFeeNote), not the cap (0.21.6: "at most 48.94M" for a 2.35M registration).
    return "This computer can't check the call first. If the network refuses it, its fee is still paid."
}

/// An amount for one line: 1440624 as "1.44M", 636156 as "636,156".
export function shortAmount(n) {
    var v = Number(n) || 0
    if (v >= 1000000)
        return String(Math.round(v / 10000) / 100) + "M"
    return grouped(String(Math.round(v)))
}

/// Whether the running LEZ Bridge (its config() answer) is another build than the one shipped:
/// its config().build.commit differs, or it has no `build` (every bridge before 00e6f3a).
/// Unknown (no answer yet): false.
export function bridgeBehind(config) {
    if (!config || typeof config !== "object")
        return false
    var build = config.build && typeof config.build === "object" ? String(config.build.commit || "") : ""
    return build === "" || build !== BUNDLED_BRIDGE[0].build
}

/// The app to show again once the person has answered `request` (Approve or Reject): the app
/// that asked, except this app, the host, or known core modules (`lez_bridge`, `names`).
/// `others`: how many other requests still wait, from a read made after the answer
/// (othersWaiting); not 0, or not known (-1), and the person stays here, where the next sheet is.
export function returnApp(request, others) {
    if (!request || others !== 0)
        return ""
    var app = String(request.app || "")
    if (app === "" || app === "names_ui" || app === "host" || app === "lez_bridge" || app === "names" || isPhoneApp(app))
        return ""
    // Only something with a window (0.26.2): an app's engine ("somewhere_module") has none, and
    // launching it put up two of Basecamp's error boxes. The module says which installed app it is.
    var about = request.app_about
    if (about && typeof about === "object")
        return about.window === "names_ui" ? "" : String(about.window || "")
    // Not known which apps are installed: only one that came through Basecamp's own intent, which
    // only a window sends.
    return request.via === "intent" ? app : ""
}

/// `titles` (app id to the name the person knows it by) with those `rows` (requests, grants) say.
/// The same object when nothing is new.
export function appTitlesWith(titles, rows) {
    var next = titles || {}
    ;(Array.isArray(rows) ? rows : []).forEach(function(row) {
        if (!row || !row.app || !row.app_about || typeof row.app_about !== "object")
            return
        var title = String(row.app_about.title || "")
        if (title === String(next[row.app] || ""))
            return
        next = Object.assign({}, next)
        next[row.app] = title
    })
    return next
}

/// The answer to an intent (`logos.request`'s `res`: {ok, data, error}): "ok", "cancelled",
/// "not_declared" (Basecamp hasn't read this app's `uses` since it was copied in: it does at its
/// next start or package install), "unavailable" (no provider app handles this intent here), or
/// "other" (refused, bad_request, timeout, failed).
export function intentAnswer(res) {
    if (res && res.ok === true)
        return "ok"
    var error = res && typeof res === "object" ? String(res.error || "") : ""
    if (error === "cancelled" || error === "not_declared" || error === "unavailable")
        return error
    return "other"
}

/// The line under "Checking who publishes this app…" on a sheet, counting down from when the
/// sheet first saw the check (`since`, ms) for the host's longest wait (`total`, ms).
export function publisherWaitLine(since, now, total) {
    var left = Math.ceil(((since || now) + (total || 15000) - now) / 1000)
    return left >= 1 ? "Checking who publishes this app… about " + left + " s" : "Checking who publishes this app… a few more seconds"
}

// ── The claim as numbered steps (one action per step; the rest under Details) ──

/// An account ID as its first 6 and last 4 characters ("CCVd76…pKnk"), without its kind.
export function idShort(account) {
    var id = String(account || "").replace(/^(Public|Private)\//, "")
    return id.length > 12 ? id.substr(0, 6) + "…" + id.substr(id.length - 4) : id
}

/// The first-time questions a claim into `account` will ask, from the wallet's app grants
/// (`app_grants`: [{app, accounts}]): none when the bridge already sees the account; "public_account"
/// when it sees others; "connect" then "programs" when it sees none.
export function claimExtras(grants, account, app) {
    var grant = (grants || []).filter(function(g) { return g && g.app === (app || "lez_bridge") })[0]
    if (!grant)
        return ["connect", "programs"]
    var want = String(account || "").replace(/^(Public|Private)\//, "")
    var sees = (grant.accounts || []).some(function(a) {
        var id = typeof a === "string" ? a : a && (a.account || a.id) ? String(a.account || a.id) : ""
        return id.replace(/^(Public|Private)\//, "") === want
    })
    return sees ? [] : ["public_account"]
}

/// A `needs` the module answered, as a step key.
/// A `needs` reply with no wallet request to follow (no request id, so no sheet comes): the
/// module's own words for one line with Try again; "" when there is a request.
export function needsWithoutRequest(value) {
    if (!value || typeof value !== "object" || !value.needs)
        return ""
    var request = value.request && typeof value.request === "object" ? value.request : null
    if (request !== null && String(request.request || "") !== "")
        return ""
    var said = String(value.message || value.error || (request !== null ? request.error || "" : "") || "")
    return said !== "" ? said : "The LEZ Bridge needs an answer from this wallet but didn't ask for one."
}

export function needsStep(needs) {
    var n = String(needs || "")
    return n === "declare" ? "programs" : n
}

/// A step's word in the row of steps at the top of Claim and Receive ("1 Arrived · 2 Checked ·
/// 3 Approve · 4 Claimed"): short, and the past tense once done.
var STEP_SHORT = {
    file: ["File", "File"], arrived: ["Arrived", "Arrived"], check: ["Check", "Checked"], connect: ["Connect", "Connected"],
    programs: ["Programs", "Programs"], public_account: ["Account", "Account"], private_account: ["Account", "Account"],
    secret: ["Keys", "Keys"], approve: ["Approve", "Approved"], done: ["Claim", "Claimed"],
    choose: ["Amount", "Amount"], deposit: ["Deposit", "Deposited"], wait: ["Wait", "Final"], claim: ["Claim", "Claimed"],
    address: ["Address", "Address"], burn: ["Approve", "Approved"], back: ["Ethereum", "Received"],
    source: ["Account", "Account"], prove: ["Prove", "Proved"], token_source: ["Tokens", "Tokens"]
}
export function stepShort(key, state) {
    var pair = STEP_SHORT[key]
    return pair ? pair[state === "done" ? 1 : 0] : String(key || "")
}

var STEP_TITLES = {
    file: "Choose the claim file", arrived: "Your deposit arrived", check: "Check", connect: "Let the bridge see this account",
    programs: "Allow the bridge's programs", public_account: "Give the bridge this account",
    secret: "Allow the bridge's deposit keys", approve: "Approve the claim", done: "Claim"
}
var STEP_DONE = {
    file: "Claim file read", arrived: "", connect: "The bridge sees this account", programs: "The bridge's programs allowed",
    public_account: "Account given to the bridge", secret: "Deposit keys allowed", approve: "Approved"
}

/// The claim's steps: [{key, n, total, title, state ("done" | "now" | "later"), line}]. `s`: {stage
/// (claimStage), extras (claimExtras), extrasDone, needs (the module's needs now), job, summary
/// (the checked deposit in one line)}.
export function claimSteps(s) {
    var st = s || {}
    var extras = (st.extras || []).map(needsStep)
    var needs = needsStep(st.needs)
    if (needs && extras.indexOf(needs) < 0)
        extras = extras.concat([needs])
    var first = st.first === "arrived" ? "arrived" : "file"
    // The deposit keys are asked before a received deposit's check; the rest after the check.
    var before = extras.filter(function(k) { return k === "secret" })
    var after = extras.filter(function(k) { return k !== "secret" })
    var keys = [first].concat(before, ["check"], after, ["approve", "done"])
    var done = (st.extrasDone || []).map(needsStep)
    var job = st.job || null
    var stage = st.stage || "start"
    var now
    if (stage === "start") now = first
    else if (["checking", "refused", "elsewhere", "wrong_bridge", "ready"].indexOf(stage) >= 0) now = "check"
    else if (stage === "needs") now = needs || "approve"
    else if (stage === "asking") now = extras.filter(function(k) { return done.indexOf(k) < 0 })[0] || "approve"
    else if (stage === "uncertain") now = "approve"
    else if (stage === "running" || stage === "failed") now = job && job.phase && job.phase !== "approve" ? "done" : "approve"
    else if (stage === "done") now = "done"
    else now = first
    // A received deposit's own first-time question comes during its check.
    if (first === "arrived" && stage === "needs" && needs) now = needs
    var at = keys.indexOf(now)
    return keys.map(function(k, i) {
        var state = i < at || (stage === "done" && k === "done") ? "done" : i === at ? "now" : "later"
        var title = STEP_TITLES[k]
        if (k === "check" && state === "now")
            title = stage === "checking" ? "Checking…" : stage === "ready" ? "Checked" : "Check"
        if (k === "done")
            title = stage === "done" ? "Claimed" : state === "now" ? (stage === "failed" ? "Claim stopped" : "Claiming…") : "Claim"
        if (k === "approve" && state === "now" && stage === "failed")
            title = "Not approved"
        var line = state !== "done" ? "" : k === "check" ? String(st.summary || "Checked") : k === "done" ? "" : STEP_DONE[k] || ""
        return { key: k, n: i + 1, total: keys.length, title: title, short: stepShort(k, state), state: state, line: line }
    })
}

/// The checked deposit in one line: "0.1 ETH → your account CCVd76…pKnk (bridge v3)".
export function claimSummary(check, bridgeLabel) {
    if (!check || !check.ok || !check.deposit)
        return ""
    return String(check.deposit.amount_text || "") + " → your account " + idShort(check.deposit.account) + (bridgeLabel ? " (" + bridgeLabel + ")" : "")
}

/// A refusal or failure as ONE line that says what to do (the full message goes under Details).
export function claimErrorLine(code, error) {
    var e = error || {}
    var min = e.eta_s ? Math.max(1, Math.ceil(Number(e.eta_s) / 60)) : e.final_in_min ? Number(e.final_in_min) : 0
    var lines = {
        relay_cap: "The bridge's relay can't pay this claim right now (its daily limit, or fees above what it pays). Nothing was sent. Try again later.",
        rate_limited: "Too many claims from here today. Nothing was sent. Try again later.",
        relay_busy: "The relay is busy. Try again.", busy: "The relay is busy. Try again.",
        relay_unavailable: "The relay isn't answering. Nothing was sent. Try again later.",
        relay_funds: "The relay is out of funds. Nothing was sent. Try again later.",
        relay_once: "The relay already sent this claim.",
        relay_refused: "The relay refused the claim. Nothing was sent. Try again.",
        reverted: "The claim was included but didn't apply (claims may be paused). Nothing reached your account. Try again later.",
        not_final: min ? "Not final on Ethereum yet: about " + min + " min." : "Not final on Ethereum yet. Try again in a few minutes.",
        root_not_attested: "Not recorded on the bridge yet. Try again in about a minute.",
        already_claimed: "This deposit was already claimed.",
        private_account: "This deposit is for a private account. Private claims aren't in this wallet yet.",
        bad_file: "That isn't a claim file. Choose the file the deposit page gave you.",
        not_in_vault: "No such deposit in the vault yet. Check the file, or try again later.",
        unreachable: "The LEZ testnet can't be reached. Try again.",
        eth_unreachable: "Sepolia can't be read just now. Try again.",
        // The bridge's own words say which: no, nobody answered within 10 minutes, or cancelled.
        wallet_rejected: /didn't answer|Nobody answered/i.test(String(e.message || "")) ? approvalEndedLine("expired")
            : /^Cancelled/i.test(String(e.message || "")) ? approvalEndedLine("cancelled")
            : /rejected/i.test(String(e.message || "")) ? approvalEndedLine("rejected")
            : "The approval ended without a yes, so nothing was signed or sent.",
        wallet_no_answer: "Your wallet didn't answer. Look for its sheet, then try again.",
        landed_or_used: "Your account changed since you approved. Try again.",
        minting_frozen: "Claims are paused on the bridge. Try again later.",
        minting_frozen_token: "Claims of this token are paused. Try again later."
    }
    return lines[code] || (claimErrorTitle(code) + ".")
}

/// Seconds until a not-ready claim is checked again by itself: the time the refusal gives for
/// finality, about a minute for a root not recorded yet (the bridge records one about every
/// minute); 0 (no automatic check, the person presses Check again) for anything else.
export function claimRetryAfter(code, error) {
    var e = error || {}
    if (code === "not_final")
        return e.eta_s ? Math.max(15, Number(e.eta_s)) : e.final_in_min ? Number(e.final_in_min) * 60 : 0
    if (code === "root_not_attested")
        return 150
    return 0
}

/// Whether a claim refusal is a wait (shown plainly, not as an error): not final or not recorded
/// yet, the relay busy or at its limit, a network not answering just now.
export function claimIsWait(code) {
    return ["not_final", "root_not_attested", "relay_busy", "busy", "relay_cap", "rate_limited", "relay_unavailable", "unreachable", "eth_unreachable"].indexOf(String(code || "")) >= 0
}

// ── Receive from Ethereum (rfp-022 modules/NAMES-RECEIVE.md, "Built on receive-flow") ──

/// The bridge test network's denominations when the bridge's registry can't be read (v3).
export const RECEIVE_FALLBACK = [
    { key: "0x0000000000000000000000000000000000000000", ethToken: "0x0000000000000000000000000000000000000000", symbol: "ETH", frozen: false, delisted: false,
      denoms: [{ index: 0, text: "0.01", value: "10000000000000000" }, { index: 1, text: "0.1", value: "100000000000000000" }, { index: 2, text: "1", value: "1000000000000000000" }] },
    { key: "0xac207b9bfebf3ef7c26297ea6abadeeccc4aa71e", ethToken: "0xac207b9bfebf3ef7c26297ea6abadeeccc4aa71e", symbol: "dUSDC", frozen: false, delisted: false,
      denoms: [{ index: 0, text: "100", value: "100000000" }, { index: 1, text: "1,000", value: "1000000000" }, { index: 2, text: "10,000", value: "10000000000" }] }
]

/// The tokens and denominations Receive offers: a projection of bridgeTokens (the same table
/// Bridge to Ethereum and the card read, so the lists can't differ; review-branches-3 erc20 #4):
/// [{key, ethToken, symbol, frozen, delisted, denoms: [{index, text, value}]}]. `key` is the
/// token's Ethereum address (lowercase): what is chosen and what is sent, never its symbol.
export function receiveTokens(registry, deploymentTokens) {
    return bridgeTokens(registry, deploymentTokens).map(function(t) {
        return { key: tokenKey(t), ethToken: t.ethToken, symbol: t.symbol, frozen: t.frozen, delisted: t.delisted,
                 denoms: t.denoms.map(function(d) { return { index: d.index, text: d.text, value: d.value } }) }
    })
}

/// The index of the smallest denomination in `list` ([{index, text, value?}]: receiveTokens'
/// denoms or sendBackAmounts), -1 for none. By `value` (base units) when every entry has one,
/// else by the shown text ("1,000" → 1000). Receive from Ethereum and Bridge to Ethereum always
/// start on it; the last amount is never remembered (owner, 2026-11-18).
export function smallestDenom(list) {
    var l = Array.isArray(list) ? list.filter(function(d) { return d && d.index !== undefined }) : []
    if (l.length === 0) return -1
    var byValue = l.every(function(d) { return /^[0-9]+$/.test(String(d.value || "")) })
    var less = byValue
        ? function(a, b) { var x = String(a.value).replace(/^0+(?=.)/, ""), y = String(b.value).replace(/^0+(?=.)/, ""); return x.length !== y.length ? x.length < y.length : x < y }
        : function(a, b) { return shownMore(b.text, a.text) }
    var best = l[0]
    l.forEach(function(d) { if (less(d, best)) best = d })
    return Number(best.index)
}

/// The denomination Receive asks for: `chosen` when the person pressed one this list has, else
/// the smallest (smallestDenom). -1 when the list is empty.
export function denomOrSmallest(list, chosen) {
    var l = Array.isArray(list) ? list : []
    return Number(chosen) >= 0 && l.some(function(d) { return d && Number(d.index) === Number(chosen) }) ? Number(chosen) : smallestDenom(l)
}

/// A deposit request's reply: {kind: "needs" | "code" | "old", value}. "old": a LEZ Bridge that
/// makes no deposit code yet (no `request`).
export function receiveReply(value) {
    if (value && typeof value === "object" && value.needs)
        return { kind: "needs", value: value }
    if (value && typeof value === "object" && typeof value.request === "string" && value.request.indexOf("logosdep1") === 0)
        return { kind: "code", value: value }
    return { kind: "old", value: value }
}

/// This wallet's receives, from the bridge's `receives()` (no chain read; newest first), not
/// claimed yet: [{id, symbol, amount, account, account_kind, stage, text}]. `stage` is what
/// receive_status last saw ("unknown" before its first call).
export function receivesFrom(value) {
    var rows = value && Array.isArray(value.receives) ? value.receives : Array.isArray(value) ? value : []
    return rows.filter(function(d) { return d && d.id && d.claimed !== true && d.stage !== "claimed" }).map(function(d) {
        var amount = d.denom_text || d.amount_text || (d.denom !== undefined && d.decimals !== undefined ? withDecimals(d.denom, d.decimals) : "")
        return { id: String(d.id), symbol: String(d.symbol || ""), amount: String(amount), account: String(d.account || ""), account_kind: String(d.account_kind || ""),
                 stage: String(d.stage || "unknown"), compare: d.compare && typeof d.compare === "object" ? d.compare : null,
                 deployment: d.deployment && typeof d.deployment === "object" ? d.deployment : null }
    })
}

/// What the installed LEZ Bridge can do, from `config().features` (none: an older pair).
export function bridgeCan(features, what) {
    return Array.isArray(features) && features.indexOf(what) >= 0
}

/// Where one receive stands, from its `receive_status(id)`, in the words the Receive screen, the
/// card's "Arriving from Ethereum" panel and the Receive entry all use: {stage, card (the card
/// row's state), headline (the waiting step's big line), detail (one small line or ""), tone
/// ("wait" | "ready" | "done" | "plain"), claim}. `stage`: "checking" (no answer yet), "waiting"
/// (the code is made, nothing on Ethereum yet), "deposited", "final", "claimable", "claimed".
/// Nothing is promised past what the bridge said: the minutes are its upper bound (whole Sepolia
/// epochs), and once final, "any minute now" (it records a final root about once a minute).
export function receiveProgress(status) {
    var s = status || {}
    var r = function(stage, card, headline, detail, tone, claim) { return { stage: stage, card: card, headline: headline, detail: detail, tone: tone, claim: !!claim } }
    switch (s.stage) {
    case "requested": return r("waiting", "Waiting for your deposit", "Waiting for your deposit…", "", "wait")
    case "deposited": {
        var m = s.final_in_min !== undefined && s.final_in_min !== null && !isNaN(Number(s.final_in_min)) ? Math.ceil(Number(s.final_in_min)) : 20
        var conf = Number(s.confirmations) || 0
        var seen = "Deposit seen on Sepolia" + (conf > 0 ? " · " + conf + (conf === 1 ? " confirmation." : " confirmations.") : ".")
        if (m <= 1)
            return r("deposited", "Deposited · final on Sepolia any minute now", "Any minute now.", seen, "wait")
        return r("deposited", "Deposited · final on Sepolia in up to about " + m + " min", "Final on Sepolia in up to about " + m + " min.", seen, "wait")
    }
    case "final": return r("final", "Final on Sepolia · arriving any minute now", "Any minute now.", "Final on Sepolia; the bridge records it next (about a minute).", "wait")
    case "claimable":
        // Arrived on an older vault whose relay has moved on (`relay: false`): the bridge's words,
        // no Claim (it would be refused).
        if (s.relay === false)
            return r("noclaim", "Arrived · can't be claimed here yet", "Arrived, but it can't be claimed here yet.", String(s.text || ""), "plain")
        return r("claimable", "Arrived · ready to claim", "Arrived: ready to claim.", "", "ready", true)
    case "claimed": {
        var line = "Claimed" + (s.claimed_block ? " in block " + s.claimed_block : "")
        return r("claimed", line, line + ".", "", "done")
    }
    case "unknown":
        // A receive the bridge can't follow (an older build kept no deployment with it): its reason.
        if (s.action === "recover")
            return r("lost", "Can't be followed here", "This receive can't be followed here.", String(s.text || ""), "plain")
    }
    return r("checking", "Checking…", "Checking…", "", "plain")
}

/// Where a receive was made, when that is not the bridge's current vault: "bridge v3", else "".
/// From its receive_status or its receives() row (`deployment: {id, label, current, network}`).
export function receiveWhere(status, row) {
    var d = status && status.deployment && typeof status.deployment === "object" ? status.deployment
        : row && row.deployment && typeof row.deployment === "object" ? row.deployment : null
    return d && d.current === false && (d.label || d.id) ? bridgeLabelOf(d) : ""
}

/// How long a receive claimed while Names was open stays on the card ("Claimed in block N").
export const RECEIVE_CLAIMED_SHOWN_MS = 30 * 60 * 1000

/// The card's "Arriving from Ethereum" rows: {rows: [{id, symbol, amount, account, progress}],
/// hidden}. Arrived first, then those on their way, then the ones claimed in the last 30 min
/// (`claimedAt`: id → ms), then codes nothing was deposited for yet: only the newest two of
/// those unless `showAll` (an unused code stays "requested" for good), `hidden` how many more.
export function receiveRowsShown(list, statuses, claimedAt, now, showAll) {
    var st = statuses || {}, at = claimedAt || {}
    var rank = { claimable: 0, noclaim: 1, final: 1, deposited: 1, claimed: 2, checking: 3, waiting: 3, lost: 3 }
    var rows = (Array.isArray(list) ? list : []).map(function(x, i) { return { row: x, i: i, progress: receiveProgress(st[x.id]) } })
        .filter(function(e) { return e.progress.stage !== "claimed" || (at[e.row.id] && Number(now) - at[e.row.id] < RECEIVE_CLAIMED_SHOWN_MS) })
        .sort(function(a, b) { return rank[a.progress.stage] - rank[b.progress.stage] || a.i - b.i })
    var waiting = 0, hidden = 0
    rows = rows.filter(function(e) {
        if (rank[e.progress.stage] < 3 || showAll) return true
        waiting++
        if (waiting <= 2) return true
        hidden++
        return false
    })
    return { rows: rows.map(function(e) { return { id: e.row.id, symbol: e.row.symbol, amount: e.row.amount, account: e.row.account, account_kind: String(e.row.account_kind || ""), deployment: e.row.deployment || null, progress: e.progress, where: receiveWhere(st[e.row.id], e.row) } }), hidden: hidden }
}

/// The receive that opening "Receive from Ethereum" shows first, or "": the newest one on its way
/// or arrived (deposited, final, claimable), else one whose code was made in this window
/// (`codes`: id → the code) and not deposited yet. Old unused codes never take the screen.
export function receiveInProgress(list, statuses, codes) {
    var rows = Array.isArray(list) ? list : [], st = statuses || {}, made = codes || {}
    var going = rows.filter(function(x) { return ["deposited", "final", "claimable", "noclaim"].indexOf(receiveProgress(st[x.id]).stage) >= 0 })
    if (going.length > 0) return String(going[0].id)
    // The newest code made here (`made_at` kept with it).
    var mine = rows.filter(function(x) { return made[x.id] && ["waiting", "checking"].indexOf(receiveProgress(st[x.id]).stage) >= 0 })
        .sort(function(a, b) { return (Number(made[b.id].made_at) || 0) - (Number(made[a.id].made_at) || 0) })
    return mine.length > 0 ? String(mine[0].id) : ""
}

/// The Receive screen's first line for a receive opened again (its code isn't on the screen):
/// "You have a deposit on its way: 0.1 ETH · final in up to about 14 min".
export function receiveOnItsWay(row, status) {
    if (!row) return ""
    var what = String(row.amount || "") + (row.symbol ? " " + row.symbol : "")
    var p = receiveProgress(status)
    switch (p.stage) {
    case "deposited": return "You have a deposit on its way: " + what + " · " + p.card.replace(/^Deposited · /, "")
    case "final": return "You have a deposit on its way: " + what + " · arriving any minute now"
    case "claimable": case "noclaim": return "Your " + what + " deposit has arrived."
    case "lost": return "Your " + what + " receive can't be followed here."
    case "claimed": return "Your " + what + " deposit is claimed."
    case "waiting": return "Your code for " + what + " is waiting for a deposit."
    }
    return "Your " + what + " deposit: checking…"
}

/// The small line under a receive's state: "Checked just now · next check in 42 s". `polling`: a
/// check is under way; `checkedAt`/`nextAt`: ms (0: never); `failed`: the last check got no answer.
export function receiveCheckLine(polling, checkedAt, nextAt, now, failed) {
    if (polling) return "Checking…"
    // Only a gentle check (minutes away) is announced; a job's quick checks and none at all say nothing.
    var left = Number(nextAt) - Number(now)
    var after = nextAt > 0 && left >= 60000 ? "next check in " + Math.ceil(left / 60000) + " min" : ""
    if (failed) return "Couldn't check just now" + (after ? " · " + after.replace("next check", "next try") : "")
    if (!checkedAt) return after ? after.charAt(0).toUpperCase() + after.slice(1) : ""
    var ago = Math.max(0, Number(now) - Number(checkedAt))
    var when = ago < 15000 ? "just now" : ago < 90000 ? Math.round(ago / 1000) + " s ago" : Math.round(ago / 60000) + " min ago"
    return "Checked " + when + (after ? " · " + after : "")
}

// ── When the bridge things are checked (the owner, 15 Nov: "put a check now button so if they
// ignore it, we ignore it"): when the person asks (Check now), once when a panel or screen comes
// into view, and by itself only in these cases. ──

/// A job that moves only when its status is asked (a burn being approved, sent, a proof being
/// made): every 5 s while it is shown, until it ends.
export const CHECK_JOB_MS = 5000
/// A wait whose answer changes by itself soon (a deposit becoming final): every 2.5 min, only on
/// its own screen, open and in front.
export const CHECK_GENTLE_MS = 150000
/// A settlement the bridge's service runs (rfp-022 NAMES-SEND-BACK.md §4a): every 30 s, only on
/// its own screen, open and in front.
export const CHECK_SETTLE_MS = 30000
/// A private claim's or burn's wait (proved on this computer): checked by itself no more often
/// than this, and only while its own screen is open and in front (Check now asks at once).
export const PRIVATE_CHECK_MS = 30000

/// How a receive is checked by itself, from its receive_status: "gentle" while it becomes final on
/// Sepolia (deposited, final), else "none" (Check now, and once on view).
export function receiveAutoMode(status) {
    var stage = status && status.stage
    return stage === "deposited" || stage === "final" ? "gentle" : "none"
}

/// How a send-back is checked by itself, from its send_back_status: "job" while the burn is being
/// approved or sent, or the proof made (each check moves it: the bridge hands an approved burn to
/// the relay only when asked); "at" with `at` (ms) when its releasable time is known; "gentle"
/// while the endpoint is busy; "none" while it waits on the operator's update, the seal, or the
/// person (Check now).
export function sendBackAutoMode(status) {
    var s = status || {}
    if (s.busy === true) return { mode: "gentle" }
    if (settleRunning(s)) return { mode: "settle" }
    // From a private account the burn is proved on this computer first (about 10 minutes): its
    // wait is checked at most every 30 s, on its own screen, never the 5 s job pace.
    if (sendBackIsPrivate(s) && ["planned", "approve", "burning"].indexOf(String(s.stage)) >= 0) return { mode: "private" }
    switch (s.stage) {
    case "approve": return { mode: s.note ? "none" : "job" }
    case "burning": case "proving": return { mode: "job" }
    case "wrapped": return s.releasable_at ? { mode: "at", at: Number(s.releasable_at) * 1000 + 5000 } : { mode: "none" }
    }
    return { mode: "none" }
}

/// When the next check by itself is due (ms), or 0 for none. `s`: {now, visible (a bridge panel or
/// screen shows), frontmost (Basecamp is in front), screen ("card" | "receive" | "sendback"),
/// items: [{mode, at, focused (the one its screen shows)}]}. Jobs go on while shown, in front or
/// not; everything else only in front, and only on the item's own screen.
export function bridgeNextCheck(s) {
    var st = s || {}
    if (!st.visible) return 0
    var now = Number(st.now) || 0
    var due = 0
    var take = function(t) { if (t > 0 && (due === 0 || t < due)) due = t }
    ;(st.items || []).forEach(function(it) {
        var m = it && it.mode
        if (m === "job") take(now + CHECK_JOB_MS)
        if (!st.frontmost || st.screen === "card" || !it.focused) return
        if (m === "gentle") take(now + CHECK_GENTLE_MS)
        if (m === "settle") take(now + CHECK_SETTLE_MS)
        if (m === "private") take(now + PRIVATE_CHECK_MS)
        if (m === "at" && Number(it.at) > now) take(Number(it.at))
    })
    return due
}

/// The bridge a receive row is on, as a short key ("v5"), from its deployment ({id, label}: the
/// bridge's receives()) or a label ("bridge v5"); "" when it names none.
export function receiveBridgeKey(deployment) {
    var d = deployment
    var texts = d && typeof d === "object" ? [d.label, d.id] : [d]
    for (var i = 0; i < texts.length; i++) {
        var m = /(?:^|[^a-z0-9])v([0-9]+)(?![0-9])/i.exec(String(texts[i] || ""))
        if (m) return "v" + m[1]
    }
    return ""
}

/// Where a claimed receive's tokens are now, from the card's account blocks (bridgeNetRows):
/// "CCVd76…pKnk now holds 0.1 ETH." or, before the network is read again, where to look.
/// `deployment` (the row's own, from receives(); or a label such as "bridge v5"): the balance on
/// THAT bridge only. A v5 claim once said "now holds 0.01 wETH" from v6's row while the account
/// held 1.01 on v5 (2026-11-18). Without one (an older bridge), as before: a row that holds
/// something (the first was v2's 0 wETH after a v4 claim on the M2, 15 Nov), else the first.
export function receiveBalanceLine(blocks, account, symbol, deployment, readAt, claimedAtMs) {
    var id = String(account || "").replace(/^Public\//, "")
    // A read made before the claim (`readAt`, seconds, the bridge network read's `read_at`) can't
    // say what the account holds now: only a read after it may (names-stall-3 review).
    if (claimedAtMs && !(Number(readAt) * 1000 >= Number(claimedAtMs)))
        return "The balance of " + idShort(id) + " shows on the Wallet card once the network is read again."
    var block = (Array.isArray(blocks) ? blocks : []).filter(function(b) { return String(b.account || "").replace(/^Public\//, "") === id })[0]
    // The wrapped token keeps the symbol or puts a "w" before it (ETH arrives as wETH).
    var all = block && Array.isArray(block.assets) ? block.assets.filter(function(a) { return a.symbol === symbol || a.symbol === "w" + symbol }) : []
    var key = receiveBridgeKey(deployment)
    var named = deployment && typeof deployment === "object" ? String(deployment.id || deployment.label || "") : String(deployment || "")
    var asset = null
    if (named !== "") {
        // A bridge added from its code ("added-…") names no version: only an unlabelled single row
        // can be its, never another bridge's balance.
        var ofBridge = key === "" ? [] : all.filter(function(a) { return receiveBridgeKey(a.bridgeLabel || "") === key || receiveBridgeKey(String(a.name || "").split("· ").pop()) === key })
        // One bridge only, unlabelled: it is the row's (a wallet with one bridge shows no label).
        if (ofBridge.length === 0 && all.length === 1 && !all[0].bridgeLabel && String(all[0].name || "").indexOf("· ") < 0)
            ofBridge = all
        asset = ofBridge[0] || null
    } else {
        var held = all.filter(function(a) { return !/^0(\.0*)?$/.test(String(a.amount || "0")) })
        asset = held[0] || all[0] || null
    }
    if (asset) return idShort(id) + " now holds " + asset.amount + " " + asset.symbol + "."
    return "The balance of " + idShort(id) + " shows on the Wallet card once the network is read again."
}

/// The Receive screen's steps: [{key, n, total, title, short, state, line}]. `s`: {stage ("choose" |
/// "asking" | "needs" | "code", or a receive's progress stage: "waiting" | "checking" |
/// "deposited" | "final" | "claimable" | "claimed"), needs, extras (first-time questions seen),
/// claimedBlock}. Amount, the first-time questions, Deposit, Wait, Claim: once the deposit is seen
/// the deposit step is done by itself ("Deposited") and the wait is the step ("Waiting for
/// Ethereum"); then Claim ("Arrived"); then all done ("Claimed in block N").
export function receiveSteps(s) {
    var st = s || {}
    var extras = (st.extras || []).map(needsStep)
    var needs = needsStep(st.needs)
    if (needs && extras.indexOf(needs) < 0)
        extras = extras.concat([needs])
    var keys = ["choose"].concat(extras, ["deposit", "wait", "claim"])
    var titles = { choose: "Choose the amount and account", connect: "Let the bridge see this account", public_account: "Give the bridge this account",
                   private_account: "Give the bridge this account", secret: "Allow the bridge's deposit keys",
                   deposit: "Deposit on the page", wait: "Waiting for Ethereum",
                   claim: st.stage === "claimable" ? "Arrived: claim it" : st.stage === "noclaim" ? "Arrived" : st.stage === "claimed" ? "Claimed" : "Claim" }
    var now = st.stage === "code" || st.stage === "waiting" || st.stage === "checking" || st.stage === "lost" ? "deposit" : st.stage === "deposited" || st.stage === "final" ? "wait"
        : st.stage === "claimable" || st.stage === "noclaim" ? "claim" : st.stage === "needs" ? (needs || "choose") : "choose"
    var at = st.stage === "claimed" ? keys.length : keys.indexOf(now)
    return keys.map(function(k, i) {
        var state = i < at ? "done" : i === at ? "now" : "later"
        var title = k === "deposit" && state === "done" ? "Deposited" : titles[k] || k
        return { key: k, n: i + 1, total: keys.length, title: title, short: stepShort(k, state), state: state, line: "" }
    })
}

// ── The LEZ Bridge setup, one state machine for the claim screen, Receive and the LEZ 0.4 card ──

/// What the bridge needs before Claim or Receive can go on, the same on every entry point:
/// {state, line, button ("Install" | "Update" | "Open Settings" | "Working…" | ""), action}. `s`:
/// {answers (the module answered config: true/false/null), notLoaded (its last config call found
/// it not loaded), config (its config() answer: older than the expected build by bridgeBehind;
/// without it, `features` lacking "receives"), stuck (timed out twice), stale (its last reply was
/// to an old token), features, install (the apps.install handoff under way: {phase, line, update}
/// or null), done (the line shown once after a setup step finished, or "")}.
export function bridgeSetupState(s) {
    var st = s || {}
    var t = function(state, line, button, action) { return { state: state, line: line, button: button || "", action: action || "" } }
    var unload = "Settings → Module Inspector → LEZ Bridge → Unload. Then close the Names tab and open Names again."
    if (st.install) {
        var p = st.install.phase
        if (p === "asking")
            return t("busy", st.install.line || "Opening App Manager…", "Working…", "")
        if (p === "opened" || p === "reopen")
            return t("reopen", st.install.line || "Opened App Manager for LEZ Bridge. Install or update it there, then close the Names tab and open Names again.")
        if (p === "unload")
            return t("unload", "Last step: " + unload, "Open Settings", "settings")
        if (p === "note")
            return t("manual", st.install.line || "Open App Manager in Basecamp to install LEZ Bridge.", st.install.update ? "Update" : "Install", st.install.update ? "update" : "install")
        if (p === "failed")
            return t("failed", st.install.line || "Couldn't open App Manager.", "Install", "install")
    }
    // A reply to an old token (the bridge was reloaded under Names): only a reopen reconnects.
    if (st.answers === false && st.stale)
        return t("stale", "Close the Names tab and open Names again to reconnect to the bridge.")
    // Timed out twice in a row: a deadlocked module needs Unload.
    if (st.answers === false && st.stuck)
        return t("stuck", "The LEZ Bridge doesn't answer. " + unload, "Open Settings", "settings")
    // Not loaded or not answering: offer Install via App Manager and mention reopening Names.
    if (st.answers === false)
        return t("install", "The LEZ Bridge isn't running or isn't installed. Install it in App Manager, or if it's already installed, close the Names tab and open Names again.", "Install", "install")
    if (st.answers !== true) return t("", "")
    var behind = st.config ? bridgeBehind(st.config) : !bridgeCan(st.features, "receives")
    if (behind)
        return t("update", "A newer LEZ Bridge is available. Update it in App Manager, then unload the old one and reopen Names.", "Update", "update")
    // Once, where the person lands after a setup step finished: "LEZ Bridge updated." (`done`).
    return st.done ? t("done", String(st.done)) : t("", "")
}

// ── What's new: three lines at the top of Settings after an update (change them with each build) ──
export const WHATS_NEW = [
    "Refresh, and registering a name, now read what your account holds at that moment.",
    "\"Updated\" in the Wallet says when the balances shown were read.",
    "Receive an NFT: paste the link the sender gives you, in Collectibles. Nothing else to fill in.",
]

/// Receive from Ethereum, the deposit step: what to do, in order (owner, 2026-11-16: "this page
/// doesnt tell me what to do next"). The words to check are shown under step 2.
export const RECEIVE_DEPOSIT_STEPS = [
    "Copy the link and open it in the browser with your Ethereum wallet.",
    "Check the page shows these four words. If they differ, stop.",
    "Deposit there, then come back here and press Check now."
]
/// Wei (decimal text) as ETH with at most 4 decimals, rounded down, trailing zeros dropped:
/// "4885795182198553171" → "4.8857"; under 0.0001 but not zero → "less than 0.0001".
export function ethAtMost4(wei) {
    var w = String(wei || "0").replace(/^0+/, "")
    if (w === "") return "0"
    var padded = w.length <= 18 ? "0".repeat(19 - w.length) + w : w
    var whole = padded.slice(0, padded.length - 18)
    var frac = padded.slice(padded.length - 18, padded.length - 14).replace(/0+$/, "")
    if (whole.replace(/^0+/, "") === "" && frac === "") return "less than 0.0001"
    return grouped(whole.replace(/^0+(?=\d)/, "")) + (frac !== "" ? "." + frac : "")
}

/// What a receiving account shows of its past (the LEZ Bridge's `history` on a pasted or remembered
/// address: transactions SENT from it and its balance; owner, 2026-11-16): {kind ("" quiet,
/// "caution", "unknown"), text}. A warning, never a block. It can't see an account that only
/// received and was emptied by someone else, so it never calls an account new or unused.
export function historyLine(h) {
    if (!h || typeof h !== "object")
        return { kind: "", text: "" }
    if (h.checked !== true)
        return { kind: "unknown", text: "Couldn't check this account's history." }
    var sent = Number(h.sent || 0)
    var holds = String(h.balance || "0").replace(/^0+/, "") !== ""
    if (sent === 0 && !holds)
        return { kind: "", text: "Nothing has been sent from this account and it holds nothing." }
    var parts = []
    if (sent > 0) parts.push(sent + (sent === 1 ? " transaction sent" : " transactions sent"))
    if (holds) parts.push("holds " + ethAtMost4(String(h.balance || "0")) + " ETH")
    return { kind: "caution", text: "This account has been used before (" + parts.join(" / ") + "). Anyone can see its history. For privacy, add a new account in your wallet and use that one. Or carry on: it's your choice." }
}

/// An optional hint on the step that asks where to send (owner, 2026-11-16): privacy is the
/// person's choice, so it suggests and never asks.
export const SEND_BACK_PRIVATE_HINT = "Want it private? In your Ethereum wallet, add a new account and use that one. It needs no ETH: the bridge pays the gas."
/// Bridge to Ethereum, releasable by hand: the link, then Release on the page.
export const SEND_BACK_RELEASE_STEPS = [
    "Copy the link and open it in the browser with your Ethereum wallet.",
    "Press Release there. Your Ethereum wallet pays a little Sepolia ETH for gas."
]
/// Finishing needs no service of ours (the vault's `release` takes any sender), and what sending it
/// yourself costs in privacy (rfp-022 docs/privacy-m5/release-relayer.md). Under the release steps
/// and beside the settlement service's consent sentence.
export const SEND_BACK_FINISH_YOURSELF = "You can finish this yourself, without the bridge's service: anyone can send the release to the vault, and the money still goes only to your address. Sending it from your own Ethereum address links that address to this send-back; a relayer avoids that."
/// Numbered lines: ["1. …", "2. …"].
export function numbered(lines) {
    return (Array.isArray(lines) ? lines : []).map(function(l, i) { return String(i + 1) + ". " + String(l) })
}

// ── Settings → Backup ──

/// The one line of backup state: "Last backup: never" / "Last backup: 14 Nov, 19:50 · both wallets".
export function backupLastLine(last, clock) {
    if (!last || !last.at)
        return "Last backup: never"
    var nets = Array.isArray(last.networks) ? last.networks : []
    var what = nets.length >= 2 ? "both wallets" : nets[0] === "lez-0.4" ? "the LEZ 0.4 wallet" : "the LEZ 0.3 wallet"
    return "Last backup: " + clock(Number(last.at)) + " · " + what
}

/// The compare step on Receive. With the bridge's four words (`compare.words`): check them on
/// the page; with an older bridge: the commitment's first and last digits, as before.
export function compareLine(compare) {
    if (!compare)
        return ""
    if (Array.isArray(compare.words) && compare.words.length > 0)
        return "Check the page shows these four words. If they differ, stop."
    return "The page must show a commitment starting " + compare.first + " and ending " + compare.last + "."
}
/// The four words, large: "maple · tiger · seven · lamp" (as the module returns them, never made here).
export function compareWords(compare) {
    if (!compare || !Array.isArray(compare.words) || compare.words.length === 0)
        return ""
    return compare.words_text ? String(compare.words_text) : compare.words.map(String).join(" · ")
}
/// Under Details when the words are shown: the commitment's digits too.
export function compareDigitsDetail(compare) {
    return compare && Array.isArray(compare.words) && compare.words.length > 0 && compare.first ? "Commitment starts " + compare.first + " and ends " + compare.last + "." : ""
}

// ── A new wallet's recovery phrase, not confirmed as written down ──
// Kept in the app settings as {wallet folder: when it was made, in ms}: never the phrase, nor
// anything made from it. Written before the wallet is made, so quitting (or a crash, or an answer
// that never came) while the phrase shows is still known when Names opens again.

export const PHRASE_PENDING_KEY = "phrase_not_confirmed"
/// How long a wallet can take to be made (the module stops it after 3 minutes), with room.
export const PHRASE_MAKING_MS = 600000

/// The folders kept, from the setting's text; none when there is none or it doesn't read.
export function phrasePendingRead(text) {
    var out = {}
    try {
        var all = JSON.parse(String(text || "{}"))
        if (all && typeof all === "object" && !Array.isArray(all))
            Object.keys(all).forEach(function(dir) { if (dir !== "" && Number(all[dir]) > 0) out[dir] = Number(all[dir]) })
    } catch (e) {}
    return out
}

/// The setting's text ("" removes it, when no folder is left).
export function phrasePendingText(all) {
    return Object.keys(all).length > 0 ? JSON.stringify(all) : ""
}

/// `all` with folder `dir` added, `at` its time: the last press, so a second try gets its full time.
export function phrasePendingWith(all, dir, at) {
    var out = Object.assign({}, all)
    if (dir)
        out[dir] = Number(at)
    return out
}

/// `all` without the folders `dirs`.
export function phrasePendingWithout(all, dirs) {
    var out = {}
    Object.keys(all).forEach(function(dir) { if (dirs.indexOf(dir) < 0) out[dir] = all[dir] })
    return out
}

/// The folder `status` (cli_status) says has no wallet although one was being made there, or "":
/// making it failed, so a wallet that comes there later must not be told it is unconfirmed. Not
/// while it may still be being made.
export function phraseNeverMade(all, status, now) {
    var dir = noWalletSaid(status) && status.wallet_dir ? String(status.wallet_dir) : ""
    return dir !== "" && all[dir] && now - all[dir] > PHRASE_MAKING_MS ? dir : ""
}

/// The wallet folders a backup just made (backup_make) holds for sure: it opened again with the
/// password and that folder's files are the wallet's own.
export function backupHolds(made) {
    var check = made && made.check && made.check.opens === true && Array.isArray(made.check.networks) ? made.check.networks : []
    var good = check.filter(function(n) { return n.matches === true && n.checked !== false && Array.isArray(n.accounts) && n.accounts.length > 0 }).map(function(n) { return n.id })
    return (made && Array.isArray(made.folders) ? made.folders : []).filter(function(f) { return f.folder && good.indexOf(f.id) >= 0 }).map(function(f) { return String(f.folder) })
}

/// The Wallet's notice for the wallet in use: {title, text, backup}, or null when its phrase was
/// confirmed, or nothing is known of it (a wallet from before this was kept, or not made here).
/// `home`: a backup file takes in Home's wallets only, so another zone's isn't offered one.
export function phraseNotice(all, status, home) {
    if (!status || status.wallet !== true || status.old_wallet === true || !status.wallet_dir || !all[String(status.wallet_dir)])
        return null
    var once = "The phrase is shown only once, when a wallet is made. Names doesn't keep it and can't show it again. "
    return home
        ? { title: "You haven't confirmed that you wrote down this wallet's recovery phrase.", backup: true,
            text: once + "If you don't have it, make a backup file now and keep a copy off this computer. The file and its password bring this wallet back, on another computer too. With neither, losing this computer means losing this wallet." }
        : { title: "You haven't confirmed that you wrote down this zone's recovery phrase.", backup: false,
            text: once + "A backup file doesn't hold this zone's wallet. If you don't have the phrase, losing this computer means losing this wallet, so don't keep anything in it that you can't lose." }
}

/// Which wallet folders went into a backup, in one line: "From /Users/you/.lee/wallet (LEZ 0.3)".
export function backupFoldersLine(folders) {
    var list = Array.isArray(folders) ? folders : []
    if (list.length === 0)
        return ""
    return "From " + list.map(function(f) { return f.folder + " (" + (f.id === "lez-0.4" ? "LEZ 0.4" : "LEZ 0.3") + ")" }).join(" and ") + "."
}

/// UTF-8 bytes of `text`.
export function utf8Length(text) {
    return unescape(encodeURIComponent(String(text || ""))).length
}

/// How many more bytes an entry takes: 512 is the most (pictures have a limit of their own).
export function bytesLeft(text) { return 512 - utf8Length(text) }
export function bytesLeftLine(text) {
    var left = bytesLeft(text)
    return left < 0 ? "Too long by " + -left + "." : left < 100 ? left + " left." : ""
}

/// Why `changes` don't fit with the entries a name already has, or "". A name's sealed profile is
/// 12 KiB; about 1,500 bytes of it are its keys and the seal.
export function profileOver(texts, changes) {
    var all = Object.assign({}, texts, changes), used = 0, count = 0
    for (var key in all)
        if (all[key] !== "" && all[key] !== null && all[key] !== undefined) { used += key.length + utf8Length(all[key]) + 8; count++ }
    if (count > 16) return "A name holds at most 16 entries: remove one under More first."
    if (used > 10750) return "That's more than a name holds: remove the banner, the picture or an entry under More."
    return ""
}

/// A colour as a person types it (`ccff00`, `#CF0`) as `#ccff00`; "" for none, null when it isn't one.
export function colourTyped(text) {
    var hex = String(text === undefined || text === null ? "" : text).trim().replace(/^#/, "").toLowerCase()
    if (hex === "") return ""
    if (/^[0-9a-f]{3}$/.test(hex)) hex = hex.replace(/./g, "$&$&")
    return /^[0-9a-f]{6}$/.test(hex) ? "#" + hex : null
}

/// The names this wallet can edit, each once, the main one first; not those still registering.
export function editableNames(main, mine, cli) {
    var out = main ? [main] : []
    ;(mine || []).concat(cli || []).forEach(function(n) {
        if (n && n.name && !n.registering && !n.failed && !n.lapsed && out.indexOf(n.name) < 0) out.push(n.name)
    })
    return out.slice(0, 12)
}

/// A path from a file dialog (`file:///Users/you/Names%20Wallet%20Backups/x`) as a plain path.
export function dialogPath(url) {
    var text = String(url || "").replace(/^file:\/\//, "")
    try { return decodeURIComponent(text) } catch (e) { return text }
}

/// Default file URL for saving a new wallet's recovery phrase, without double slashes (#14).
export function phraseDefaultFile(folder) {
    var base = String(folder === null || folder === undefined ? "" : folder).trim().replace(/\/+$/, "")
    return base === "" ? "" : base + "/names-wallet-recovery-phrase.txt"
}

/// The line that shows only when true: accounts no recovery phrase brings back.
export function backupUncoveredLine(status) {
    var nets = status && Array.isArray(status.networks) ? status.networks : []
    var n = nets.reduce(function(sum, x) { return sum + (Number(x.uncovered) || 0) }, 0)
    if (n === 0)
        return ""
    return "This wallet has " + n + (n === 1 ? " account" : " accounts") + " your recovery phrase doesn't cover. A backup file is the only way to recover " + (n === 1 ? "it." : "them.")
}

/// The password's hint line: {text, ok}. At least `min` characters; the two must match.
export function backupPasswordHint(first, second, min) {
    var a = String(first || ""), b = String(second || ""), m = Number(min) || 10
    if (a.length === 0) return { text: "At least " + m + " characters. If you forget it, the backup can't be opened.", ok: false }
    if (a.length < m) return { text: "Too short: at least " + m + " characters.", ok: false }
    if (b.length > 0 && a !== b) return { text: "The two don't match.", ok: false }
    if (b.length === 0) return { text: "Type it again below.", ok: false }
    return { text: a.length >= 16 ? "Strong. If you forget it, the backup can't be opened." : "OK; longer is stronger. If you forget it, the backup can't be opened.", ok: true }
}

/// The networks to back up: "this" (the one in use) or "both", as the module takes them. Not
/// read yet, or unclear whether there is a wallet: it goes in.
export function backupNetworks(which, inUse, status) {
    var nets = status && Array.isArray(status.networks) ? status.networks : []
    var may = nets.filter(function(n) { return n.has_wallet !== false }).map(function(n) { return n.id })
    var want = which === "both" ? ["lez-0.3", "lez-0.4"] : [inUse]
    return want.filter(function(id) { return nets.length === 0 || may.indexOf(id) >= 0 }).join(",")
}

/// What Step 1 of a backup says: {choice, text}. The choice only when there are two wallets; with
/// one, which it is; until that is read, that every one found goes in.
export function backupWhat(status) {
    var nets = status && Array.isArray(status.networks) ? status.networks : []
    var have = nets.filter(function(n) { return n.has_wallet === true }).map(function(n) { return n.id })
    if (have.length >= 2)
        return { choice: true, text: "" }
    if (nets.length === 0 || nets.some(function(n) { return typeof n.has_wallet !== "boolean" }))
        return { choice: false, text: "Your LEZ 0.3 and LEZ 0.4 wallets both go in, if you have both." }
    return { choice: false, text: have.length === 1 ? "Your " + backupNetName(have[0]) + " wallet." : "There is no wallet here to back up yet." }
}
function backupNetName(id) {
    return id === "lez-0.4" ? "LEZ 0.4" : "LEZ 0.3"
}

/// After a backup: "Backup checked: it opens with your password and holds your LEZ 0.4 wallet, with
/// its 4 accounts." (a new wallet has several, so the wallet is said first).
export function backupCheckedLine(check) {
    var nets = check && Array.isArray(check.networks) ? check.networks : []
    var n = nets.reduce(function(sum, x) { return sum + (Array.isArray(x.accounts) ? x.accounts.length : 0) }, 0)
    var same = nets.length > 0 && nets.every(function(x) { return x.matches === true })
    if (!check || check.opens !== true)
        return { text: "The backup didn't open again. Make another one.", ok: false }
    if (nets.length === 0 || nets.some(function(x) { return x.checked === false }))
        return { text: "The backup opens, but it couldn't be compared with the wallet here. Make another one to be sure.", ok: false }
    if (!same)
        return { text: "The backup opens, but its files differ from the wallet now (it keeps syncing). Make another one to be sure.", ok: false }
    return { text: "Backup checked: it opens with your password and holds " + (nets.length > 1 ? "both your wallets, with their " + n + " accounts." : "your " + backupNetName(nets[0].id) + " wallet, with its " + (n === 1 ? "one account." : n + " accounts.")), ok: true }
}

// ── Send back to Ethereum (rfp-022 modules/NAMES-SEND-BACK.md): wrapped tokens in a public
// account on bridge v4 burned, then released on Ethereum to an address the person connects on
// the bridge page. The bridge module keeps everything; these only say it in words. ──

/// The denominations of the bridged tokens on v4, base units, by the symbol the card shows, for
/// when the bridge's registry can't be read.
export const SEND_BACK_FALLBACK = {
    wETH: { symbol: "ETH", decimals: 18, denoms: ["10000000000000000", "100000000000000000", "1000000000000000000"] },
    dUSDC: { symbol: "dUSDC", decimals: 6, denoms: ["100000000", "1000000000", "10000000000"] }
}

/// Whether a card asset row (bridgeNetRows) can be sent back: wrapped on bridge v4 (the vault
/// that releases by proof), at least its smallest denomination held. Never offered otherwise, so
/// no button is dead.
/// `chosen` ({program, release}: the LEZ Bridge's config().deployment, the bridge new send-backs use,
/// built in or added in Settings → Bridge): only a balance on that bridge is offered, since a
/// send-back is planned on it; without it (an older bridge) the built-in v4 and v5.
/// `chosen.tokens` (bridgeTokens of the chosen bridge, docs ERC20-PATH.md): any token it lists is
/// offered, found by definition or Ethereum address; without it, the fixed wETH and dUSDC.
export function sendBackOffer(asset, chosen) {
    if (!asset) return false
    if (chosen && chosen.program) {
        if (asset.bridge !== chosen.program || chosen.release !== "proof") return false
    } else if (BURN_BRIDGE_PROGRAMS.indexOf(asset.bridge) < 0) return false
    var known = sendBackKnown(asset, chosen && chosen.tokens)
    return !!known && known.denoms.length > 0 && atLeast(String(asset.base || "0"), smallestValue(known.denoms))
}

/// The amounts to offer for `asset` (a card asset row): one button per denomination the account
/// holds at least once, from the bridge's `registry()` when it lists the token (`value` in base
/// units), else SEND_BACK_FALLBACK. [{index, text, value}] in the registry's order.
export function sendBackAmounts(registry, asset, tokens) {
    if (!asset) return []
    var known = sendBackKnown(asset, tokens)
    if (!known) return []
    var listed = registry && Array.isArray(registry.tokens) ? registry.tokens.filter(function(t) {
        return t && Array.isArray(t.denoms) && (known.ethToken ? sameAddress(t.eth_token, known.ethToken) : t.symbol === known.symbol)
    })[0] : null
    var denoms = listed ? listed.denoms.map(function(d, i) { return { index: d.index !== undefined ? Number(d.index) : i, value: String(d.value || "") } })
        .filter(function(d) { return /^[0-9]+$/.test(d.value) }) : []
    if (denoms.length === 0)
        denoms = known.denoms.map(function(d) { return { index: d.index, value: String(d.value) } })
    return denoms.filter(function(d) { return /^[0-9]+$/.test(d.value) && (asset.anyAmount === true || atLeast(String(asset.base || "0"), d.value)) })
        .map(function(d) { return { index: d.index, value: d.value, text: withDecimals(d.value, known.decimals) } })
}

/// Whether the bridge network's balances were read before a claim seen less than `withinMs` ago
/// (`claimedAt`: receive id → ms): then the card asks for a read made now, again shortly.
export function bridgeReadBeforeClaims(readAt, claimedAt, nowMs, withinMs) {
    var at = Number(readAt) * 1000
    var claims = claimedAt && typeof claimedAt === "object" ? Object.keys(claimedAt).map(function(k) { return Number(claimedAt[k]) }) : []
    return claims.some(function(c) { return c > 0 && nowMs - c < (withinMs || 120000) && !(at >= c) })
}

/// The denomination index the bridge's registry, as read just now, gives the amount `value` (base
/// units) of `asset`, or -1 when it no longer lists it: what Bridge to Ethereum submits is then
/// the amount it shows, or nothing. The token is found the way sendBackAmounts finds it (names-erc20:
/// sendBackKnown with the chosen bridge's `tokens`, by definition, then Ethereum address; the
/// registry row by that address), so an ERC-20 is checked like wETH (merge wallet-1119).
export function sendBackIndexFor(registry, asset, value, tokens) {
    if (!asset || !registry || !Array.isArray(registry.tokens)) return -1
    var known = sendBackKnown(asset, tokens)
    if (!known) return -1
    var listed = registry.tokens.filter(function(t) {
        return t && Array.isArray(t.denoms) && (known.ethToken ? sameAddress(t.eth_token, known.ethToken) : t.symbol === known.symbol)
    })[0]
    if (!listed) return -1
    var found = -1
    listed.denoms.forEach(function(d, i) {
        if (found < 0 && String(d && d.value || "") === String(value))
            found = d.index !== undefined ? Number(d.index) : i
    })
    return found
}

/// Whether Bridge to Ethereum's "Change" link shows: whenever there is anything else to choose
/// (another amount, or another account, public or private).
export function sendBackChangeShown(amounts, sources, privateSources) {
    var n = function(l) { return Array.isArray(l) ? l.length : 0 }
    return n(amounts) > 1 || n(sources) + n(privateSources) > 1
}

/// The bridge module's symbol for a card symbol: wETH → ETH (what `send_back_plan` takes). With
/// the chosen bridge's `tokens`, any token it lists by its card symbol.
export function sendBackSymbol(symbol, tokens) {
    var card = String(symbol || "")
    var listed = (Array.isArray(tokens) ? tokens : []).filter(function(t) { return t.card === card })[0]
    if (listed) return listed.symbol
    var known = SEND_BACK_FALLBACK[card]
    return known ? known.symbol : card
}

/// A pasted withdraw-to code, cleaned: the `logoswd1…` part of a bare code, a link or text around
/// it (chat apps add spaces and line breaks), lowercase. "" when there is none.
export function sendBackCode(text) {
    var t = String(text || "").replace(/\s+/g, "")
    var m = /(logoswd1[02-9ac-hj-np-z]+)/i.exec(t)
    return m ? m[1].toLowerCase() : ""
}

/// A pasted Ethereum address for Bridge to Ethereum (the route without the bridge page): `0x` and
/// 40 hex digits, its case kept (the bridge checks the EIP-55 checksum, which lives in the case),
/// else "".
export function sendBackAddress(text) {
    var t = String(text || "").replace(/[\s\u200b\u200c\u200d\ufeff]+/g, "")
    var at = t.lastIndexOf("#")
    if (at >= 0)
        t = t.substr(at + 1)
    return /^0[xX][0-9a-fA-F]{40}$/.test(t) ? "0x" + t.substr(2) : ""
}
/// An address in two halves, to read back before approving: ["0x68B5…(20)", "…(22)"].
export function addressHalves(address) {
    var a = String(address || "")
    return a.length === 42 ? [a.substr(0, 22), a.substr(22)] : [a, ""]
}

/// A refused withdraw-to code, as a title: the bridge's `error.code` (`bad_code:<why>`,
/// `other_chain`, `other_vault`).
export function sendBackCodeTitle(code) {
    var c = String(code || "")
    if (c === "other_chain") return "This code is for another chain"
    if (c === "other_vault") return "This code is for another bridge vault"
    if (c.indexOf("bad_code") === 0) return "That is not a usable code"
    if (c.indexOf("bad_address") === 0) return "That address can't be used"
    return "The code was refused"
}

/// `HH:MM` of a time in seconds, on this computer's clock.
export function clockShown(seconds) {
    var d = new Date(Number(seconds) * 1000)
    var two = function(n) { return (n < 10 ? "0" : "") + n }
    return two(d.getHours()) + ":" + two(d.getMinutes())
}

/// Where one send-back stands, from its `send_back_status(id)` (or a `send_backs()` row): {stage,
/// headline (the big line; the wait itself while waiting), card (the card row's state), detail,
/// tone ("wait" | "ready" | "done" | "plain"), action ("" | "burn" | "prove" | "seal" |
/// "release")}. `clock`: seconds → "14:32" (clockShown). Times are only the bridge's: the update on
/// Ethereum has none (the operator posts it by hand today), the proof and the wrapper SEND_BACK_TIMES,
/// the release at the vault's own `releasable_at`. tone "problem": something went wrong that the
/// person should look at (shown red, StatusLine "problem").
/// The send-back's times, said in one place: the burn's block, the release proof on this computer,
/// and the proof's Ethereum wrapper once it is run.
export const SEND_BACK_TIMES = { burn: "about 15 s", proof: "about 20 s", wrap: "about 3 min" }
/// What is done by hand today, said once (under the send-back's panel while it waits on it).
export const SEND_BACK_BY_HAND = "Today the bridge's operator posts the update to Ethereum and runs the proof's wrapper by hand, so these waits can take from minutes to hours."
/// The stages that wait on those hand steps.
export function sendBackByHand(stage) {
    return stage === "burned" || stage === "proved"
}
/// Its words for that stage: before the update only the update is by hand (the bridge's service,
/// when offered, makes and wraps the proof once Ethereum has recorded the burn).
export function sendBackByHandLine(stage) {
    return stage === "burned" ? "Today the bridge's operator posts the update to Ethereum by hand, so this wait can take from minutes to hours." : SEND_BACK_BY_HAND
}
export function sendBackProgress(status, nowSeconds, clock) {
    var p = sendBackProgressPlain(status, nowSeconds, clock)
    var s = status || {}
    var at = clock || clockShown
    // The bridge's settlement service (§4a): while it runs, its stage is the headline; while it
    // is offered, "Finish on Ethereum" is the one action and the by-hand path goes behind More.
    if (s.stage !== "released" && settleRunning(s)) {
        var line = settleLine(s.settle, at)
        return { stage: "settling", card: "Finishing on Ethereum · " + line.replace(/\.$/, "").replace(/ \(about [^)]*\)/, ""), headline: line,
                 detail: s.settle_note ? String(s.settle_note) : "", tone: "wait", action: "", more: "" }
    }
    p.more = ""
    if (settleOffered(s) && s.settle_offer.prove_first === true && s.stage === "recorded" && p.action === "prove") {
        // The LEZ Bridge here makes the proof itself first (its local proof helper is set): the
        // service refuses Finish until then, so "Make the proof" stays the one action.
        p.card = "Recorded on Ethereum · make the proof"
        p.headline = "Recorded on Ethereum. Next: make the proof here, then finish it on Ethereum."
    } else if (settleOffered(s)) {
        p.more = p.action
        p.action = "settle"
        if (s.stage === "recorded") { p.card = "Recorded on Ethereum · finish it"; p.headline = "Recorded on Ethereum: finish it on Ethereum." }
        if (s.stage === "proved") { p.card = "Proof made · finish it"; p.headline = "Proof made. Next: finish it on Ethereum." ; p.detail = "" }
    }
    if (s.settle && s.settle.stage === "failed" && s.stage !== "released") {
        p.headline = "The bridge's service couldn't finish it."
        p.detail = s.settle.error ? String(s.settle.error) : ""
        p.tone = "problem"
    }
    if (s.stage === "released" && s.released_tx)
        p.detail = "Sepolia transaction " + String(s.released_tx) + "."
    return p
}

/// What the person reads before the exit secret goes to the bridge's settlement service, verbatim
/// (rfp-022 NAMES-SEND-BACK.md §4a, the module's SETTLE_CONSENT).
export const SETTLE_CONSENT = "This wallet has no proof helper, so the bridge's service will make the proof: it learns which burn pays which Ethereum address."
/// The settlement service's stages in words (§4a).
export const SETTLE_WORDS = {
    queued: "Waiting its turn on the bridge's machine.",
    proving: "Making the release proof (about 20 s).",
    wrapping: "Wrapping the proof for Ethereum (about 4 min).",
    releasable_at: "Waiting for the vault's delay.",
    releasing: "Sending the release on Ethereum."
}
/// Whether the bridge's service is finishing this send-back now.
export function settleRunning(status) {
    var s = status || {}
    return !!s.settle_id && !!s.settle && !!s.settle.stage && s.settle.stage !== "failed" && s.stage !== "released"
}
/// Whether "Finish on Ethereum" is offered: the module's `settle_offer.available`, none running.
export function settleOffered(status) {
    var s = status || {}
    return !!s.settle_offer && s.settle_offer.available === true && !settleRunning(s)
        && ["recorded", "proved", "wrapped", "releasable"].indexOf(String(s.stage)) >= 0
}
/// Why it isn't offered, in small text (`settle_offer.reason`), or "".
export function settleNotOffered(status) {
    var s = status || {}
    if (!s.settle_offer || s.settle_offer.available === true || settleRunning(s)) return ""
    if (["recorded", "proved", "wrapped", "releasable"].indexOf(String(s.stage)) < 0) return ""
    return s.settle_offer.reason ? String(s.settle_offer.reason) : ""
}
/// The service's stage as one line: its own `text` when it has one, else SETTLE_WORDS.
export function settleLine(settle, clock) {
    var st = settle || {}
    if (st.text) return String(st.text)
    if (st.stage === "releasable_at" && st.releasable_at) return "Waiting for the vault's delay, until " + (clock || clockShown)(Number(st.releasable_at)) + "."
    return SETTLE_WORDS[st.stage] || "With the bridge's service."
}

function sendBackProgressPlain(status, nowSeconds, clock) {
    var s = status || {}
    var at = clock || clockShown
    var r = function(stage, card, headline, detail, tone, action) { return { stage: stage, card: card, headline: headline, detail: detail || "", tone: tone, action: action || "" } }
    var when = s.releasable_at ? Number(s.releasable_at) : 0
    var later = when > 0 && Number(nowSeconds) < when
    var until = later ? "Releasable at " + at(when) + " at the earliest (the vault's delay)." : ""
    switch (s.stage) {
    case "planned": return r("planned", "Ready to send back · approve the burn", "Ready: approve the burn.", "", "ready", "burn")
    case "approve":
        // Approved and signed, but the bridge's relay refused or didn't answer (`note`): its words,
        // and the bridge tries again at each check.
        if (s.note && s.busy !== true) return r("approve", "Signed · the bridge's relay hasn't sent it", "Signed; the bridge's relay hasn't sent it yet and tries again at each check.", String(s.note), "wait")
        return r("approve", "Waiting for your approval", "Waiting for your approval.", "", "ready")
    case "burning": return r("burning", "Sending the burn · " + SEND_BACK_TIMES.burn, "Sending the burn: " + SEND_BACK_TIMES.burn + ".", "", "wait")
    case "burned": {
        // A bridge whose Ethereum update waits in a seq-sig gate (v7): the LEZ Bridge reads the
        // gate and says the wait (`update`, `text`, `wait`; rfp-022 V7-IN-WALLET.md §2). Its words
        // replace the generic wait, and `gate` keeps the by-hand line off the page. v4/v5 carry
        // no `update`: unchanged.
        if (s.update && typeof s.update === "object" && s.text) {
            var said = String(s.text).replace(/^Burned\.\s*/, "")
            said = said.charAt(0).toUpperCase() + said.substr(1)
            var w = s.wait && typeof s.wait === "object" ? s.wait : {}
            var what = w.what ? String(w.what).replace(/\s*\([^)]*\)\s*$/, "") : "Ethereum to record it"
            var until = Number(w.until) > 0 && Number(nowSeconds) < Number(w.until) ? " until " + at(Number(w.until)) : ""
            var p = r("burned", "Burned · waiting for " + what + until, said, "", s.update.dead === true ? "problem" : "wait")
            p.gate = true
            return p
        }
        return r("burned", "Burned · waiting for Ethereum to record it", "Waiting for Ethereum to record it.", "", "wait")
    }
    // The bridge's words, without its "Look in the Names app" (this is the Names app).
    case "burn_unclear": return r("burn_unclear", "The burn may have been refused", "The burn may have been refused.", String(s.text || "").replace(/\s*Look in the Names app\.?/i, "").trim(), "problem", "check")
    case "recorded": return r("recorded", "Recorded on Ethereum · make the proof", "Recorded on Ethereum: make the release proof.", until, "ready", "prove")
    case "proving": return r("proving", "Making the release proof · " + SEND_BACK_TIMES.proof, "Making the release proof on this computer: " + SEND_BACK_TIMES.proof + ".", until, "wait")
    // Not done yet: the proof is one step; the ETH comes only with the release (owner, 15 Nov).
    case "proved": return r("proved", "Proof made · not on Ethereum yet", "Proof made. Next: its Ethereum wrapper (" + SEND_BACK_TIMES.wrap + " once it is run), then the release.",
        "Paste its seal here when it comes.", "wait", "seal")
    case "wrapped":
        return r("wrapped", later ? "Releasable at " + at(when) : "Releasable any minute now",
            later ? "Releasable at " + at(when) + "." : "Releasable any minute now.", "The vault releases it only after its delay from when Ethereum recorded it.", "wait")
    case "releasable": return r("releasable", "Ready to collect on Ethereum", "Ready: collect it on the bridge page.", "", "ready", "release")
    case "released": return r("released", "Released on Ethereum", "Released on Ethereum.", "", "done")
    }
    return r("checking", "Checking…", "Checking…", "", "plain")
}

/// This wallet's send-backs, from the bridge's `send_backs()` (no chain read; newest first):
/// [{id, symbol, amount, account, recipient, words, stage, deployment}] (`deployment`: the bridge
/// it was made on, {id, label, current}, or null).
export function sendBacksFrom(value) {
    var rows = value && Array.isArray(value.send_backs) ? value.send_backs : Array.isArray(value) ? value : []
    return rows.filter(function(x) { return x && x.id }).map(function(x) {
        return { id: String(x.id), amount: String(x.amount_text || ""), account: String(x.account || ""), recipient: String(x.recipient || ""),
                 words: String(x.words_text || ""), stage: String(x.stage || ""), symbol: String(x.symbol || ""),
                 deployment: x.deployment && typeof x.deployment === "object" ? x.deployment : null }
    })
}

/// The card's "Bridging to Ethereum" rows, newest first: every one not received yet, and the
/// ones received in the last 30 min (`receivedAt`: id → ms, while Names was open). Each carries
/// the bridge it was made on (its last status's, else the list's), for tidy.mjs bridgingSplit.
export function sendBackRowsShown(list, statuses, receivedAt, nowMs) {
    var st = statuses || {}, at = receivedAt || {}
    return (Array.isArray(list) ? list : []).map(function(x) { var s = st[x.id] || { stage: x.stage }; return { row: x, status: s } })
        .filter(function(e) { return e.status.stage !== "released" || (at[e.row.id] && Number(nowMs) - at[e.row.id] < RECEIVE_CLAIMED_SHOWN_MS) })
        .map(function(e) { return { id: e.row.id, amount: e.row.amount, account: e.row.account, recipient: e.row.recipient, progress: sendBackProgress(e.status, Number(nowMs) / 1000),
                                    deployment: e.status.deployment && typeof e.status.deployment === "object" ? e.status.deployment : e.row.deployment || null } })
}

/// The send-back screen's steps: [{key, n, total, title, short, state}]. `s`: {stage ("choose" |
/// "address" (the code being given) | "needs" | a send-back's stage), needs, extras}. Amount, the
/// Ethereum address, the first-time questions the bridge asks, Approve, then the way back.
export function sendBackSteps(s) {
    var st = s || {}
    var extras = (st.extras || []).map(needsStep)
    var needs = needsStep(st.needs)
    if (needs && extras.indexOf(needs) < 0)
        extras = extras.concat([needs])
    var keys = ["source", "address"].concat(extras, st["private"] ? ["burn", "prove", "back"] : ["burn", "back"])
    var titles = { source: "Choose the account and the amount", address: "Give the Ethereum address", connect: "Let the bridge see this account",
                   programs: "Allow the bridge's programs", public_account: "Give the bridge this account",
                   secret: "Allow the bridge's exit keys", token_source: "Show the bridged tokens", burn: "Approve the burn", prove: "Proving on this computer", back: st.stage === "released" ? "Received on Ethereum" : "Back to Ethereum" }
    var stage = String(st.stage || "choose")
    var now = stage === "choose" ? "source" : stage === "address" ? "address" : stage === "needs" ? (needs || "burn")
        : stage === "planned" || stage === "approve" ? "burn" : stage === "proving_burn" ? "prove" : "back"
    var at = stage === "released" ? keys.length : keys.indexOf(now)
    return keys.map(function(k, i) {
        var state = i < at ? "done" : i === at ? "now" : "later"
        return { key: k, n: i + 1, total: keys.length, title: titles[k] || k, short: stepShort(k, state), state: state, line: "" }
    })
}

/// What the screen says about a `send_back_burn` that can't propose: `needs: "names_update"`
/// (an older Names Wallet), the bridge's own message otherwise.
export function sendBackBurnHeld(value) {
    if (value && value.needs === "names_update")
        return "This Names Wallet can't sign a burn yet: it needs a newer Names build. Nothing was signed or sent."
    return ""
}

/// Where the release prover is installed beside the v4 helper (rfp-022 public-demo/prove/
/// release-prover.sh): set in the LEZ Bridge (`set_release_prover`) the first time "Make the
/// proof" finds none set, if it is there; the bridge refuses a path with no program.
export const RELEASE_PROVER = "/Volumes/exos162/logos/rfp-022/v4/release-prover.sh"

/// The LEZ Bridge (next-1119b on) pins the release prover it was given, and refuses to run it once
/// the file, or a helper beside it, changed (`send_back_prove`: code "prover_changed"). The Names
/// app says so and offers to set the same program again; nothing runs until the person does.
export const PROVER_CHANGED = "prover_changed"
export const PROVER_CHANGED_LINE = "The release prover on this computer changed since it was set up, so the LEZ Bridge didn't run it. If you updated it yourself, use it again. If you didn't, leave it and find out what changed it."
export const PROVER_AGAIN_LABEL = "Use this prover again"
export const PROVER_AGAIN_BUSY = "Setting it again…"

/// The program to set again after "prover_changed": the one the bridge has set (its config's
/// `release_prover`, the original's path), else the installed one this app sets by itself.
export function proverAgainPath(config) {
    var set = config && Array.isArray(config.release_prover) ? config.release_prover : []
    var first = set.length > 0 ? String(set[0] || "") : ""
    return /^\//.test(first) ? first : RELEASE_PROVER
}

/// A check that answered "too many requests" (the endpoint's 429, after the bridge's own retries):
/// a wait, not a failure.
export function rateLimited(message) {
    return /\b429\b|too many requests|rate.?limit|endpoint is busy/i.test(String(message || ""))
}

/// The accounts Send back can start from: each of the wallet's own public accounts on the card
/// (bridgeNetRows: not view-only, not watched) with a token on bridge v4 it holds at least one
/// denomination of. [{key, account, symbol, amount, asset}], in the card's order.
export function sendBackSources(blocks, chosen) {
    var out = []
    ;(Array.isArray(blocks) ? blocks : []).forEach(function(b) {
        if (!b || b.viewOnly || b.watched) return
        ;(b.assets || []).forEach(function(a) {
            if (sendBackOffer(a, chosen))
                out.push({ key: String(b.account) + "|" + assetId(a), account: String(b.account), symbol: a.symbol, amount: a.amount, asset: a })
        })
    })
    return out
}

/// Bridged balances that could go back to Ethereum but sit on another bridge than the chosen one,
/// in one line: "0.01 wETH on bridge v5: choose bridge v5 in Settings → Bridge to send it back."; "".
export function sendBackElsewhere(blocks, chosen) {
    if (!chosen || !chosen.program)
        return ""
    var seen = []
    ;(Array.isArray(blocks) ? blocks : []).forEach(function(b) {
        if (!b || b.viewOnly || b.watched) return
        ;(b.assets || []).forEach(function(a) {
            if (a.bridge && a.bridge !== chosen.program && BURN_BRIDGE_PROGRAMS.indexOf(a.bridge) >= 0 && sendBackOffer(a)) {
                var where = a.bridgeLabel || "bridge " + keyShown(a.bridge)
                seen.push(a.amount + " " + a.symbol + " on " + where)
            }
        })
    })
    if (seen.length === 0)
        return ""
    var label = seen[0].split(" on ")[1]
    return seen.join(", ") + (seen.length === 1 ? ": choose " + label + " in Settings → Bridge to send it back." : ": choose its bridge in Settings → Bridge to send it back.")
}

/// The Check now button: "Checking…" (and not pressable) from the press until the answer, else
/// "Check now"; `asked`: pressed, waiting for a call under way to end first.
export function checkButton(polling, asked) {
    return polling || asked ? { label: "Checking…", enabled: false } : { label: "Check now", enabled: true }
}

// ── One look for every status line (basecamp/qml/STYLE.md) ──

/// The four kinds of status line, the only ones on any page: working (this app is doing it, the
/// control is disabled), waiting (something outside takes time: amber), problem (it failed or was
/// refused: red, one next action), done (what happened and what is now true: the success colour).
export const STATUS_KINDS = ["working", "waiting", "problem", "done"]

/// Messages that are waits, not failures: the module busy, no answer yet, the wallet starting,
/// an endpoint rate-limiting. Never red.
export function isWaitMessage(message) {
    var t = String(message || "")
    return /^The wallet is busy|^No answer from the wallet yet|^Starting… the wallet is still loading|still answering an earlier call|gave no answer yet|didn't answer in time|was busy, so nothing was sent/i.test(t) || rateLimited(t)
}

/// The kind of a notice said with `say(message, how)`: `how` true is a failure (a problem), false a
/// result (done), "plain" a note (no kind), or one of STATUS_KINDS said outright. Words that are a
/// wait (busy, no answer, starting) are a wait however they were said.
export function noticeKind(message, how) {
    if (String(message || "") === "")
        return ""
    if (STATUS_KINDS.indexOf(how) >= 0)
        return how
    if (how === "plain")
        return ""
    // A wait is a wait whichever way it was said (the starting line comes with `false`).
    if (isWaitMessage(message))
        return "waiting"
    return how === true ? "problem" : "done"
}

/// A bridge progress tone ("wait" | "ready" | "done" | "plain" | "problem") as a status kind; ""
/// for a plain line (no colour, no mark) and for "ready" (the next action is the button).
export function toneKind(tone) {
    return tone === "wait" ? "waiting" : tone === "done" ? "done" : tone === "problem" ? "problem" : ""
}

/// The bridge setup box's state (Logic.bridgeSetupState) as a status kind.
export function setupKind(state) {
    return state === "failed" || state === "stuck" ? "problem" : state === "busy" ? "waiting" : state === "done" ? "done" : ""
}

/// A claim refusal or failure: its kind (waits amber, the rest red) and the ONE next action:
/// {kind, label, action ("check" | "retry" | "back" | "another")}. `fromFile`: the claim came from a
/// file still in memory (a deposit that arrived has none). A refusal that no retry can change
/// (already claimed, a private account, a file that isn't one) offers the way out instead.
export function claimNext(code, failed, fromFile) {
    var c = String(code || "")
    if (claimIsWait(c))
        return { kind: "waiting", label: "Check now", action: "check" }
    if (c === "already_claimed" || c === "private_account" || c === "relay_once")
        return { kind: "problem", label: "Back to the wallet", action: "back" }
    if (c === "bad_file" || c === "wrong_leaf")
        return { kind: "problem", label: "Choose another file", action: "another" }
    if (c === "wallet_rejected")
        return { kind: "problem", label: "Start again", action: "retry" }
    if (failed)
        return { kind: "problem", label: "Try again", action: "retry" }
    return { kind: "problem", label: fromFile ? "Check now" : "Try again", action: fromFile ? "check" : "retry" }
}

/// Why the approval's Approve can't be pressed now, in one line ("" when it can). `s`: as
/// canApprove's, plus `checkingWhat` for a Program Registry check.
export function approveWhy(s) {
    var st = s || {}
    var request = st.request
    if (!request || canApprove(st))
        return ""
    if (st.busy)
        return "Answering it…"
    if (request.zone_in_use === false)
        return "Switch to the zone it was asked for first (above)."
    if (request.checking === true)
        return "Waiting for the Program Registry's answer."
    // Its own line and the button say it.
    if (request.point_checking === true)
        return ""
    if (!Array.isArray(st.chosen) || st.chosen.length === 0)
        return Array.isArray(request.choices) && request.choices.length === 0 ? "No account can be used for it yet (see above)." : "Choose the account above."
    if (request.kind === "call" && st.feeShort && st.feeShort.short === true)
        return String(st.feeShort.message || "Add LEZ first.")
    if (st.risky && !st.understood)
        return "Tick the box above to approve."
    if (request.kind === "private_call" && request.check !== "ready")
        return request.check === "needs_prover" ? "Download the proving tool above first, or press Decline."
            : request.check === "downloading_prover" ? "Waiting for the proving tool download to finish."
            : request.check === "failed" ? "The wallet couldn't simulate it, so it can't be approved."
            : "Waiting for the wallet's simulation."
    if ((request.kind === "private_call" || request.kind === "relayed_call") && (!request.sheet || request.sheet.refused))
        return request.sheet ? "The wallet refuses this call (see why above)." : "Waiting for the wallet to build it."
    var tokenWhy = tokenTrialProblem(request, st.chosen)
    if (tokenWhy !== "")
        return tokenWhy
    return ""
}

/// Why "Make the deposit code" can't be pressed ("" when it can): {asking, ticked, account, kind
/// ("private" | "public"; public when not given), able (the bridge makes private codes)}.
export function receiveMakeWhy(s) {
    var st = s || {}
    if (st.asking)
        return ""
    if (st.kind === "private" && !st.able)
        return "This LEZ Bridge can't make private codes yet. Update it, or choose Public."
    if (!st.account)
        return "Choose the account above."
    if (st.kind !== "private" && !st.ticked)
        return "Tick “Not private” above to make the code."
    return ""
}

/// An approval that ended without a yes, said without claiming who said no: the module marks a
/// request "rejected" for a Reject press and also when an app's access was taken back after it
/// asked (lib.rs reject paths), "expired" after 10 minutes, "cancelled" by the asking app.
export function approvalEndedLine(state) {
    if (state === "expired")
        return "Nobody answered the approval within 10 minutes, so nothing was signed or sent."
    if (state === "cancelled")
        return "The approval was cancelled, so nothing was signed or sent."
    return "The approval was rejected, so nothing was signed or sent."
}
/// Whether a line is one of those (its one next action is Start again).
export function approvalEnded(line) {
    return /^(The approval was (rejected|cancelled)|Nobody answered the approval|The approval wasn't answered|The approval ended without)/.test(String(line || ""))
}

/// What is wrong with a pasted seal before it is sent, or "": another code pasted in its place
/// (the withdraw-to, deposit or release code), or text that isn't the seal's hex.
export function sealInputProblem(text) {
    var t = String(text || "").replace(/\s+/g, "")
    var low = t.toLowerCase()
    var what = low.indexOf("logoswd1") >= 0 ? "the withdraw-to code" : low.indexOf("logosrel1") >= 0 ? "the release code"
        : low.indexOf("logosdep1") >= 0 ? "a deposit code" : ""
    if (what !== "") return "That is " + what + ", not the seal. The seal starts 0xe71e6620."
    if (!/^(0x)?[0-9a-fA-F]+$/.test(t)) return "That isn't a seal: the seal is hex and starts 0xe71e6620."
    var hex = low.replace(/^0x/, "")
    if (hex.indexOf("e71e6620") !== 0) return "That isn't this proof's seal: it starts 0xe71e6620."
    if (hex.length !== 520) return "The seal looks cut short: it is 260 bytes (520 hex digits) from 0xe71e6620."
    return ""
}

/// What the faucet's answer says under its button: {line, kind ("done" | "waiting" | "problem"),
/// retry}. `grouped`: digits with separators.
export function faucetReply(value, grouped) {
    var v = value || {}
    var g = grouped || function(x) { return String(x) }
    if (v.ok === true)
        return { line: "Got " + g(String(v.amount || "0")) + " LEZ" + (v.block ? " · block " + String(v.block) : "") + ".", kind: "done", retry: false }
    var waits = ["busy", "rate_limited", "already_today", "pending"]
    var reason = plainNetworkWords(String(v.reason || "")) || (v.code === "already_today" ? "This account already had test LEZ today." : v.code === "faucet_empty" ? "The faucet is empty for now." : v.code === "pending" ? "Asking the faucet…" : "The faucet said no.")
    // `pending`: the module asks the faucet on its own thread; the app asks it again for the answer.
    return { line: reason, kind: v.code === "pending" ? "working" : waits.indexOf(String(v.code || "")) >= 0 ? "waiting" : "problem", retry: v.retry === true, pending: v.code === "pending",
        already: v.code === "already_used" || v.code === "already_today" }
}

// ── Private claim and private send-back, from a private account (rfp-022
//    proposal/PRIVATE-IN-WALLET-SCOPE.md, step 7). The LEZ Bridge proposes each as a private call
//    to this wallet (`propose_private_call`): this app shows the wallet's own sheet, "Approve, prove
//    and send", and the wallet proves on this computer and sends. This block is the ONE place that
//    knows the bridge's method names, feature words and the shape of its private replies
//    (rfp-022 modules/PRIVATE-IN-WALLET.md): Main.qml and the renders read them only through it. ──

/// The LEZ Bridge's calls on the private paths, the address step of Bridge to Ethereum and the
/// card's Remove (every argument a string). The calls marked "wallet-next" are not in the bridge
/// module yet: their contract is docs/WALLET-NEXT-MODULE-CONTRACT.md, and the screens offer them
/// only when `config().features` names them (BRIDGE_FEATURES).
export const PRIVATE_BRIDGE = {
    receive: "make_deposit_request",   // (token, denom_index, "Private/<id>"): the deposit code, or {needs}
    claimPlan: "claim_plan",           // (deposit id): the checks, {ok, error: {code, message}, needs, sponsored, …}
    claim: "claim",                    // (deposit id, options): the wallet job ({id: "wr-…", request, phase}), or {needs}
    job: "job",                        // (job id): the wallet job, its state asked of the wallet once
    jobs: "jobs",                      // (): {jobs: […]}, to find a claim or burn already with the wallet
    sendBackPlan: "send_back_plan",    // (token, denom_index, "Public/<id>" | "Private/<id>", code): the stored exit, or {needs}
    sendBackBurn: "send_back_burn",    // (send-back id, options): the wallet job (or a status carrying `job`), or {needs}
    afterUncertain: "after_uncertain", // the option that proposes again after an unanswered proposal
    // Bridge to Ethereum, the address step.
    sendBackCheck: "send_back_check",          // (code or 0x… address): {ok, recipient, words_text, route, code, history, …} or {ok: false, error}
    sendBackRecipients: "send_back_recipients",// (account): {recipients: [{address, short, last_used}]}: the older bridge's list (no names, no words)
    addressBookList: "address_book_list",      // wallet-next (): {addresses: [{address, short, nickname, words_text, last_used, saved}], deployment}
    addressBookSave: "address_book_save",      // wallet-next (address, nickname): {ok: true, entry, addresses} or {ok: false, error: {code, message}}
    addressBookRemove: "address_book_remove",  // wallet-next (address): {ok: true, addresses} or {ok: false, error}
    // The card's Remove: the bridge checks (Sepolia for a receive, LEZ for a send-back) and removes in one call.
    receiveRemove: "receive_remove",           // wallet-next (receive id): {removed, id, code, text, checked}
    sendBackRemove: "send_back_remove"         // wallet-next (send-back id): {removed, id, code, text, checked}
}
/// The `config().features` words that say an installed bridge answers them (modules/PRIVATE-IN-WALLET.md):
/// a private code is offered only when its claim can be made (`private_claim_standin`, the claim on
/// a bridge whose roots an operator records: v3, v4, v5). The wallet-next words are in
/// docs/WALLET-NEXT-MODULE-CONTRACT.md.
export const PRIVATE_FEATURES = { receive: ["private_claim_standin"], claim: ["private_claim_standin"], sendBack: ["private_send_back"],
                                  addressBook: ["address_book"], receiveRemove: ["receive_remove"], sendBackRemove: ["send_back_remove"] }
export const BRIDGE_FEATURES = PRIVATE_FEATURES
export function privateCan(features, what) {
    return (PRIVATE_FEATURES[what] || []).some(function(f) { return bridgeCan(features, f) })
}
/// Whether the bridge answers one of the calls above (by its BRIDGE_FEATURES key).
export function bridgeNextCan(features, what) {
    return privateCan(features, what)
}
/// A private claim or burn proved on this computer: one place for the time (measured 577 s and
/// 642 s on a 16 GB Apple M4, 4 threads).
export const PRIVATE_PROOF_TIME = "about 10 minutes"
/// The one line beside the Private choice on Receive.
export const PRIVATE_RECEIVE_NOTE = "Private: nobody can link this deposit to your account. Claiming it takes " + PRIVATE_PROOF_TIME + " of proving on this computer."
/// The private claim's one line, above its button.
export const PRIVATE_CLAIM_NOTE = "Private: it goes to a one-time address of this account, and nobody can link it to the deposit. The bridge pays the fee. Your wallet proves the claim on this computer, " + PRIVATE_PROOF_TIME + ", then sends it."
/// The private send-back's one line, beside the account choice.
/// Whether step 1 of Bridge to Ethereum shows PRIVATE_SEND_BACK_NOTE: there are private accounts
/// to send from and no PUBLIC account is chosen (it showed beside a chosen public account, 18 Nov).
export function sendBackPrivateNoteShown(privateSources, account, fromPrivate) {
    return Array.isArray(privateSources) && privateSources.length > 0 && (String(account || "") === "" || !!fromPrivate)
}
export const PRIVATE_SEND_BACK_NOTE = "From a private account: nobody sees which account it leaves. Your wallet proves the burn on this computer, " + PRIVATE_PROOF_TIME + "; its fee comes from the account's own LEZ."
/// Under the proving wait: the page may be left.
export const PRIVATE_LEAVE_LINE = "You can leave this page: your wallet keeps proving. Come back here for the result."

/// The wallet's private accounts on this network, each `Private/<id>` once (cli_accounts).
export function privateAccounts(accounts) {
    var out = []
    ;(Array.isArray(accounts) ? accounts : []).forEach(function(a) {
        if (!a || a.kind !== "private") return
        var id = String(a.account || "").replace(/^Private\//, "")
        if (/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(id) && out.indexOf("Private/" + id) < 0)
            out.push("Private/" + id)
    })
    return out
}
/// Whether a receive (a receives() row, or one made here) goes to a private account.
export function receiveIsPrivate(row) {
    return !!row && (row.account_kind === "private" || row.claim === "private" || /^Private\//.test(String(row.account || "")))
}
/// A receive's account as the wallet writes it: `Private/<id>` for a private one.
export function receiveAccountShown(row) {
    if (!row) return ""
    var a = String(row.account || "")
    return receiveIsPrivate(row) && !/^Private\//.test(a) ? "Private/" + a : a
}

/// What a bridge answer is on the private paths: {kind: "needs" | "job" | "status" | "error" |
/// "held" | "other", needs, job, status, error}. A `needs` (a first-time gate) carries the
/// wallet's request; `claim_plan` nests it (`{ok: false, needs: {needs, request, message}}`). A job
/// is the module's wallet job (`id` "wr-…" or `kind` with `request`); a send-back's status may
/// carry it as `job`. `names_update` is an older Names that can't sign it.
export function privateReply(value) {
    var v = value && typeof value === "object" ? value : null
    if (v === null) return { kind: "other" }
    if (v.needs === "names_update") return { kind: "held", status: v }
    if (v.needs && typeof v.needs === "object" && v.needs.needs) return { kind: "needs", needs: v.needs }
    if (typeof v.needs === "string" && v.needs !== "") return { kind: "needs", needs: v }
    if (v.job && typeof v.job === "object" && v.job.id) return { kind: v.stage ? "status" : "job", job: v.job, status: v.stage ? v : null }
    if (isWalletJob(v)) return { kind: "job", job: v }
    if (v.ok === false && v.error) return { kind: "error", error: typeof v.error === "object" ? v.error : { code: "", message: String(v.error) } }
    if (v.stage) return { kind: "status", status: v }
    return { kind: "other", value: v }
}
function isWalletJob(v) {
    return !!v && typeof v === "object" && typeof v.id === "string" && (v.id.indexOf("wr-") === 0 || (typeof v.request === "string" && typeof v.phase === "string" && typeof v.state === "string"))
}
/// The running (or newest) wallet job of `kind` ("claim", or the send-back's) for `subject` (a
/// deposit or send-back id) in a `jobs()` answer, or null.
export function privateJobFor(value, kinds, subject) {
    var list = value && Array.isArray(value.jobs) ? value.jobs : Array.isArray(value) ? value : []
    var want = Array.isArray(kinds) ? kinds : [kinds]
    var mine = list.filter(function(j) { return isWalletJob(j) && String(j.subject || "") === String(subject) && (want.length === 0 || want.indexOf(String(j.kind || "")) >= 0) })
    var running = mine.filter(function(j) { return j.state === "running" })
    return running.length > 0 ? running[0] : mine.length > 0 ? mine[0] : null
}

/// A private call's wallet job as the screens show it. `what`: "claim" or "burn". {stage, id,
/// request, running, headline, card, detail, tone, code, tx, note, started}: stage "checking"
/// (proposed; the wallet simulates it before its sheet can be approved), "approve" (its sheet
/// waits for the person), "proving" (approved: checked once more, then proved here), "sending"
/// (proved; sent, waiting for its block), "done", "failed" (the wallet's check stopped it, or the
/// proof or send failed), "ended" (rejected, lapsed or cancelled: nothing was signed or sent).
export function privateJob(job, what) {
    var j = job && typeof job === "object" ? job : null
    if (j === null) return null
    var burn = what === "burn"
    var noun = burn ? "burn" : "claim"
    var wr = j.wallet_request && typeof j.wallet_request === "object" ? j.wallet_request : {}
    var state = String(j.state || "running"), phase = String(j.phase || "approve")
    var err = j.error && typeof j.error === "object" ? j.error : null
    var r = function(stage, headline, card, detail, tone) {
        return { stage: stage, id: String(j.id || ""), request: String(j.request || ""), running: state === "running", headline: headline, card: card,
                 detail: detail || "", tone: tone, code: err ? String(err.code || "") : "", tx: j.result && j.result.tx ? String(j.result.tx) : j.tx ? String(j.tx) : "",
                 note: state === "running" && j.note ? String(j.note) : "", started: Number(j.started) || 0 }
    }
    if (state === "done")
        return r("done", burn ? "Burned privately: your wallet proved it and sent it." : "Claimed privately.", burn ? "Burned privately" : "Claimed privately", "", "done")
    if (state === "cancelled") {
        // Lapsed while the wallet was still checking it: not "nobody answered".
        if (wr.state === "expired" && wr.check && wr.check !== "ready")
            return r("ended", "Your wallet's check took more than 10 minutes, so the request lapsed before it could be approved. Nothing was signed or sent.", "Not sent", "", "problem")
        return r("ended", approvalEndedLine(wr.state === "expired" || wr.state === "cancelled" ? wr.state : "rejected"), "Not sent", "", "problem")
    }
    if (state === "failed") {
        if (err && err.code === "wallet_check")
            return r("failed", "Your wallet couldn't check this " + noun + ", so it can't be approved. Nothing was signed or sent.", "Stopped by your wallet's check",
                     "The reason is on the approval below; reject it there to clear it.", "problem")
        var said = err && err.message ? String(err.message).replace(/^The Names Wallet says:\s*/, "").replace(/\s*Open the Names app[^.]*\.?\s*$/, "").replace(/\.$/, "") : ""
        return r("failed", "Your wallet couldn't finish the " + noun + (said !== "" ? ": " + said + "." : "."), "Failed", phase === "submit" || phase === "confirm" ? "It may have been proved but not sent." : "", "problem")
    }
    if (phase === "approve")
        return wr.check === "ready"
            ? r("approve", "Waiting for your approval.", "Waiting for your approval", "", "ready")
            : r("checking", "Your wallet is checking the " + noun + " before you approve it.", "Checking it", "", "plain")
    if (phase === "submit" || phase === "confirm" || phase === "done")
        return r("sending", "Proved. Sending it and waiting for its block.", "Sending it", "", "wait")
    return r("proving", "Proving the " + noun + " on this computer: " + PRIVATE_PROOF_TIME + ".", "Proving on this computer", phase === "simulate" ? "Your wallet checks it once more, then proves it." : "", "wait")
}

/// The proving wait's clock: "4:12 so far · about 10 minutes in all". `since`: when it was
/// approved (ms; else when it was proposed), `now` ms.
export function privateElapsed(since, now) {
    if (!(Number(since) > 0)) return "Proving takes " + PRIVATE_PROOF_TIME + "."
    var s = Math.max(0, Math.floor((Number(now) - Number(since)) / 1000))
    var sec = s % 60
    var text = Math.floor(s / 60) + ":" + (sec < 10 ? "0" : "") + sec + " so far · " + PRIVATE_PROOF_TIME + " in all"
    return s > 15 * 60 ? text + ". It is taking longer than usual; it goes on." : text + "."
}

/// A private claim's refusal by its check (`claim_plan`'s `error.code`): {kind, label, action}
/// with ONE next action. Waits (not final yet, not recorded yet) are amber with Check now.
export function privateRefusal(code) {
    var c = String(code || "")
    if (claimIsWait(c) || c === "float_low" || c === "busy" || c === "unreachable" || c === "eth_unreachable" || c === "rate_limited")
        return { kind: "waiting", label: "Check now", action: "check" }
    return { kind: "problem", label: "Back to the wallet", action: "back" }
}

/// Where the private claim screen is: "looking" (reading for a claim already with the wallet),
/// "start", "checking" (the checks), "asking" (proposing), "needs" (a first-time sheet),
/// "uncertain", "refused" (the checks refused it), or the job's stage (privateJob).
export function privateClaimStage(s) {
    var st = s || {}
    if (st.looking) return "looking"
    if (st.job) return st.job.stage
    if (st.checking) return "checking"
    if (st.asking) return "asking"
    if (st.needs) return "needs"
    if (st.uncertain) return "uncertain"
    if (st.refused) return "refused"
    return "start"
}

/// The private claim's steps: Arrived, the first-time questions, Approve, Prove, Claimed.
export function privateClaimSteps(s) {
    var st = s || {}
    var extras = (st.extras || []).map(needsStep)
    var needs = needsStep(st.needs)
    if (needs && extras.indexOf(needs) < 0)
        extras = extras.concat([needs])
    var keys = ["arrived"].concat(extras, ["approve", "prove", "done"])
    var titles = { arrived: "Your deposit arrived", connect: "Let the bridge see this account", private_account: "Give the bridge this account",
                   secret: "Allow the bridge's deposit keys", token_source: "Show the bridged tokens", approve: "Approve the private claim",
                   prove: "Proving on this computer", done: st.stage === "done" ? "Claimed privately" : "Claim" }
    var stage = String(st.stage || "start")
    var now = stage === "needs" ? (needs || "approve") : stage === "proving" ? "prove" : stage === "sending" ? "done"
        : stage === "failed" && st.failedAt === "prove" ? "prove" : "approve"
    var at = stage === "done" ? keys.length : keys.indexOf(now)
    return keys.map(function(k, i) {
        var state = i < at ? "done" : i === at ? "now" : "later"
        return { key: k, n: i + 1, total: keys.length, title: titles[k] || k, short: stepShort(k, state), state: state, line: "" }
    })
}

/// The private accounts Send back can start from: each private account, with the bridged holding
/// the wallet lists for it (token_source_holdings) when it lists one, else no amount (the wallet's
/// simulation checks the balance when it proves the burn). [{key, account, symbol, amount, asset,
/// private: true}]; `asset.anyAmount` offers every denomination.
export function privateSendBackSources(accounts, holdings, tokens, burns) {
    return privateSendBackView(accounts, holdings, tokens, burns).rows
}

// ── A private holding with a burn (the M2 install of 2026-11-19: Bridge to Ethereum offered
//    0.01 wETH of a private account whose 0.01 wETH an earlier send-back had burned). Three causes,
//    each closed here: the module's token read was still the one from before the burn (it is now
//    dropped when a private call ends, and a read not made yet is `read: false`, never "holds
//    none"); an account the wallet read as holding none of a token was offered every amount (the
//    fallback for a token the wallet can't read at all); and nothing looked at the bridge's own
//    send-backs. A burn on its way (approved, or sent and waiting for its block) holds the
//    account's token back: a private account can't make a second burn before the first lands. A
//    landed burn holds it back while what the account holds can't be read. ──

/// The send-back stages whose burn from the account is on its way, and those whose burn landed
/// (rfp-022 modules/BRIDGE-API.md, "the send-back view").
export const SEND_BACK_BURN_PENDING = ["approve", "burning"]
export const SEND_BACK_BURN_LANDED = ["burned", "recorded", "proving", "proved", "wrapped", "releasable", "released"]

/// The burns of each account and token, from the bridge's send-backs (sendBacksFrom: {id, account,
/// symbol, stage}) and their latest statuses (id → send_back_status): {"<account>|<symbol>":
/// "pending" | "landed"}, a burn on its way winning. `symbol` is the bridge's (ETH, not wETH).
export function sendBackBurns(list, statuses) {
    var st = statuses && typeof statuses === "object" ? statuses : {}
    var out = {}
    ;(Array.isArray(list) ? list : []).forEach(function(x) {
        if (!x || !x.account) return
        var s = st[x.id] && st[x.id].stage ? String(st[x.id].stage) : String(x.stage || "")
        var symbol = String(x.symbol || (st[x.id] && st[x.id].symbol) || "")
        if (symbol === "") {
            var m = /\s(\S+)$/.exec(String(x.amount || ""))
            symbol = m ? m[1] : ""
        }
        if (symbol === "") return
        var key = String(x.account) + "|" + symbol
        if (SEND_BACK_BURN_PENDING.indexOf(s) >= 0) out[key] = "pending"
        else if (SEND_BACK_BURN_LANDED.indexOf(s) >= 0 && out[key] !== "pending") out[key] = "landed"
    })
    return out
}

function burnOf(burns, account, names) {
    var b = burns && typeof burns === "object" ? burns : {}
    var found = ""
    names.forEach(function(n) {
        var v = n ? b[account + "|" + n] : undefined
        if (v === "pending" || (v === "landed" && found === "")) found = v
    })
    return found
}

/// The private sources and why the others aren't offered: {rows (as privateSendBackSources),
/// reading (a token read not made yet: ask again), held: [{account, symbol, why}]}, `why` one of
/// "reading" (the wallet is reading it), "burning" (a burn from it is on its way), "unread" (a burn
/// landed and what it holds can't be read). `burns`: sendBackBurns.
export function privateSendBackView(accounts, holdings, tokens, burns) {
    // The bridge's send-backs not read yet (`burns` null): nothing offered until they are, so a
    // burned holding is never offered in the meantime.
    if (burns === null)
        return { rows: [], reading: true, held: privateAccounts(accounts).map(function(a) { return { account: a, symbol: "", why: "reading" } }) }
    if (Array.isArray(tokens) && tokens.length > 0)
        return privateSendBackSourcesOf(accounts, holdings, tokens, burns)
    var out = [], held = []
    privateAccounts(accounts).forEach(function(acct) {
        var id = acct.replace(/^Private\//, "")
        var found = null
        ;(Array.isArray(holdings) ? holdings : []).forEach(function(src) {
            ;((src && src.holdings) || []).forEach(function(h) {
                var sym = String(h.symbol || "")
                var card = sym === "ETH" ? "wETH" : sym
                if (found === null && String(h.account || "").replace(/^(Private|Public)\//, "") === id && SEND_BACK_FALLBACK[card] && someAmount(String(h.balance || "0")))
                    found = { symbol: card, base: String(h.balance), amount: withDecimals(String(h.balance), Number(h.decimals) || SEND_BACK_FALLBACK[card].decimals) }
            })
        })
        var asset = found !== null ? { symbol: found.symbol, base: found.base, amount: found.amount, "private": true }
            : { symbol: "wETH", base: "", amount: "", "private": true, anyAmount: true }
        var burn = burnOf(burns, acct, [asset.symbol, asset.symbol === "wETH" ? "ETH" : ""])
        if (burn === "pending" || (burn === "landed" && found === null)) {
            held.push({ account: acct, symbol: asset.symbol, why: burn === "pending" ? "burning" : "unread" })
            return
        }
        out.push({ key: acct + "|" + asset.symbol, account: acct, symbol: asset.symbol, amount: asset.amount, asset: asset, "private": true })
    })
    return { rows: out, reading: false, held: held }
}

/// Whether a token_source_holdings answer has a read being made with none made yet (ask again).
export function bridgedReading(value) {
    return (Array.isArray(value) ? value : []).some(function(src) { return src && src.read === false && src.updating === true })
}

/// The line under the private chips for what is held back, "" for nothing.
export function privateHeldLine(held) {
    var list = Array.isArray(held) ? held : []
    var words = { burning: "a send-back's burn from it is on its way; it's offered again once that lands.",
                  unread: "a send-back already burned from it, and Names can't read what it holds now. Accept the LEZ Bridge's token listing to see it." }
    var lines = list.some(function(h) { return h.why === "reading" }) ? ["Reading what your private accounts hold…"] : []
    return lines.concat(list.filter(function(h) { return words[h.why] }).map(function(h) {
        return idShort(h.account) + " · " + h.symbol + ": " + words[h.why]
    })).join("\n")
}

/// Before a private send-back is planned: is the chosen account's token, read now, still enough
/// for `value` (base units)? {ok: true} | {wait: true} | {error}. `view`: privateSendBackView.
export function privateHoldingCheck(view, account, asset, value) {
    var v = view || {}
    var row = (v.rows || []).filter(function(r) { return sameSource(account, asset, r) })[0]
    var sym = asset ? String(asset.symbol || "") : ""
    if (row) {
        if (row.asset.anyAmount === true || atLeast(String(row.asset.base || "0"), String(value || "0"))) return { ok: true }
        return { error: "This account holds " + row.asset.amount + " " + sym + " now, less than that amount. Choose the amount again. Nothing was done." }
    }
    var h = (v.held || []).filter(function(x) { return x.account === String(account || "") && (x.symbol === sym || x.symbol === "") })[0]
    if (h && h.why === "reading") return { wait: true, error: "Names is still reading what this account holds. Try again in a moment. Nothing was done." }
    if (h && h.why === "burning") return { error: "A send-back's burn from this account is on its way; send this one once it lands. Nothing was done." }
    if (h) return { error: "A send-back already burned from this account, and Names can't read what it holds now. Nothing was done." }
    return { error: "This account holds no " + sym + " now (it was read again just now). Nothing was done." }
}

/// What "Show the token listing" says once the LEZ Bridge answered (its wallet_status).
export function listingAskedLine(status) {
    var s = status || {}
    var ts = s.token_source || {}
    if (ts.accepted === true) return "The token listing is accepted; reading what the account holds…"
    if (s.needs === "connect") return "Connect the LEZ Bridge to this wallet first (its app asks for that)."
    if (ts.request) return "The LEZ Bridge asked to list its tokens in this wallet: approve it in the sheet."
    if (ts.problem) return sentenceOf(String(ts.problem))
    return "The LEZ Bridge didn't ask to list its tokens. Nothing changed."
}

function sentenceOf(text) {
    var t = bridgeText(text)
    return t === "" ? t : t.charAt(0).toUpperCase() + t.slice(1) + (/[.!?]$/.test(t) ? "" : ".")
}

/// Whether a held-back account would show once the LEZ Bridge's token listing is accepted.
export function privateHeldUnread(held) {
    return (Array.isArray(held) ? held : []).some(function(h) { return h.why === "unread" })
}

/// The account a send-back leaves from is private.
export function sendBackIsPrivate(row) {
    return !!row && (row.kind === "private" || row.route === "private_call" || /^Private\//.test(String(row.account || "")))
}

/// A job's note worth a line on the wait: only the bridge's "the wallet was busy, asking again"
/// (its other notes repeat the headline, with another time); "" otherwise.
export function privateNoteShown(note) {
    var n = String(note || "")
    return /^Asking your Names Wallet how this stands/.test(n) ? n : ""
}

// ── Bridge to Ethereum, step 2 as the address step (rfp-022 proposal/WALLET-ROADMAP.md items 5, 7
//    and 8, the owner's design of 2026-11-18): one box, always shown and empty at first, for the
//    page's withdraw-to code or the Ethereum address; the previous addresses under it, none
//    offered first; the address and its four words only once the box holds a valid one, with
//    where to compare them; a required tick; then one button. The bridge's calls are in
//    PRIVATE_BRIDGE above. ──

/// The words of the address step, said once here.
export const ADDRESS_BOX_HINT = "Paste the withdraw-to code from the bridge page (logoswd1…) or the Ethereum address to receive it. Copy it, don't type it."
/// The same for a bridge that reads only the page's code (no `send_back_address`).
export const ADDRESS_BOX_HINT_CODE = "Paste the withdraw-to code from the bridge page (logoswd1…). Copy it, don't type it."
export const ADDRESS_GET_CODE = "No code yet? Copy the link, open it in the browser with your Ethereum wallet and connect: the page shows the code."
export const ADDRESS_CHOOSE_TITLE = "Choose a previous address"
export const ADDRESS_WORDS_LINE = "These four words are a fingerprint of this address. Compare them on the bridge page: open nameswallet.app/bridge (Bridge to Ethereum) in your browser with that Ethereum wallet connected; it shows the same four words."
export const ADDRESS_TICK = "This is my address"
export const ADDRESS_LAST_CHECK = "Last check before the burn. Withdrawals to a wrong address can't be recovered."
export const ADDRESS_CONTINUE = "I've checked the address — continue"
/// Step 3 (the burn's approval): the address and its words stay; the burn is what comes next.
export const ADDRESS_BURN_NEXT = "Next: approve the burn in your wallet's sheet. Once it is sent it can't be undone."
export const ADDRESS_SAVE_TITLE = "Save to my addresses"
export const ADDRESS_SAVE_NOTE = "The name stays in this wallet on this computer, never on chain."

/// What the box holds, as the bridge reads it: the `logoswd1…` code, else the `0x…` address (its
/// case kept), else "". A check and the tick belong to this value only.
export function addressBoxKey(text) {
    return sendBackCode(text) || sendBackAddress(text)
}

/// The address step's state, one place for what shows: {form, show (the address and its words),
/// canContinue, why (the line under a disabled button, or a box problem), checkNow (the box holds
/// a value not yet asked of the bridge)}. `s`: {input (the box), check (send_back_check's ok
/// answer with `key`, the box value it was asked for), checking, error (a refusal, plain words),
/// ticked, asking (the plan under way), canAddress (the bridge takes a 0x… address)}.
/// `form`: "empty" | "bad" | "checking" | "refused" | "ready".
export function addressStep(s) {
    var st = s || {}
    var raw = String(st.input || "").trim()
    var code = sendBackCode(raw), address = sendBackAddress(raw)
    var key = code || address
    var r = function(form, why, extra) { return Object.assign({ form: form, show: false, canContinue: false, why: why, checkNow: false, key: key }, extra || {}) }
    if (raw === "")
        return r("empty", "Paste a code or an address, or choose a previous address.")
    if (key === "")
        return r("bad", "That isn't a withdraw-to code (logoswd1…) or an Ethereum address (0x and 40 characters).")
    if (code === "" && st.canAddress === false)
        return r("bad", "This LEZ Bridge reads only the bridge page's code (logoswd1…). Update it to paste an address.")
    var check = st.check && typeof st.check === "object" ? st.check : null
    if (check !== null && String(check.key || "") === key) {
        var why = st.asking ? "" : st.ticked ? "" : "Tick “" + ADDRESS_TICK + "” to continue."
        return r("ready", why, { show: true, canContinue: !!st.ticked && !st.asking })
    }
    if (st.checking)
        return r("checking", "Checking the address…")
    if (st.error && String(st.errorKey || key) === key)
        return r("refused", String(st.error))
    return r("checking", "Checking the address…", { checkNow: true })
}

/// The previous addresses offered under the box: [{address, short, nickname, title, sub, words,
/// saved}], each address once (case aside), in the bridge's order. From `address_book_list`
/// (`{addresses: [...]}`), or with an older bridge from `send_back_recipients` (`{recipients:
/// [...]}`: no names, no words). An entry without a name says how it is known.
export function addressBookRows(value) {
    var v = value && typeof value === "object" ? value : {}
    var list = Array.isArray(v.addresses) ? v.addresses : Array.isArray(v.recipients) ? v.recipients : Array.isArray(value) ? value : []
    var seen = {}
    var out = []
    list.forEach(function(x) {
        var a = x ? sendBackAddress(String(x.address || "")) : ""
        if (a === "" || seen[a.toLowerCase()]) return
        seen[a.toLowerCase()] = true
        var nick = String(x.nickname || "").trim()
        var short = String(x.short || "") || (a.substr(0, 6) + "…" + a.substr(38))
        var words = String(x.words_text || (Array.isArray(x.words) ? x.words.join(" · ") : "") || "")
        out.push({ address: a, short: short, nickname: nick, saved: x.saved === true || nick !== "",
                   title: nick !== "" ? nick : "Sent to before", sub: short + (words !== "" ? " · " + words : ""), words: words })
    })
    return out
}
/// The previous address the box holds now, or null: the same checksummed address (an all-small
/// copy is not it: the bridge refuses an address without its checksum).
export function addressBookChosen(rows, input) {
    var key = sendBackAddress(input)
    if (key === "") return null
    return (Array.isArray(rows) ? rows : []).filter(function(x) { return x.address === key })[0] || null
}

/// A short name for an address (local to this wallet): "" when it can be saved, else the reason.
/// 1–24 characters: letters, digits, spaces, dots, dashes, underscores (the bridge checks the same).
export function nicknameProblem(text) {
    var t = String(text || "").trim()
    if (t === "") return "Give it a short name, such as main or ledger."
    if (t.length > 24) return "Keep the name to 24 characters or fewer."
    if (!/^[A-Za-z0-9 ._-]+$/.test(t)) return "Use letters, digits, spaces, dots, dashes or underscores."
    return ""
}
/// "Save to my addresses" is offered on a send-back's screen once its burn has gone out (its
/// first send to that address), while the address has no name in this wallet and the bridge
/// keeps names. `s`: {can, stage (sendBackProgress stage), recipient, rows (addressBookRows)}.
export function addressSaveOffered(s) {
    var st = s || {}
    if (!st.can || sendBackAddress(st.recipient) === "") return false
    if (["planned", "approve", "checking", "burn_unclear", ""].indexOf(String(st.stage || "")) >= 0) return false
    var known = addressBookChosen(st.rows, st.recipient)
    return !(known !== null && known.nickname !== "")
}
/// `address_book_save`'s answer: {ok, line, kind, rows}.
export function addressSaveReply(value, nickname) {
    var v = value && typeof value === "object" ? value : {}
    var name = String(nickname || "").trim()
    if (v.ok === true)
        return { ok: true, line: "Saved as “" + String((v.entry && v.entry.nickname) || name) + "”. " + ADDRESS_SAVE_NOTE, kind: "done", rows: addressBookRows(v) }
    var e = v.error && typeof v.error === "object" ? v.error : { code: "", message: String(v.error || "") }
    var words = { bad_nickname: nicknameProblem(name) || "That name can't be used.", bad_address: "That address can't be saved.",
                  nickname_taken: "Another address already has that name. Choose another.",
                  full: "Your list of addresses is full (50). Remove one in Settings → Bridge first." }
    var code = String(e.code || "").split(":")[0]
    return { ok: false, line: e.message ? String(e.message) : (words[code] || "It wasn't saved."), kind: "problem", rows: null }
}

// ── Remove a stale receive or send-back from the card (WALLET-ROADMAP item 1). Offered only where
//    removing can't lose money; the bridge checks again at the press (Sepolia for a receive's
//    commitment, the bridge test network for a send-back's exit) and removes in the same call, or
//    refuses. A deposited, unclaimed receive is never offered. ──

/// Whether a card row offers Remove, from what this window last read: a receive whose code has no
/// deposit seen ("waiting") or that is claimed; a send-back never proposed to the wallet (planned,
/// no wallet job, no burn sent) or released. `kind`: "receive" | "send_back"; `progress`: the row's
/// receiveProgress / sendBackProgress; `status`: its last status; `job`: a private burn's wallet job.
export function removeOffered(kind, progress, status, job) {
    var p = progress || {}, st = status || {}
    if (kind === "receive")
        return p.stage === "waiting" || p.stage === "claimed"
    if (p.stage === "released") return true
    if (p.stage !== "planned") return false
    if (st.burn_tx) return false
    // A private burn proposed to the wallet: only once its job is known to have ended (rejected,
    // lapsed, failed); the bridge then reads the chain for the exit before it removes anything.
    if (job && job.state === "running") return false
    if (st.wallet_job && !(job && job.state)) return false
    return true
}
/// `receive_remove` / `send_back_remove`'s answer, as the card's line: {removed, line, kind}.
/// The bridge's own words when it gives them; a wait (amber) when it couldn't read the chain.
export function removeReply(value, kind) {
    var v = value && typeof value === "object" ? value : {}
    var code = String(v.code || "")
    var receive = kind === "receive"
    var words = {
        no_deposit: "No deposit was made for this code. Removed.",
        claimed: "Already claimed. Removed from the list.",
        deposited: "A deposit was made for this code and isn't claimed yet, so it stays.",
        never_burned: "Nothing was burned for this send-back. Removed.",
        released: "Already released on Ethereum. Removed from the list.",
        in_flight: "A burn for this send-back is on its way, so it stays.",
        with_wallet: "The burn is waiting in your wallet. Reject it there first; this send-back stays.",
        unknown: "This one can't be checked here, so it stays.",
        not_found: "It was already gone from this computer.",
        unreachable: receive ? "Couldn't read Sepolia just now, so nothing was removed. Try again in a moment."
                             : "Couldn't read the LEZ testnet just now, so nothing was removed. Try again in a moment."
    }
    var line = v.text ? String(v.text) : (words[code] || (v.removed === true ? "Removed." : "It stays: the bridge didn't remove it."))
    if (v.removed === true || code === "not_found")
        return { removed: true, line: line, kind: "done" }
    // A read that didn't answer is a wait; a row kept because money is on its way is a plain fact
    // (not a failure: there is nothing to do but let it finish); anything else is a problem.
    var wait = ["unreachable", "busy", "rate_limited"].indexOf(code) >= 0
    var kept = ["deposited", "in_flight", "with_wallet", "unknown"].indexOf(code) >= 0
    return { removed: false, line: line, kind: wait ? "waiting" : kept ? "" : "problem" }
}

// ── Move wrapped tokens between accounts on the bridge test network (LEZ 0.4; roadmap 12) ──
//
// The names module checks and sends (`bridge_token_send`, bridge_send.rs); these say what the
// screen shows. Amounts stay decimal text all the way: no JS number holds 18 decimals exactly.

/// `text` typed in the token's unit ("1.2") as base units for `decimals` (digits, no leading
/// zeros), or null when it isn't an amount. The module reads it again, the same way.
export function unitsText(text, decimals) {
    var typed = String(text === null || text === undefined ? "" : text).trim()
    var places = Number(decimals) || 0
    var m = /^(\d*)(?:\.(\d*))?$/.exec(typed)
    if (!m || (m[1] === "" && (m[2] === undefined || m[2] === "")))
        return null
    var fraction = m[2] || ""
    if (fraction.length > places)
        return null
    var digits = (m[1] + fraction + "0".repeat(places - fraction.length)).replace(/^0+/, "")
    return digits === "" ? null : digits
}

/// Whether decimal text `a` is more than `b` (both digits).
function moreThan(a, b) {
    var x = String(a || "0").replace(/^0+(?=\d)/, ""), y = String(b || "0").replace(/^0+(?=\d)/, "")
    return x.length !== y.length ? x.length > y.length : x > y
}

/// Why the amount typed can't be moved, or "": `held` is the base units the account holds.
export function moveAmountProblem(text, decimals, held, symbol) {
    var typed = String(text || "").trim()
    if (typed === "")
        return ""
    if (/^-/.test(typed))
        return typed + " is negative. Enter an amount above 0."
    if (!/^\d*\.?\d*$/.test(typed) || typed === ".")
        return typed + " isn't an amount. Use digits and one point, such as 0.01."
    var fraction = (typed.split(".")[1] || "")
    if (fraction.length > (Number(decimals) || 0))
        return typed + " has more than " + (Number(decimals) || 0) + " digits after the point, the smallest unit of " + (symbol || "this token") + "."
    var base = unitsText(typed, decimals)
    if (base === null)
        return "Enter an amount above 0."
    if (held !== null && held !== undefined && moreThan(base, held))
        return "That's more than this account holds: " + decimalShown(held, decimals) + " " + (symbol || "") + "."
    return ""
}

/// The accounts the tokens can go to: the wallet's own public accounts on LEZ 0.4 but the one they
/// leave, each `{account, title, imported}`. `imported` lists the accounts imported into the wallet
/// (backup_status of lez-0.4): an imported account can't bridge back to Ethereum from here, so it is
/// marked; the phrase accounts come first.
export function moveTargets(own, from, imported) {
    var gone = String(from || "")
    var marked = Array.isArray(imported) ? imported : []
    var seen = {}
    var rows = (own || []).map(function(a) { return String(a && a.account !== undefined ? a.account : a) })
        .map(function(a) { return a.indexOf("/") < 0 ? "Public/" + a : a })
        .filter(function(a) { if (seen[a] || a === gone || a.indexOf("Public/") !== 0) return false; seen[a] = true; return true })
        .map(function(a) {
            var imp = marked.indexOf(a) >= 0
            return { account: a, title: "Public account " + keyShown(a.replace(/^Public\//, "")), imported: imp,
                     sub: imp ? "Imported: can't bridge back to Ethereum from here" : "From your recovery phrase: can bridge back to Ethereum" }
        })
    return rows.filter(function(r) { return !r.imported }).concat(rows.filter(function(r) { return r.imported }))
}

/// The imported public accounts of the LEZ 0.4 wallet, from backup_status.
export function importedAccounts(backup, net) {
    var nets = backup && Array.isArray(backup.networks) ? backup.networks : []
    var one = nets.filter(function(n) { return n && n.id === (net || "lez-0.4") })[0]
    return one && Array.isArray(one.accounts) ? one.accounts.filter(function(a) { return a && a.imported === true && a.account }).map(function(a) { return String(a.account) }) : []
}

/// Where the tokens go, as typed: "" for nothing yet, else a problem or "".
export function moveToProblem(text, from) {
    var typed = String(text || "").trim()
    if (typed === "")
        return ""
    if (/^Private\//.test(typed))
        return "Moving wrapped tokens to a private account isn't in the wallet yet: choose a public account."
    var bare = typed.replace(/^Public\//, "")
    if ("Public/" + bare === String(from || ""))
        return "That's the account the tokens leave from. Choose another one."
    if (/^Public\//.test(typed) && !/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(bare))
        return "That isn't an account ID: it's Public/ and then letters and digits."
    return ""
}

/// The fee line of the sheet: who pays and how much, from the check's ended job (`fee`) and the
/// test LEZ the paying account holds (`native`, digits, or null when not read).
export function moveFeeLine(plan, check, native) {
    var payer = plan ? idShort(plan.fee_payer) : "the account"
    if (!check || check.state === "checking")
        return "Paid by " + payer + " in test LEZ. Checking how much…"
    var about = check.fee && check.fee.about ? grouped(check.fee.about) : ""
    var most = check.fee && check.fee.at_most ? grouped(check.fee.at_most) : ""
    var held = native !== null && native !== undefined && native !== "" ? " (it holds " + grouped(native) + ")" : ""
    if (about === "")
        return "Paid by " + payer + " in test LEZ" + held + "."
    return "About " + about + " test LEZ" + (most !== "" && most !== about ? ", at most " + most : "") + ", paid by " + payer + held + ". The bridge's relay pays only for claims and burns."
}

/// Who the move pays, in words: an LNS name with the account the check resolved (and its forward),
/// or the account. Before the check has resolved a name: the name and "checking".
export function moveToLine(plan, check) {
    if (!plan)
        return ""
    var paid = check && check.to_account ? String(check.to_account) : (plan.paid ? String(plan.paid) : "")
    var fwd = check && check.forwarded_to ? clean(check.forwarded_to) : (plan.forwarded_to ? clean(plan.forwarded_to) : "")
    if (!plan.to_name)
        return idShort(paid !== "" ? paid : plan.to)
    var name = clean(plan.to_name)
    if (paid === "")
        return name + "'s public account (checking which…)"
    return name + "'s public account " + idShort(paid) + (fwd !== "" ? ": " + name + " forwards to " + fwd + ", so this pays " + fwd : "")
}

/// The arguments the send goes with: the check's own, but to the account the check resolved (a
/// name is never looked at again); null when the check gave no account for a name.
export function moveSendArgs(check) {
    if (!check || !Array.isArray(check.args) || check.args.length !== 5)
        return null
    var args = check.args.slice()
    if (check.to_account)
        args[4] = String(check.to_account)
    else if (check.plan && check.plan.to_name)
        return null
    return args
}

/// How a send's start failed: "busy" (not taken: press again), "unclear" (no answer in time: it may
/// have been taken) or "refused".
export function moveStartFailure(message, busyText, noAnswerText) {
    var m = String(message || "")
    if (m === busyText || /^The wallet is busy/.test(m))
        return "busy"
    if (m === noAnswerText || /^No answer from the wallet yet/.test(m))
        return "unclear"
    return "refused"
}

/// What to do when a move's outcome isn't known.
export const MOVE_UNCLEAR = "No answer in time: the move may have gone through. Check the balance on the card before moving again; a new move needs a new Review."

/// The line after the move ended: done with its block, sent but not confirmed, or why not.
export function moveResultLine(plan, ended) {
    if (!ended)
        return { kind: "", text: "" }
    if (ended.state === "done" && !ended.problem) {
        var what = plan ? plan.amount_shown + " " + plan.symbol + (plan.bridge_label ? " (" + plan.bridge_label + ")" : "") : "The tokens"
        var to = plan ? moveToLine(plan, null) : ""
        return { kind: "done", text: "Moved " + what + " to " + to + (ended.block !== null && ended.block !== undefined ? ", in block " + ended.block : "") + "." }
    }
    if (ended.state === "unclear")
        return { kind: "waiting", text: String(ended.problem || MOVE_UNCLEAR) + (ended.tx ? " Its transaction: " + clean(ended.tx) + "." : "") }
    return { kind: "problem", text: String(ended.problem || "The move didn't go through.") }
}

// ── Signed withdraw-to codes (rfp-022 WALLET-ROADMAP item 9) ──

export const SIGNED_LINE = "Signed by this address on the bridge page. Still compare the four words."
export const UNSIGNED_LINE = "Not signed: compare the four words."

/// The line under the four words on Bridge to Ethereum, step 2, from `send_back_check`: `{kind,
/// text}`. The LEZ Bridge module checked the signature (a broken one never gets here: it is refused
/// with its words). A bridge module from before signed codes says nothing of it: no line.
export function signatureLine(check) {
    if (!check || (check.signed !== true && check.signed !== false))
        return { kind: "", text: "" }
    return check.signed === true ? { kind: "done", text: SIGNED_LINE } : { kind: "", text: UNSIGNED_LINE }
}

// ── Imported accounts on Receive from Ethereum (test of 2026-11-18) ──

/// The bridge's one-time notice for an imported account (`account_notice` on the deposit code's
/// answer), for the card itself: plain text, at most 400 characters, or "".
export function importedNoticeLine(result) {
    var t = result && result.account_notice ? String(result.account_notice) : ""
    t = t.replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, " ").replace(/\s+/g, " ").trim()
    return t.length > 400 ? t.substr(0, 399) + "…" : t
}

/// Where the deposit's secret comes from, said once and truly: an imported account's from the
/// recovery phrase (the bridge's `account_notice` says so), every other account's from its own key.
export function receiveSecretLine(result) {
    var imported = !!(result && result.account_notice)
    return (imported ? "The wallet makes this deposit's secret from your recovery phrase, because this account was imported; this app never sees it."
                     : "The wallet makes this deposit's secret from your account's own key; this app never sees it.")
        + " The page gets only a code: the amount, the vault and a commitment that hides which account receives it."
}

// ── A burn's Ethereum address, checked (F; the names module's burn_opening.rs) ──

/// The approval sheet's address line for a burn, from the request's `burn_opening` (the names module
/// recomputed the exit commitment from the LEZ Bridge's opening and its own key): "" when the request
/// has none (an older LEZ Bridge or names module: the sheet keeps its "sealed" line). Fixed words
/// around values the module checked; every value cleaned.
export function burnAddressLine(request) {
    var o = request && request.burn_opening ? request.burn_opening : null
    if (!o)
        return ""
    if (o.checked === true)
        return "Ethereum address: " + clean(o.recipient) + ", checked by this wallet against the burn's exit commitment, with the token and amount burned. Its four words: "
            + clean(o.words_text) + ". Compare them on the bridge page with that Ethereum wallet connected."
            + (o.max_relay_fee_text ? (o.max_relay_fee === "0" ? " No relay fee: the address gets the whole " + clean(o.at_least_text) + " (less the vault's own fee)."
                : " A relay may keep up to " + clean(o.max_relay_fee_text) + "; the address gets at least " + clean(o.at_least_text) + " (less the vault's own fee).") : "")
    return "Ethereum address: sealed in the burn's exit commitment; the wallet can't check it here. " + clean(o.why || "")
}

/// The checked address in two halves (to read back), or [] when it isn't checked.
export function burnAddressHalves(request) {
    var o = request && request.burn_opening ? request.burn_opening : null
    return o && o.checked === true && Array.isArray(o.recipient_halves) ? o.recipient_halves.map(clean) : []
}

// ── Import account (item D; the names module's account_import.rs) ──

export const IMPORT_WARNING = "Paste a key only from a wallet you own, on this computer. Anyone who sees it can spend from that account."
export const IMPORT_COVER_LINE = "Your recovery phrase won't bring an imported account back: keep its key or a backup of this wallet. Bridged ETH claimed into it can't be bridged back to Ethereum from here; move it to an account of your recovery phrase first (Move)."

/// The line after an import: the account and the module's one-time notice, in fixed words around it.
export function importResultLine(value) {
    var v = value || {}
    var account = clean(v.account)
    if (!/^Public\//.test(account))
        return "Imported."
    return "Imported " + (v.label ? clean(v.label) + " (" + idShort(account) + ")" : "public account " + idShort(account)) + ". " + clean(v.notice || "")
}

// ── ERC-20 as a first-class path (rfp-022 docs/ERC20-PATH.md): one token table per bridge, so
// Receive from Ethereum, Bridge to Ethereum and the card handle any token the bridge registers
// (USDC, USDT, DAI, WETH …), not only wETH and dUSDC. ──

/// The Ethereum address of native ETH in the bridge's registry.
export const ETH_ADDRESS = "0x0000000000000000000000000000000000000000"
/// The demo USDC's address, for the fixed lists below.
const DUSDC_ADDRESS = "0xac207b9bfebf3ef7c26297ea6abadeeccc4aa71e"

function sameAddress(a, b) {
    return String(a || "").toLowerCase() === String(b || "").toLowerCase() && String(a || "") !== ""
}

/// The symbol a bridged token has on LEZ (the card's): native ETH arrives as wETH; an ERC-20 keeps
/// its own symbol (dUSDC stays dUSDC, USDC stays USDC), so the two names already shown never change.
export function wrappedSymbol(ethToken, symbol) {
    return sameAddress(ethToken, ETH_ADDRESS) ? "wETH" : String(symbol || "")
}

/// The base-unit value of the smallest of `denoms` ([{value}]), "" when none.
function smallestValue(denoms) {
    var at = smallestDenom(denoms)
    var d = (denoms || []).filter(function(x) { return Number(x.index) === at })[0]
    return d ? String(d.value) : ""
}

/// One bridge's tokens: [{ethToken, symbol, card, decimals, definition, frozen, denoms: [{index,
/// value, text}]}]. From its `registry()` value when it answered (both chains), else
/// `deploymentTokens` (the LEZ Bridge's `config().deployment.tokens`: the bridge code's list),
/// else the fixed ETH and dUSDC of the bridge test network. `symbol` is the bridge module's (what
/// `make_*_deposit_request` and `send_back_plan` take); `card` the wrapped one (wrappedSymbol).
/// A token without denominations is left out (nothing to offer).
export function bridgeTokens(registry, deploymentTokens) {
    var reg = registry && Array.isArray(registry.tokens) ? registry.tokens.filter(function(t) { return t && t.symbol }) : []
    var dep = Array.isArray(deploymentTokens) ? deploymentTokens.filter(function(t) { return t && t.symbol }) : null
    var fromRegistry = function(t) {
        var decimals = Number(t.decimals)
        var denoms = (Array.isArray(t.denoms) ? t.denoms : []).map(function(d, i) {
            var value = String(d && d.value !== undefined ? d.value : "")
            return { index: d && d.index !== undefined ? Number(d.index) : i, value: value, text: String((d && d.text) || withDecimals(value, decimals)) }
        }).filter(function(d) { return /^[0-9]+$/.test(d.value) })
        return { ethToken: String(t.eth_token || "").toLowerCase(), symbol: String(t.symbol), card: wrappedSymbol(t.eth_token, t.symbol), decimals: decimals,
                 definition: String(t.definition || ""), frozen: !!(t.freeze && t.freeze.eth_deposits === true), delisted: t.registered === false, denoms: denoms }
    }
    var fromDeployment = function(t) {
        var decimals = Number(t.decimals)
        var denoms = (Array.isArray(t.denoms) ? t.denoms : []).map(function(v, i) { return { index: i, value: String(v), text: withDecimals(String(v), decimals) } })
            .filter(function(d) { return /^[0-9]+$/.test(d.value) })
        return { ethToken: String(t.eth_token || "").toLowerCase(), symbol: String(t.symbol), card: wrappedSymbol(t.eth_token, t.symbol), decimals: decimals,
                 definition: String(t.definition || ""), frozen: false, delisted: false, denoms: denoms }
    }
    var rows = []
    if (dep !== null) {
        // Per token of the chosen bridge (review-branches-3 erc20 #4): the registry's row when it
        // has amounts; the bridge code's own amounts only when the vault wasn't read for the token
        // (no row, or `registered` unknown); a token the vault was read for and gave no amounts
        // is left out (no deposit to offer).
        dep.forEach(function(t) {
            var r = reg.filter(function(x) { return sameAddress(x.eth_token, t.eth_token) })[0]
            var row = r ? fromRegistry(r) : null
            if (row && row.denoms.length > 0) rows.push(row)
            else if (!r || r.registered === null || r.registered === undefined) rows.push(fromDeployment(t))
        })
        reg.forEach(function(x) {
            if (!dep.some(function(t) { return sameAddress(t.eth_token, x.eth_token) })) rows.push(fromRegistry(x))
        })
    } else
        rows = reg.map(fromRegistry)
    rows = rows.filter(function(t) { return t.denoms.length > 0 })
    // The fixed bridge test network list only when nothing survives and the bridge gave no list.
    if (rows.length === 0 && dep === null) {
        rows = [
            { ethToken: ETH_ADDRESS, symbol: "ETH", card: "wETH", decimals: 18, definition: "", frozen: false, delisted: false, denoms: SEND_BACK_FALLBACK.wETH.denoms },
            { ethToken: DUSDC_ADDRESS, symbol: "dUSDC", card: "dUSDC", decimals: 6, definition: "", frozen: false, delisted: false, denoms: SEND_BACK_FALLBACK.dUSDC.denoms }
        ].map(function(t) { return Object.assign({}, t, { denoms: t.denoms.map(function(v, i) { return { index: i, value: v, text: withDecimals(v, t.decimals) } }) }) })
    }
    return rows
}

/// A token's identity: its Ethereum address (lowercase), or "sym:<symbol>" for a row with none.
export function tokenKey(t) {
    var a = t ? String(t.ethToken || t.eth_token || "").toLowerCase() : ""
    return a !== "" ? a : "sym:" + String(t && t.symbol || "")
}

/// A card asset's identity for Send back: its definition, else its Ethereum address, else its
/// symbol (a row from an older Names that named neither).
export function assetId(asset) {
    if (!asset) return ""
    if (asset.definition) return "def:" + String(asset.definition)
    if (asset.ethToken) return String(asset.ethToken).toLowerCase()
    return "sym:" + String(asset.symbol || "")
}

/// Whether source row `row` is the one picked (`account` + `asset`): same account, same token.
export function sameSource(account, asset, row) {
    return !!asset && !!row && String(account || "") === String(row.account || "") && assetId(asset) === assetId(row.asset)
}

/// The token Bridge to Ethereum hands `send_back_plan`: the one its amounts were found from
/// (sendBackKnown), by Ethereum address, so what is shown is what is submitted (review-branches-3
/// erc20 #1); "" when the asset isn't a token of the table (then nothing is offered either).
export function sendBackToken(asset, tokens) {
    var k = sendBackKnown(asset, tokens)
    return k ? (k.ethToken || k.symbol) : ""
}

/// What Send back knows of a card asset row: {symbol (the bridge's), ethToken, decimals, denoms:
/// [{index, value}]}, from `tokens` (bridgeTokens) by definition, then Ethereum address, then card
/// symbol; else the fixed SEND_BACK_FALLBACK by card symbol; else null (not offered).
export function sendBackKnown(asset, tokens) {
    if (!asset) return null
    // Without a table (an older bridge): the fixed list, still matched by address first.
    var list = Array.isArray(tokens) && tokens.length > 0 ? tokens : bridgeTokens(null, null)
    var t = null
    if (asset.definition)
        t = list.filter(function(x) { return x.definition !== "" && x.definition === asset.definition })[0] || null
    if (!t && asset.ethToken)
        t = list.filter(function(x) { return sameAddress(x.ethToken, asset.ethToken) })[0] || null
    // A card symbol only for an asset that names neither (never when its ids found nothing).
    if (!t && !asset.definition && !asset.ethToken) {
        var same = list.filter(function(x) { return x.card === asset.symbol })
        t = same.length === 1 ? same[0] : null
    }
    if (!t && asset.definition && !asset.ethToken && (!Array.isArray(tokens) || tokens.length === 0)) {
        // an older bridge's fixed list has no definitions: by the card symbol, once
        var fixed = list.filter(function(x) { return x.card === asset.symbol })
        t = fixed.length === 1 && fixed[0].definition === "" ? fixed[0] : null
    }
    if (!t) return null
    return { symbol: t.symbol, ethToken: t.ethToken, decimals: t.decimals, definition: t.definition, denoms: t.denoms.map(function(d) { return { index: d.index, value: d.value } }) }
}

/// The card's symbol for a token row of `bridge_net_balances`: the Names module names a token it
/// doesn't know by its Ethereum address; the chosen bridge's table names it (wrappedSymbol).
function cardSymbol(t, tokens) {
    var sym = String(t.symbol || "")
    if (!/^0x[0-9a-fA-F]{40}$/.test(sym)) return sym
    var listed = (Array.isArray(tokens) ? tokens : []).filter(function(x) { return (t.definition && x.definition === String(t.definition)) || sameAddress(x.ethToken, t.eth_token || sym) })[0]
    return listed ? listed.card : sym.substr(0, 6) + "…" + sym.substr(38)
}

/// The token Receive asks for: `chosen` when the list has it and it isn't paused, else ETH, else
/// the first token that isn't paused; "" when there is none (a bridge without ETH no longer
/// leaves an empty amount row).
export function receiveTokenNow(list, chosen) {
    var open = receiveTokensOpen(list)
    var pick = function(key) { return open.filter(function(t) { return tokenKey(t) === key })[0] }
    var t = pick(String(chosen || "").toLowerCase()) || pick(ETH_ADDRESS) || open[0]
    return t ? tokenKey(t) : ""
}

/// The symbol of token `key` in `list` (for the amount chips), "" when it isn't there.
export function receiveSymbolOf(list, key) {
    var t = (Array.isArray(list) ? list : []).filter(function(x) { return tokenKey(x) === String(key || "") })[0]
    return t ? String(t.symbol) : ""
}

/// What `make_*_deposit_request` is given for token `key`: its Ethereum address (the module
/// matches it exactly), or its symbol for a row with none.
export function receiveTokenArg(list, key) {
    var t = (Array.isArray(list) ? list : []).filter(function(x) { return tokenKey(x) === String(key || "") })[0]
    return t ? (t.ethToken || t.symbol) : ""
}

/// When the token the person pressed can't be asked for any more (paused, delisted or gone after
/// the registry was read), the line that says the choice changed and why; "" otherwise
/// (review-branches-3 erc20 #3). The amount starts on the smallest again (Main.qml).
export function receiveSwitchNote(list, pressedKey, nowKey, pressed) {
    if (!pressed || String(pressedKey || "") === String(nowKey || "")) return ""
    var all = Array.isArray(list) ? list : []
    var was = all.filter(function(x) { return tokenKey(x) === String(pressedKey || "") })[0]
    var name = was ? String(was.symbol) : "The token you chose"
    var why = !was ? " is no longer offered by this bridge" : was.delisted ? " is no longer accepted by this bridge's vault" : " deposits are paused on this bridge for now"
    var now = receiveSymbolOf(all, nowKey)
    return now !== "" ? name + why + ", so " + now + " is chosen instead, at its smallest amount. Choose again if you want another."
        : name + why + ", and this bridge offers no other token right now."
}

/// The tokens Receive offers (not paused) and one plain line naming the paused ones ("" if none).
export function receiveTokensOpen(list) {
    return (Array.isArray(list) ? list : []).filter(function(t) { return t && !t.frozen && !t.delisted })
}
export function receivePausedLine(list) {
    var paused = (Array.isArray(list) ? list : []).filter(function(t) { return t && t.frozen }).map(function(t) { return String(t.symbol) })
    if (paused.length === 0) return ""
    return "Deposits of " + paused.join(" and ") + " are paused on this bridge for now."
}

/// The deposit step's three lines for `symbol`: an ERC-20 is approved first on the page (exactly
/// the amount), then deposited; ETH is one transaction.
export function receiveDepositSteps(result, tokens) {
    // The code's own token: its Ethereum address when the reply carries it, else the one table row
    // with its symbol, else by the symbol's text.
    var r = result && typeof result === "object" ? result : { symbol: result }
    var addr = String((r.deposit && r.deposit.eth_token) || r.eth_token || "")
    var symbol = String(r.symbol || "")
    var same = (Array.isArray(tokens) ? tokens : []).filter(function(x) { return x.symbol === symbol })
    var isToken = addr !== "" ? !sameAddress(addr, ETH_ADDRESS) : same.length === 1 ? !sameAddress(same[0].ethToken, ETH_ADDRESS) : String(symbol || "ETH") !== "ETH"
    if (!isToken) return RECEIVE_DEPOSIT_STEPS
    return [RECEIVE_DEPOSIT_STEPS[0], RECEIVE_DEPOSIT_STEPS[1],
            "Approve exactly the amount there, then deposit (your Ethereum wallet asks twice). Then come back here and press Check now."]
}

/// A private send-back source's chip: "2if1EJ…6HUC · 0.1 wETH · private", or with no balance
/// listed "2if1EJ…6HUC · USDT · private" (one chip per token, so the token is always named).
export function privateSourceLabel(row) {
    if (!row) return ""
    var amount = String(row.amount || "")
    return idShort(row.account) + " · " + (amount !== "" ? amount + " " : "") + String(row.symbol || "") + " · private"
}

/// privateSendBackSources with the chosen bridge's tokens: a row per private account and token it
/// holds (token_source_holdings), else, when the wallet lists nothing for it, a row per token with
/// every amount (the wallet's simulation checks the balance when it proves the burn).
function privateSendBackSourcesOf(accounts, holdings, tokens, burns) {
    var out = [], held = [], reading = false
    var sources = Array.isArray(holdings) ? holdings : []
    // The token sources that list a token's definition (a module that says which it lists:
    // `definitions`, and whether its read was made: `read`). What they read is what the account
    // holds of it, none included; a token none lists is one the wallet can't read.
    // A source whose read failed and isn't being made again (`read: false`, not `updating`) can't
    // be read: it counts as not listing the token.
    var covering = function(t) {
        return t.definition === "" ? [] : sources.filter(function(src) {
            return src && Array.isArray(src.definitions) && src.definitions.indexOf(t.definition) >= 0 && !(src.read === false && src.updating !== true)
        })
    }
    privateAccounts(accounts).forEach(function(acct) {
        var id = acct.replace(/^Private\//, "")
        var rowsOf = function(list) {
            var r = []
            list.forEach(function(src) {
                ;((src && src.holdings) || []).forEach(function(h) {
                    if (String(h.account || "").replace(/^(Private|Public)\//, "") === id && someAmount(String(h.balance || "0"))) r.push(h)
                })
            })
            return r
        }
        var found = []    // [{token, h}] read as held
        var unread = []   // tokens no source lists
        tokens.forEach(function(t) {
            var cover = covering(t)
            if (cover.length > 0) {
                if (cover.some(function(src) { return src.read === false })) {
                    reading = true
                    held.push({ account: acct, symbol: t.card, why: "reading" })
                    return
                }
                var h = rowsOf(cover).filter(function(h) { return String(h.definition || "") === t.definition })[0]
                if (h) found.push({ token: t, h: h })
                return
            }
            unread.push(t)
        })
        // The tokens no source lists: matched as before (by definition, else the card's or the
        // bridge's symbol when only one token has it).
        rowsOf(sources).forEach(function(h) {
            var sym = String(h.symbol || "")
            var byDef = h.definition ? unread.filter(function(x) { return x.definition !== "" && x.definition === String(h.definition) }) : []
            var byCard = byDef.length > 0 || h.definition ? [] : unread.filter(function(x) { return x.card === sym })
            var bySym = byDef.length > 0 || byCard.length > 0 || h.definition ? [] : unread.filter(function(x) { return x.symbol === sym })
            var t = byDef[0] || (byCard.length === 1 ? byCard[0] : null) || (bySym.length === 1 ? bySym[0] : null)
            if (t && found.every(function(k) { return tokenKey(k.token) !== tokenKey(t) }))
                found.push({ token: t, h: h })
        })
        var assets = found.map(function(k) {
            return { symbol: k.token.card, base: String(k.h.balance), amount: withDecimals(String(k.h.balance), Number(k.h.decimals) || k.token.decimals), definition: k.token.definition, ethToken: k.token.ethToken, "private": true }
        })
        // Nothing read as held: every token no source lists, at every amount (the wallet's
        // simulation checks the balance when it proves the burn).
        if (found.length === 0)
            assets = unread.map(function(t) { return { symbol: t.card, base: "", amount: "", definition: t.definition, ethToken: t.ethToken, "private": true, anyAmount: true } })
        assets.forEach(function(asset) {
            var t = tokens.filter(function(x) { return x.card === asset.symbol && x.definition === asset.definition })[0] || { symbol: asset.symbol, card: asset.symbol }
            var burn = burnOf(burns, acct, [t.symbol, t.card])
            if (burn === "pending" || (burn === "landed" && asset.anyAmount === true)) {
                held.push({ account: acct, symbol: asset.symbol, why: burn === "pending" ? "burning" : "unread" })
                return
            }
            out.push({ key: acct + "|" + assetId(asset), account: acct, symbol: asset.symbol, amount: asset.amount, asset: asset, "private": true })
        })
    })
    return { rows: out, reading: reading, held: held }
}

// ── LEZ 0.4 LNS Registry v8 helpers (plain decimal strings: Qt QML has no big integers) ──

/// Exact arbitrary-length decimal division by 40, rounded up (`ceil(n / 40)`),
/// used for the 2.5% marketplace treasury fee. Returns null for non-digit input.
export function divCeil40(digits) {
    var x = String(digits === null || digits === undefined ? "" : digits).trim().replace(/^0+(?=\d)/, "")
    if (!/^\d+$/.test(x))
        return null
    if (x === "0")
        return "0"
    var q = ""
    var rem = 0
    for (var i = 0; i < x.length; i++) {
        rem = rem * 10 + (x.charCodeAt(i) - 48)
        var d = Math.floor(rem / 40)
        rem = rem % 40
        if (q !== "" || d > 0)
            q += String(d)
    }
    if (q === "")
        q = "0"
    return rem > 0 ? addDigits(q, "1") : q
}

/// Exact marketplace split for a listing price (minimum 40):
/// `{price, fee, seller}` where fee = ceil(price / 40) (2.5% treasury)
/// and seller = price - fee (97.5% seller payout). Returns null if invalid or < 40.
export function saleSplit(priceDigits) {
    var p = String(priceDigits === null || priceDigits === undefined ? "" : priceDigits).trim().replace(/^0+(?=\d)/, "")
    if (!/^\d+$/.test(p) || !atLeast(p, "40"))
        return null
    var fee = divCeil40(p)
    var seller = subDigits(p, fee)
    if (fee === null || seller === null)
        return null
    return { price: p, fee: fee, seller: seller }
}

/// Plain-English label for a registration/renewal term.
export function termLabel(term) {
    switch (String(term || "").trim().toLowerCase()) {
    case "30d": return "30 days"
    case "1y": return "1 year"
    case "5y": return "5 years"
    case "permanent": return "Permanent"
    default: return String(term || "")
    }
}

/// Selected term's pricing breakdown from `quote_registration`'s reply:
/// `{mode, base, premium, total, label}`, or null if no quote yet.
export function quotePrice(quote, term) {
    if (!quote || typeof quote !== "object")
        return null
    var chosen = String(term || quote.term || "1y")
    if (quote.mode === "deposit") {
        if (quote.deposit === null || quote.deposit === undefined)
            return null
        var dep = String(quote.deposit)
        return { mode: "deposit", base: dep, premium: "0", total: dep, label: termLabel(chosen) }
    }
    var prices = quote.prices && typeof quote.prices === "object" ? quote.prices : {}
    // No price in the reply is no price, never 0.
    var given = prices[chosen] !== undefined && prices[chosen] !== null ? prices[chosen] : quote.base_price
    if (given === undefined || given === null || given === "")
        return null
    var base = String(given)
    var premium = String(quote.rerelease_premium || "0")
    var total = addDigits(base, premium) || base
    return { mode: String(quote.mode || "fee"), base: base, premium: premium, total: total, label: termLabel(chosen) }
}

/// Plain-English status line for a name's expiry, 30-day grace period, and 21-day re-release premium.
export function graceAndPremiumText(record, nowMs) {
    if (!record || typeof record !== "object")
        return ""
    if (record.permanent || record.never)
        return "Permanent — never expires"
    var now = Number(nowMs) || 0
    if (record.in_grace) {
        var left = record.grace_ends ? Math.max(0, Math.round((Number(record.grace_ends) - now) / 1000)) : 0
        return left > 0
            ? "In 30-day grace period (" + durationWords(left) + " left to renew before re-release)."
            : "In 30-day grace period. Renew now to keep it."
    }
    if (record.lapsed)
        return "Lapsed — after grace, anyone can register it with a 21-day falling re-release premium."
    if (record.expires) {
        var rem = Math.max(0, Math.round((Number(record.expires) - now) / 1000))
        return rem > 0 ? "Active (" + durationWords(rem) + " remaining)" : "Expired"
    }
    return ""
}

/// Whether the name opted out of the public LNS sites directory (`discover=off`).
export function discoverIsOff(record) {
    if (!record || typeof record !== "object")
        return false
    if (record.discover_off === true)
        return true
    return !!(record.texts && typeof record.texts.discover === "string" && record.texts.discover.trim().toLowerCase() === "off")
}

/// Validation for a subname label (`<label>.<parent>`): 1-32 chars a-z, 0-9, hyphens,
/// no leading/trailing hyphen, no `--`. Returns "" when valid.
export function subnameLabelProblem(label) {
    var s = String(label === null || label === undefined ? "" : label).trim().toLowerCase()
    if (s === "")
        return "Enter a subname label, such as blog."
    if (s.length > 32)
        return "A subname label is at most 32 characters."
    if (!/^[a-z0-9-]+$/.test(s))
        return "Use lowercase letters, digits, or hyphens only."
    if (s.charAt(0) === "-" || s.charAt(s.length - 1) === "-")
        return "A subname label can't start or end with a hyphen."
    if (s.indexOf("--") >= 0)
        return "A subname label can't contain two hyphens in a row (--)."
    return ""
}

/// Validation for a marketplace listing price (whole number >= 40). Returns "" when valid.
export function listingPriceProblem(text) {
    var read = amountRead(text)
    if (read.problem !== "")
        return read.problem
    if (!atLeast(read.digits, "40"))
        return "The minimum listing price is 40."
    return ""
}

// ── LEZ v0.4.1 payment addresses & shared recipient parsing ─────────────
// Mirrors `basecamp-module/rust-lib/src/pay_address.rs` in pure ES5/ES6 JS
// (no 64-bit integer extensions, no reserved-word dot access) so Receive, Send,
// and future 0.19.3 Send LEZ screens share one self-checking implementation.

export const PAY_ADDRESS_PREFIX = "lezpay:"
export const RECEIVE_CODE_PREFIX = "lez:"
export const PAY_TEXT_KEY = "pay"
export const UNSEEN_ACCOUNT_MSG =
    "This account is new on LEZ: ask for its initial key (66 characters starting 00) and paste that instead."

var SHA256_K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
]

var B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

function rotr32(x, shift) {
    return ((x >>> shift) | (x << (32 - shift))) >>> 0
}

function sha256Bytes(input) {
    var len = input.length
    var total = ((len + 9 + 63) >> 6) << 6
    var padded = new Array(total)
    for (var i = 0; i < total; i++) padded[i] = 0
    for (var j = 0; j < len; j++) padded[j] = input[j] & 0xff
    padded[len] = 0x80
    var bits = len * 8
    var hi = Math.floor(bits / 4294967296) >>> 0
    var lo = bits >>> 0
    padded[total - 8] = (hi >>> 24) & 0xff
    padded[total - 7] = (hi >>> 16) & 0xff
    padded[total - 6] = (hi >>> 8) & 0xff
    padded[total - 5] = hi & 0xff
    padded[total - 4] = (lo >>> 24) & 0xff
    padded[total - 3] = (lo >>> 16) & 0xff
    padded[total - 2] = (lo >>> 8) & 0xff
    padded[total - 1] = lo & 0xff

    var h0 = 0x6a09e667, h1 = 0xbb67ae85, h2 = 0x3c6ef372, h3 = 0xa54ff53a
    var h4 = 0x510e527f, h5 = 0x9b05688c, h6 = 0x1f83d9ab, h7 = 0x5be0cd19
    var w = new Array(64)

    for (var off = 0; off < total; off += 64) {
        for (var k = 0; k < 16; k++) {
            var p = off + k * 4
            w[k] = (((padded[p] << 24) | (padded[p + 1] << 16) | (padded[p + 2] << 8) | padded[p + 3]) >>> 0)
        }
        for (var m = 16; m < 64; m++) {
            var s0 = (rotr32(w[m - 15], 7) ^ rotr32(w[m - 15], 18) ^ (w[m - 15] >>> 3)) >>> 0
            var s1 = (rotr32(w[m - 2], 17) ^ rotr32(w[m - 2], 19) ^ (w[m - 2] >>> 10)) >>> 0
            w[m] = (w[m - 16] + s0 + w[m - 7] + s1) >>> 0
        }
        var a = h0, b = h1, c = h2, d = h3, e = h4, f = h5, g = h6, h = h7
        for (var r = 0; r < 64; r++) {
            var S1 = (rotr32(e, 6) ^ rotr32(e, 11) ^ rotr32(e, 25)) >>> 0
            var ch = ((e & f) ^ ((~e) & g)) >>> 0
            var t1 = (h + S1 + ch + SHA256_K[r] + w[r]) >>> 0
            var S0 = (rotr32(a, 2) ^ rotr32(a, 13) ^ rotr32(a, 22)) >>> 0
            var maj = ((a & b) ^ (a & c) ^ (b & c)) >>> 0
            var t2 = (S0 + maj) >>> 0
            h = g; g = f; f = e; e = (d + t1) >>> 0
            d = c; c = b; b = a; a = (t1 + t2) >>> 0
        }
        h0 = (h0 + a) >>> 0; h1 = (h1 + b) >>> 0; h2 = (h2 + c) >>> 0; h3 = (h3 + d) >>> 0
        h4 = (h4 + e) >>> 0; h5 = (h5 + f) >>> 0; h6 = (h6 + g) >>> 0; h7 = (h7 + h) >>> 0
    }
    var words = [h0, h1, h2, h3, h4, h5, h6, h7]
    var out = new Array(32)
    for (var q = 0; q < 8; q++) {
        out[q * 4] = (words[q] >>> 24) & 0xff
        out[q * 4 + 1] = (words[q] >>> 16) & 0xff
        out[q * 4 + 2] = (words[q] >>> 8) & 0xff
        out[q * 4 + 3] = words[q] & 0xff
    }
    return out
}

function asciiBytes(str, padTo) {
    var out = []
    for (var i = 0; i < str.length; i++) out.push(str.charCodeAt(i) & 0xff)
    while (out.length < padTo) out.push(0)
    return out
}

var LEZ_SCHNORR_PREFIX = asciiBytes("/LEE/v0.3/AccountId/Public/Schn/", 32)
var LEZ_PUBLIC_PREFIX = asciiBytes("/LEE/v0.3/AccountId/Public/", 32)
// `Schnorr::commit` (networks/lez-versions.json `key_commitment_schnorr`, the same in v0.4.0 and v0.4.1).
var LEZ_KEY_COMMIT_PREFIX = asciiBytes("/LEE/v0.3/KeyCommitment/Schnorr/", 32)

function encodeBase58_32(input) {
    var zeros = 0
    while (zeros < 32 && input[zeros] === 0) zeros++
    var digits = []
    for (var i = zeros; i < 32; i++) {
        var carry = input[i] & 0xff
        for (var d = 0; d < digits.length; d++) {
            carry += digits[d] << 8
            digits[d] = carry % 58
            carry = Math.floor(carry / 58)
        }
        while (carry > 0) {
            digits.push(carry % 58)
            carry = Math.floor(carry / 58)
        }
    }
    var out = ""
    for (var z = 0; z < zeros; z++) out += "1"
    for (var k = digits.length - 1; k >= 0; k--) out += B58_ALPHABET.charAt(digits[k])
    return out
}

function decodeBase58_32(text) {
    if (typeof text !== "string" || text.length === 0 || text.length > 44)
        return null
    var zeros = 0
    while (zeros < text.length && text.charAt(zeros) === "1") zeros++
    if (zeros > 32)
        return null
    var bytes = []
    for (var i = zeros; i < text.length; i++) {
        var digit = B58_ALPHABET.indexOf(text.charAt(i))
        if (digit < 0)
            return null
        var carry = digit
        for (var j = 0; j < bytes.length; j++) {
            carry += bytes[j] * 58
            bytes[j] = carry & 0xff
            carry = carry >>> 8
        }
        while (carry > 0) {
            if (bytes.length >= 32)
                return null
            bytes.push(carry & 0xff)
            carry = carry >>> 8
        }
    }
    if (zeros + bytes.length !== 32)
        return null
    var out = new Array(32)
    for (var z = 0; z < zeros; z++) out[z] = 0
    for (var k = 0; k < bytes.length; k++) out[zeros + k] = bytes[bytes.length - 1 - k]
    return out
}

function decodeHex33(text) {
    if (typeof text !== "string" || !/^[0-9a-fA-F]{66}$/.test(text))
        return null
    var out = new Array(33)
    for (var i = 0; i < 33; i++)
        out[i] = parseInt(text.substr(i * 2, 2), 16)
    return out
}

/// Derives the LEZ v0.4.1 base58 account ID from a 66-hex Schnorr initial key (`00...`),
/// matching `AccountId::for_initial_key`. Returns "" for an invalid key or unknown key type.
export function keyAccountId(keyHex) {
    var key = decodeHex33(String(keyHex === null || keyHex === undefined ? "" : keyHex).trim())
    if (!key || key[0] !== 0)
        return ""
    var keyHash = sha256Bytes(LEZ_SCHNORR_PREFIX.concat(key.slice(1)))
    return encodeBase58_32(sha256Bytes(LEZ_PUBLIC_PREFIX.concat(keyHash)))
}

/// The 66-hex initial key of a 64-hex x-only Schnorr public key at nonce 0, the key the phone app's Receive
/// gives after an account: `00` (Schnorr) and sha256(key commitment prefix ‖ key), as LEZ v0.4.1's
/// `key_state(secret, Schnorr, 0)` makes it (checked against vectors-0.4.1.json). "" for anything else.
export function publicKeyInitialKey(keyHex) {
    var text = String(keyHex === null || keyHex === undefined ? "" : keyHex).trim()
    if (!/^[0-9a-fA-F]{64}$/.test(text))
        return ""
    var key = []
    for (var i = 0; i < 32; i++)
        key.push(parseInt(text.substr(i * 2, 2), 16))
    var commitment = sha256Bytes(LEZ_KEY_COMMIT_PREFIX.concat(key))
    var out = "00"
    for (var j = 0; j < commitment.length; j++)
        out += (commitment[j] < 16 ? "0" : "") + commitment[j].toString(16)
    return out
}

/// Exactly a Logos Blockchain key (64 hex characters, `0x` allowed) and nothing else: what Basecamp's
/// Blockchain app and the phone app's Logos Blockchain Receive give. Never a LEZ account, and never an LNS
/// name (a name is at most 32 characters).
export function isChainKeyText(text) {
    return /^(?:0[xX])?[0-9a-fA-F]{64}$/.test(String(text === null || text === undefined ? "" : text).trim())
}

/// Why a LEZ or token Send can't go to `text` when it is a Logos Blockchain key, or "". `what`: what is sent
/// ("LEZ", or the token's symbol); `chainFrom`: whether Send's From offers a Logos Blockchain key.
export function lezToChainKeyProblem(text, what, chainFrom) {
    if (!isChainKeyText(text))
        return ""
    var sent = clean(String(what || "")).trim() || "LEZ"
    return "That's a Logos Blockchain address, for LOGOS on the main chain, not a LEZ account. To send " + sent
        + ", ask for their LEZ Receive code (in their wallet: LEZ, then Receive; it starts with Public/)"
        + (chainFrom ? "; to send LOGOS to it, pick Logos Blockchain under From." : ".")
}

/// Whether `text` is written as a LEZ account: `Public/…`, `Private/…`, a `lez:` or `lezpay:` code, an
/// account ID (base58, 32 bytes), an account ID with a key after it, or an initial key (66 hex starting 00).
export function isLezAccountText(text) {
    var t = String(text === null || text === undefined ? "" : text).trim()
    if (/^(Public|Private)\//.test(t) || t.indexOf(RECEIVE_CODE_PREFIX) === 0 || t.indexOf(PAY_ADDRESS_PREFIX) === 0)
        return true
    if (/^00[0-9a-fA-F]{64}$/.test(t))
        return true
    return decodeBase58_32(t.split(/\s+/)[0]) !== null
}

/// Why a Logos Blockchain Send can't go to `text` when it is a LEZ account, or "". `lezFrom`: whether
/// Send's From offers a LEZ account.
export function chainToLezProblem(text, lezFrom) {
    if (!isLezAccountText(text))
        return ""
    return "That's a LEZ account, not a Logos Blockchain address. "
        + (lezFrom ? "To send LEZ to it, pick a LEZ account under From." : "LOGOS can't be sent to it.")
}

/// Encodes a self-checking LEZ v0.4.1 payment address (`lezpay:<id>+<66-hex>`).
/// If `account` (`Public/<id>` or bare `<id>`) is given, refuses any mismatch and returns "".
export function encodePaymentAddress(account, keyHex) {
    var cleanKey = String(keyHex === null || keyHex === undefined ? "" : keyHex).trim().toLowerCase()
    var derived = keyAccountId(cleanKey)
    if (derived === "")
        return ""
    var bare = String(account === null || account === undefined ? "" : account).trim().replace(/^Public\//, "")
    if (bare !== "" && bare !== derived)
        return ""
    return PAY_ADDRESS_PREFIX + derived + "+" + cleanKey
}

/// Parses and self-checks a `lezpay:<id>+<66-hex>` payment address.
/// Returns `{ ok: true, account, publicAccount, key, encoded }` or `{ ok: false, error }`.
export function parsePaymentAddress(text) {
    var raw = String(text === null || text === undefined ? "" : text).trim()
    if (raw.indexOf(PAY_ADDRESS_PREFIX) !== 0)
        return { ok: false, error: "A payment address starts with " + PAY_ADDRESS_PREFIX + "." }
    var body = raw.substr(PAY_ADDRESS_PREFIX.length)
    var plus = body.indexOf("+")
    if (plus < 1 || body.indexOf("+", plus + 1) >= 0 || /\s/.test(body) || body.indexOf("/") >= 0)
        return { ok: false, error: "Invalid payment address: expected " + PAY_ADDRESS_PREFIX + "<account-id>+<initial-key-hex>." }
    var idPart = body.substr(0, plus)
    var keyPart = body.substr(plus + 1)
    if (!decodeBase58_32(idPart))
        return { ok: false, error: "Invalid payment address: account ID is not a valid 32-byte base58 ID." }
    var keyBytes = decodeHex33(keyPart)
    if (!keyBytes)
        return { ok: false, error: "Invalid payment address: initial key must be 66 hex characters (33 bytes)." }
    if (keyBytes[0] !== 0)
        return { ok: false, error: "Invalid payment address: initial key type isn't supported by LEZ (expected 0x00)." }
    var derived = keyAccountId(keyPart)
    if (derived !== idPart)
        return { ok: false, error: "Payment address mismatch: Public/" + idPart + " does not match its initial key (which derives Public/" + derived + ")." }
    var cleanKey = keyPart.toLowerCase()
    return {
        ok: true,
        account: idPart,
        publicAccount: "Public/" + idPart,
        key: cleanKey,
        encoded: PAY_ADDRESS_PREFIX + idPart + "+" + cleanKey
    }
}

/// Parses a bare 66-hex LEZ initial key (33 bytes, first byte 0x00) and derives its account ID.
/// Returns `{ ok: true, account, publicAccount, key }` or `{ ok: false, error }`.
export function parseInitialKey(text) {
    var raw = String(text === null || text === undefined ? "" : text).trim()
    var keyBytes = decodeHex33(raw)
    if (!keyBytes)
        return { ok: false, error: "Invalid initial key: expected 66 hex characters (33 bytes)." }
    if (keyBytes[0] !== 0)
        return { ok: false, error: "Invalid initial key: key type isn't supported by LEZ (expected 0x00)." }
    var derived = keyAccountId(raw)
    if (derived === "")
        return { ok: false, error: "Invalid initial key." }
    var cleanKey = raw.toLowerCase()
    return {
        ok: true,
        account: derived,
        publicAccount: "Public/" + derived,
        key: cleanKey
    }
}

/// Shortens an account ID as first 4 + "…" + last 4 characters (e.g. `Gs7x…zkNA`).
export function shortAccountId(account) {
    var bare = String(account === null || account === undefined ? "" : account).trim().replace(/^(Public|Private)\//, "")
    return bare.length > 10 ? bare.substr(0, 4) + "\u2026" + bare.substr(bare.length - 4) : bare
}

/// Review label for the Send "To" row. For a bare initial key (or legacy `lezpay:` address),
/// shows `"Account Gs7x…zkNA (from its initial key)"`.
export function recipientReviewLabel(text, opts) {
    var raw = String(text === null || text === undefined ? "" : text).trim()
    if (raw === "")
        return ""
    var parsed = parseRecipient(raw, opts)
    if (parsed.kind === "initial_key" || parsed.kind === "pay_address")
        return "Account " + shortAccountId(parsed.account) + " (from its initial key)"
    if (parsed.kind === "public")
        return parsed.publicAccount
    return raw
}

/// Shared recipient parser for Send screens (and 0.19.3 Send LEZ).
/// Accepts a bare 66-hex initial key (first byte 00), legacy `lezpay:<id>+<key>`, `Public/<id>`
/// (or bare mixed-case ID when `opts.acceptBarePublic` is true), `Public/<id> <initial key>` (what
/// Receive's QR code and the phone app's Receive say; refused unless the key is that account's),
/// `lez:<id>` and `lez:<id>?token=<definition>` (Receive's codes; the second only when
/// `opts.token` is that token), or an LNS name
/// (`alice`, `@alice`, `alice.lez`, `lns:alice`, `blog.alice`).
export function parseRecipient(text, opts) {
    var raw = String(text === null || text === undefined ? "" : text).trim()
    if (raw === "")
        return { kind: "empty", error: "" }
    if (raw.indexOf(PAY_ADDRESS_PREFIX) === 0) {
        var addr = parsePaymentAddress(raw)
        if (!addr.ok)
            return { kind: "invalid", error: addr.error }
        return { kind: "pay_address", account: addr.account, publicAccount: addr.publicAccount, key: addr.key, encoded: addr.encoded }
    }
    if (raw.indexOf(RECEIVE_CODE_PREFIX) === 0) {
        var code = /^lez:([1-9A-HJ-NP-Za-km-z]{32,44})(?:\?token=([1-9A-HJ-NP-Za-km-z]{32,44}))?$/.exec(raw)
        if (!code || !decodeBase58_32(code[1]))
            return { kind: "invalid", error: "That receive code isn't complete. Copy it again." }
        // A token's account is no place for LEZ or for another token.
        if (code[2] && code[2] !== String((opts && opts.token) || ""))
            return { kind: "invalid", error: opts && opts.token ? "That code is for receiving a different token." : "That code is for receiving a token, not LEZ." }
        return { kind: "public", account: code[1], publicAccount: "Public/" + code[1] }
    }
    var pair = /^(?:Public\/)?([1-9A-HJ-NP-Za-km-z]{32,44})\s+([0-9a-fA-F]+)$/.exec(raw)
    if (pair) {
        // The phone app's Receive may give the account's 64-hex public key: its initial key is made from it,
        // and taken only if that initial key is the account's (else the mismatch below).
        var pairKey = parseInitialKey(pair[2].length === 64 ? publicKeyInitialKey(pair[2]) : pair[2])
        if (!pairKey.ok)
            return { kind: "invalid", error: "The key after that account isn't an initial key. Ask for it again: 66 characters starting 00." }
        if (pairKey.account !== pair[1])
            return { kind: "invalid", error: "That initial key belongs to another account than the one before it. Ask for them again." }
        return { kind: "initial_key", account: pairKey.account, publicAccount: pairKey.publicAccount, key: pairKey.key }
    }
    if (raw.indexOf("Public/") === 0) {
        var pubId = raw.substr(7)
        if (pubId.indexOf("/") >= 0 || /\s/.test(pubId) || !decodeBase58_32(pubId))
            return { kind: "invalid", error: "That isn't a public account. It's Public/ and then the account ID, letters and digits." }
        return { kind: "public", account: pubId, publicAccount: "Public/" + pubId }
    }
    if (raw.indexOf("Private/") === 0) {
        return { kind: "private", error: "A private account can't be paid by its address: nobody but its holder knows its keys. Pay its name, or ask for a public account." }
    }
    // A bare 64-hex is a Logos Blockchain key, never a LEZ key or a name (a phone pair's key is read above).
    if (isChainKeyText(raw))
        return { kind: "invalid", chainKey: true, error: lezToChainKeyProblem(raw, (opts && opts.what) || "LEZ", false) }
    if (decodeHex33(raw)) {
        var init = parseInitialKey(raw)
        if (!init.ok)
            return { kind: "invalid", error: init.error }
        return { kind: "initial_key", account: init.account, publicAccount: init.publicAccount, key: init.key }
    }
    if (decodeBase58_32(raw)) {
        if (opts && opts.acceptBarePublic && /[A-Z]/.test(raw))
            return { kind: "public", account: raw, publicAccount: "Public/" + raw, bare: true }
        return { kind: "invalid", error: "To pay an account, write it as Public/ and then its ID, or paste its initial key (66 characters starting 00)." }
    }
    var name = raw.toLowerCase()
    if (name.indexOf("lns://") === 0) name = name.substr(6)
    else if (name.indexOf("lns:") === 0) name = name.substr(4)
    if (name.indexOf("@") === 0) name = name.substr(1)
    if (name.length > 4 && name.substr(name.length - 4) === ".lez") name = name.substr(0, name.length - 4)
    if (name.indexOf(".") >= 0) {
        var dot = name.indexOf(".")
        var label = name.substr(0, dot)
        var parent = name.substr(dot + 1)
        if (parent.indexOf(".") >= 0)
            return { kind: "invalid", error: "Subnames may only have one level (label.parent)." }
        if (name.length > 62)
            return { kind: "invalid", error: "Subname must be at most 62 characters." }
        var p1 = subnameLabelProblem(label)
        if (p1 !== "") return { kind: "invalid", error: p1 }
        var p2 = subnameLabelProblem(parent)
        if (p2 !== "") return { kind: "invalid", error: p2 }
    } else {
        var p0 = subnameLabelProblem(name)
        if (p0 !== "") return { kind: "invalid", error: p0 }
    }
    if (decodeBase58_32(name))
        return { kind: "invalid", error: name + " is also an account ID, so it can't be a name." }
    return { kind: "name", name: name }
}

/// Receive address card data for a public account (`Public/<id>`): returns
/// `{ shortAddress, paymentAddress, publicKey }`, self-checking the initial key against the ID.
/// Reads public key data only (never private keys).
export function receiveAddressInfo(walletAddress, cliAccounts, cliStatus) {
    var bare = String(walletAddress === null || walletAddress === undefined ? "" : walletAddress).trim().replace(/^Public\//, "")
    if (bare === "" && cliStatus && cliStatus["public"])
        bare = String(cliStatus["public"]).trim().replace(/^Public\//, "")
    if (bare === "" || /^Private\//.test(String(walletAddress || "")))
        return { shortAddress: "", paymentAddress: "", publicKey: "" }
    var shortAddress = "Public/" + bare
    var publicKey = ""
    var paymentAddress = ""
    var list = Array.isArray(cliAccounts) ? cliAccounts : []
    for (var i = 0; i < list.length; i++) {
        var row = list[i]
        if (!row || row.kind !== "public")
            continue
        if (String(row.account || "").replace(/^Public\//, "") === bare) {
            if (typeof row.payment_address === "string" && row.payment_address !== "") {
                var check = parsePaymentAddress(row.payment_address)
                if (check.ok && check.account === bare) {
                    paymentAddress = check.encoded
                    publicKey = check.key
                    break
                }
            }
            if (typeof row.public_key === "string" && row.public_key !== "") {
                var enc = encodePaymentAddress(bare, row.public_key)
                if (enc !== "") {
                    paymentAddress = enc
                    publicKey = row.public_key.trim().toLowerCase()
                    break
                }
            }
        }
    }
    if (paymentAddress === "" && cliStatus && typeof cliStatus === "object") {
        var statusBare = String(cliStatus["public"] || "").trim().replace(/^Public\//, "")
        if (statusBare === "" || statusBare === bare) {
            if (typeof cliStatus.payment_address === "string" && cliStatus.payment_address !== "") {
                var sc = parsePaymentAddress(cliStatus.payment_address)
                if (sc.ok && sc.account === bare) {
                    paymentAddress = sc.encoded
                    publicKey = sc.key
                }
            }
            if (paymentAddress === "" && typeof cliStatus.public_key === "string" && cliStatus.public_key !== "") {
                var se = encodePaymentAddress(bare, cliStatus.public_key)
                if (se !== "") {
                    paymentAddress = se
                    publicKey = cliStatus.public_key.trim().toLowerCase()
                }
            }
        }
    }
    return { shortAddress: shortAddress, paymentAddress: paymentAddress, publicKey: publicKey }
}

/// What Receive hands out for `account` on LEZ 0.4. `key`: its initial key (checked here against
/// the account); `rows`: the Assets read's accounts; `token`: the token's definition on a token's
/// tab. Returns `{ state, key, main, mainIsKey, line, copied, qr }` (`copied`: said after the main Copy):
///  - state "used", "new", "unknown" (not read yet, or the read failed), or "token";
///  - `main`, what the main Copy gives: the initial key only for an account known to be new, whose
///    first payment is refused without it. Send takes that key after the first payment too;
///  - `qr`: the phone app's scanner takes `Public/<id>`, alone or with the key after a space, and
///    not a bare key. A token's code keeps `lez:…?token=`, which no scanner takes for a LEZ account.
export function receiveOffer(account, key, rows, token) {
    var bare = String(account || "").trim().replace(/^Public\//, "")
    var none = { state: "unknown", key: "", main: "", mainIsKey: false, line: "", copied: "Copied.", qr: "" }
    var asAddress = "Copied. Paste it where you're asked for your address."
    if (!decodeBase58_32(bare))
        return none
    var address = "Public/" + bare
    if (token)
        return { state: "token", key: "", main: address, mainIsKey: false, line: "", copied: asAddress, qr: decodeBase58_32(String(token)) ? RECEIVE_CODE_PREFIX + bare + "?token=" + String(token) : "" }
    var read = parseInitialKey(key)
    var own = read.ok && read.account === bare ? read.key : ""
    var found = accountFound(rows, bare)
    if (found === true)
        return { state: "used", key: own, main: address, mainIsKey: false, line: "", copied: asAddress, qr: address }
    var isNew = found === false
    var noKey = "Names doesn't have that key from your wallet yet."
    return {
        state: isNew ? "new" : "unknown",
        key: own,
        main: isNew && own !== "" ? own : address,
        mainIsKey: isNew && own !== "",
        line: isNew
            ? (own !== "" ? "Your account is new on LEZ, so its first payment needs this key. Give it to whoever pays you first. It's safe to share."
                          : "Your account is new on LEZ. Its first payment needs its initial key, and the address alone won't do. " + noKey)
            : "Names can't tell yet whether this account is new on LEZ. If it is, its first payment needs its initial key. After that, the address is enough."
                + (own !== "" ? "" : " " + noKey),
        copied: isNew && own !== "" ? "Copied. Give it to whoever pays you first." : "Copied.",
        qr: own !== "" ? address + " " + own : ""
    }
}

/// What a Copy beside one of the person's own accounts gives, everywhere but Receive. On LEZ 0.4 it is what
/// Receive's main Copy gives (`receiveOffer`): the initial key for an account known to be new. `line` says what
/// was copied and why; it is "" where the account itself is copied and that is all there is to say (a used
/// account, one that holds LEZ, a private one, LEZ 0.3). `rows`: the Assets read's accounts.
export function ownAccountCopy(account, cliAccounts, cliStatus, rows, net) {
    var text = String(account || "")
    var plain = { text: text, isKey: false, line: "" }
    if (net !== "0.4" || /^Private\//.test(text))
        return plain
    var offer = receiveOffer(text, receiveAddressInfo(text, cliAccounts, cliStatus).publicKey, rows, "")
    if (offer.main === "" || offer.state === "used")
        return plain
    if (offer.mainIsKey)
        return { text: offer.main, isKey: true, line: "Copied your initial key, not your address. This account is new on LEZ, so its first payment needs the key. Give it to whoever pays you first." }
    if (offer.state === "new")
        return { text: text, isKey: false, line: "Copied your address, but it can't take the first LEZ payment. This account is new on LEZ, so that payment needs its initial key, and Names doesn't have that key from your wallet yet." }
    var bare = text.replace(/^Public\//, "")
    var holds = (Array.isArray(cliAccounts) ? cliAccounts : []).some(function(a) { return a && String(a.account || "").replace(/^Public\//, "") === bare && amountHolds(String(a.balance || "")) })
    if (holds)
        return plain
    return { text: text, isKey: false, line: "Copied your address. Names can't tell yet whether this account is new on LEZ. If it is, its first payment needs its initial key" + (offer.key !== "" ? ": Wallet > Accounts, Copy initial key." : ".") }
}

// ── Names Messages v1 ────────────────────────────────────────────────────

/// Delivery network state for the Messages header. Never says "unknown": maps any
/// non-online/non-offline state to "Connecting…".
export function msgNetworkState(status) {
    var raw = status && typeof status === "object" ? String(status.state || "").toLowerCase() : ""
    if (raw === "online")
        return { state: "online", label: "Online", kind: "ok" }
    if (raw === "offline")
        return { state: "offline", label: "Offline", kind: "problem" }
    if (raw === "other_network")
        return { state: "other_network", label: "Other network", kind: "problem" }
    return { state: "connecting", label: "Connecting…", kind: "busy" }
}

/// Why Messages is offline and what to do, in one plain line ("" unless offline): Basecamp's
/// messaging module not running (`presence` down), the node's own error, or not connected yet.
export function msgOfflineLine(status) {
    var st = status && typeof status === "object" ? status : {}
    if (String(st.state || "").toLowerCase() === "other_network")
        return "Another app started Basecamp's messaging on a different network, so nothing reaches you or leaves here. To fix it: close your other apps' tabs (Parallel Shelf, for example), quit Basecamp, open it again and open Names first. What you write waits until then."
    if (String(st.state || "").toLowerCase() !== "offline")
        return ""
    if (st.presence === "down")
        return "Basecamp's messaging module (delivery_module) isn't running, so nothing can be sent or received. Restart Basecamp; if it stays offline, reinstall Names in Basecamp's Apps, which brings it."
    var why = clean(st.error || "").trim()
    if (why !== "")
        return "The messaging node stopped: " + why.replace(/[.!?]+$/, "") + ". It tries again by itself; what you write waits and goes out once it's online."
    return "The messaging node isn't connected to the network yet. It keeps trying by itself; what you write waits and goes out once it's online."
}

/// This computer's messaging pass (RLN membership, 0.21.19) as one line for the Messages page
/// and the registration result screen: {state, phase, kind, text, retry, funds}.
/// state is "" (nothing to show: RLN off, or still offline), "active", "confirming", "in_progress",
/// "needs_funds", "refused" or "checking". When the module reports state "in_progress" with
/// phase "confirming" (rln_module state "pending"), kind is "waiting" (amber) and text is
/// "Messaging pass: confirming…". funds carries the account to fund and the amounts (base units)
/// only for "needs_funds", from the module's fields, never parsed from the sentence.
export function msgRlnLine(status) {
    var st = status && typeof status === "object" ? status : {}
    var r = st.rln && typeof st.rln === "object" ? st.rln : {}
    var state = String(r.state || "")
    var phase = String(r.phase || "")
    var none = { state: "", phase: "", kind: "", text: "", retry: false, funds: null }
    if (state === "" || state === "off" || String(st.state || "") === "offline")
        return none
    var text = clean(r.text || "").trim()
    if (state === "active") {
        var rate = Number(r.rate_limit) || 0
        var readyText = rate > 0
            ? "Messaging pass: ready (" + rate + " messages per 10 minutes)"
            : (text || "Messaging pass: ready")
        return { state: state, phase: "ready", kind: "done", text: readyText, retry: false, funds: null }
    }
    if (state === "confirming" || (state === "in_progress" && phase === "confirming"))
        return { state: "confirming", phase: "confirming", kind: "waiting", text: text || "Messaging pass: confirming…", retry: false, funds: null }
    if (state === "in_progress" || state === "checking")
        return { state: state, phase: "asking", kind: "working", text: text || "Messaging pass: asking…", retry: false, funds: null }
    if (state === "needs_funds") {
        var payer = clean(r.payer || "").toLowerCase()
        var required = clean(r.required || "")
        var funds = /^[0-9a-f]{64}$/.test(payer) && /^[0-9]+$/.test(required)
            ? { payer: payer, required: required, balance: /^[0-9]+$/.test(clean(r.balance || "")) ? clean(r.balance) : "" }
            : null
        if (funds)
            text += " Send " + grouped(funds.required) + " to " + funds.payer + (funds.balance !== "" ? " (it holds " + grouped(funds.balance) + ")." : ".")
        return { state: state, phase: "needs_funds", kind: "waiting", text: text || "No free messaging pass yet.", retry: true, funds: funds }
    }
    if (state === "refused")
        return { state: state, phase: "refused", kind: "problem", text: text || "No messaging pass yet.", retry: r.retry !== false, funds: null }
    return none
}

/// What to do for messages once a registration lands:
/// - When the register box was unticked (`turnOn !== true`), do nothing (keeps 0.21.18 privacy).
/// - When ticked, turn messages on for the new name; if the wallet had no main name yet, also
///   set the new name as main via `set_main_name` so the free-pass request can sign with it.
export function registerMsgPlan(turnOn, mainName) {
    if (turnOn !== true)
        return { turnOn: false, setMain: false }
    return { turnOn: true, setMain: clean(mainName || "").trim() === "" }
}

/// Label for the "Turn on messages" checkbox on the register sheet. When the wallet has no main
/// name yet, turning messages on also makes the new name the main name (starting a paid `set_text`
/// for the pay address), so the checkbox says so and quotes the same network fee as Make main.
export function registerMsgLabel(name, hasMain, feeQuote) {
    var base = "Turn on messages (gets this computer a messaging pass)"
    var alreadyHasMain = typeof hasMain === "string" ? clean(hasMain).trim() !== "" : !!hasMain
    if (alreadyHasMain)
        return base
    var who = clean(name || "").trim() || "this name"
    return "Turn on messages (gets this computer a messaging pass; also makes " + who + " your main name, " + makeMainCostWords(feeQuote) + ")"
}

/// The messaging-pass line shown under a registration result, agreeing with `msgRlnLine`.
/// Returns an empty line when the register checkbox was unticked (`passWanted !== true`) or
/// when RLN is off on the node. While the node is starting right after turning messages on
/// (before `msgStatus` turns online/connecting), shows "Messaging pass: asking…".
export function registerPassLine(status, passWanted) {
    var none = { state: "", phase: "", kind: "", text: "", retry: false, funds: null }
    if (passWanted !== true)
        return none
    var line = msgRlnLine(status)
    if (line.state !== "")
        return line
    var st = status && typeof status === "object" ? status : {}
    var r = st.rln && typeof st.rln === "object" ? st.rln : {}
    if (String(r.state || "") === "off")
        return none
    if (String(st.presence || "") === "down")
        return { state: "offline", phase: "", kind: "problem", text: msgOfflineLine(st), retry: false, funds: null }
    return { state: "asking", phase: "asking", kind: "working", text: "Messaging pass: asking…", retry: false, funds: null }
}

/// If the page notice is a finished registration result whose pass should show (`passWanted`),
/// returns that name; otherwise "".
export function registerResultNoticeName(notice, registerResults) {
    var shown = clean(notice || "").trim()
    if (shown === "" || !registerResults || typeof registerResults !== "object")
        return ""
    var keys = Object.keys(registerResults)
    for (var i = 0; i < keys.length; i++) {
        var name = keys[i]
        var res = registerResults[name]
        if (res && res.kind === "done" && res.passWanted === true && clean(res.text || "").trim() === shown)
            return name
    }
    return ""
}

/// Whether a landed registration is waiting on its messaging pass to finish, so the app polls
/// `msg_status` at Messages cadence (5 s) until the pass is ready, off, or needs the user
/// (`needs_funds` / `refused`).
export function registerPassPollingNeeded(registerResults, msgStatus) {
    if (!registerResults || typeof registerResults !== "object")
        return false
    var wanted = false
    var keys = Object.keys(registerResults)
    for (var i = 0; i < keys.length; i++) {
        var res = registerResults[keys[i]]
        if (res && res.kind === "done" && res.passWanted === true) {
            wanted = true
            break
        }
    }
    if (!wanted)
        return false
    var st = msgStatus && typeof msgStatus === "object" ? msgStatus : {}
    var r = st.rln && typeof st.rln === "object" ? st.rln : {}
    var state = String(r.state || "")
    return state !== "active" && state !== "off" && state !== "needs_funds" && state !== "refused"
}

/// Short readable fingerprint for a 64-hex messaging address ("abcd1234…ef567890").
export function msgShortAddress(addr) {
    var s = clean(addr || "").replace(/^msg:/i, "").replace(/^k:/i, "").toLowerCase()
    if (/^[0-9a-f]{64}$/.test(s))
        return s.substr(0, 8) + "…" + s.substr(s.length - 8)
    if (s.length > 20)
        return s.substr(0, 8) + "…" + s.substr(s.length - 8)
    return s
}

/// Shareable `msg:<64 hex>` form of a messaging address, or "" if invalid.
export function msgShareAddress(addr) {
    var s = clean(addr || "").replace(/^msg:/i, "").replace(/^k:/i, "").toLowerCase()
    return /^[0-9a-f]{64}$/.test(s) ? "msg:" + s : ""
}

/// The line at the top of the side bar: the main name, or what is known instead (0.26.13). The main
/// name is a setting of this computer: a wallet can hold names and have none. `held`: the names the
/// wallet is known to hold; `known`: its list has been read once.
export function ownNameLine(main, o) {
    if (main !== "")
        return main
    if (o.welcome)
        return "Welcome"
    if (o.saved !== "")
        return o.saved
    if (o.held > 0)
        return "No main name yet"
    return o.known || !o.registry ? "No name on this computer yet" : "Looking for your names…"
}

/// Why the module holds a registration's step back: the server's last block is old, nothing was sent (0.26.14).
export function serverBehind(why) {
    return /server is behind/.test(String(why || ""))
}

/// What is said once step 1 is sent; `minutes`: the wait the module chose (15 on a server that is behind).
export function commitSentLine(name, term, minutes) {
    var wait = Number(minutes) || 5
    return "Step 1 of 2 sent for " + name + " (" + term + "). " + (wait > 5 ? "The network's server is behind, so the wait is " + wait + " minutes instead of 5" : "A public commit waits 5 minutes")
        + "; step 2 then goes out by itself while Names is open. Names shows it."
}

/// A press that came before Names had read its own tool: nothing was done, so it is asked again (0.26.14).
export function stillStarting(message, busy) {
    return message === busy || /^still reading .*updates in a moment/i.test(String(message || ""))
}

/// The registration pressed and not answered yet, as kept in the module's settings (0.26.14): closed
/// meanwhile, Names says once that nothing was sent. `{name, registry}` or null.
export const REGISTER_BEGUN_KEY = "register_begun"
export function registerBegunRead(text) {
    try {
        var kept = JSON.parse(String(text || "null"))
        return kept && typeof kept.name === "string" && /^[a-z0-9-]{1,64}$/.test(kept.name) && typeof kept.registry === "string" ? { name: kept.name, registry: kept.registry } : null
    } catch (error) { return null }
}

/// The line for it once the names and registrations of `registry` are read, or "".
export function registerBegunLine(kept, registry, names, pending) {
    if (!kept || kept.registry !== registry || names.concat(pending).some(function(n) { return n.name === kept.name }))
        return ""
    return "Your registration of " + kept.name + " wasn't sent. Press Register again."
}

/// The names somebody asked to turn messages on for while registering, as kept in the module's settings
/// until that is done or declined (0.26.13): at most 20, each a name.
export const MSG_WANTED_KEY = "msg_wanted"
export function msgWantedRead(text) {
    var list = []
    try { list = JSON.parse(String(text || "[]")) } catch (error) { return [] }
    return (Array.isArray(list) ? list : []).filter(function(n, i, all) { return typeof n === "string" && /^[a-z0-9-]{1,64}$/.test(n) && all.indexOf(n) === i }).slice(-20)
}

/// The one of them to offer now: held, not handled by this window's own registration (`mine`), and not on already.
export function msgWantedOffer(wanted, heldNames, mine, status) {
    if (!status)
        return ""
    var held = heldNameStrings(heldNames)
    return wanted.filter(function(n) { return held.indexOf(n) >= 0 && mine[n] === undefined && !(status.turned_on === true && status.main_name === n) })[0] || ""
}

export function msgWantedLine(name, hasMain, feeQuote) {
    var said = "You asked to turn on messages for " + name + ", and that isn't done yet. ", cost = changeCost(feeQuote)
    if (hasMain)
        return said + "It " + makeMainCostWords(feeQuote) + "."
    return said + "That also makes it your main name. " + (cost > 0
        ? "Each of the two changes may cost about " + grouped(String(cost)) + " LEZ, about " + grouped(String(2 * cost)) + " LEZ together."
        : "Each of the two changes may cost a network fee.")
}

/// The Add box's answer for a name that isn't added: free to register, or somebody else's.
export function addNameAnswer(result) {
    if (!result.notYours)
        return result.line
    return /not registered|isn't registered/i.test(result.line) ? result.name + " isn't registered to anyone. To make it yours, register it."
        : "No account in this wallet holds " + result.name + ". It belongs to another account, or to another wallet of yours."
}

/// Top switch card summary for Messages: no name, no main name, still looking, Off, Checking…, or On.
/// `heldNames` null means the list hasn't been read yet: nobody is told then to get a name.
/// When `heldNames` (array of held name strings or `{name}` entries) is supplied,
/// only a name held by this wallet can be turned on (never falls back to another name),
/// and a cleared main name produces the exact plain notice line.
export function msgHeaderSummary(status, mainName, heldNames, feeQuote) {
    var st = status && typeof status === "object" ? status : {}
    var hasHeldList = Array.isArray(heldNames)
    var heldSet = {}
    if (hasHeldList) {
        for (var i = 0; i < heldNames.length; i++) {
            var item = heldNames[i]
            if (typeof item === "string") {
                var s = clean(item)
                if (s !== "") heldSet[s] = true
            } else if (item && typeof item === "object" && item.name && !item.lapsed && !item.failed && !item.registering && item.held !== false && !item.not_held && !item.other_wallet) {
                var n = clean(item.name)
                if (n !== "") heldSet[n] = true
            }
        }
    }
    var cleared = clean(st.cleared_main_name || "")
    var stName = clean(st.main_name || "")
    var uiName = clean(mainName || "")
    var name = stName !== "" ? stName : uiName
    // The module reads the chain and drops a main name this wallet lost (`cleared_main_name`). While
    // it still reports the name, the list here is only behind: nothing is said to be lost.
    var moduleKeeps = stName !== "" && stName === name
    var listBehind = hasHeldList && !heldSet[name]
    if (hasHeldList && name !== "" && !heldSet[name] && !moduleKeeps) {
        // Card name is not held by this wallet: never fall back to another name; explain why.
        return {
            hasName: true,
            name: name,
            turnedOn: false,
            checking: false,
            canTurnOn: false,
            whyDisabled: name + " is not held by this wallet.",
            clearedMainName: name,
            clearedNotice: name + " is no longer held by this wallet — choose a main name",
            title: "Messages for " + name + ": Off",
            subtitle: name + " is no longer held by this wallet — choose a main name",
            buttonLabel: "Turn on messages"
        }
    }
    if (!name) {
        var clearedNotice = cleared !== "" ? cleared + " is no longer held by this wallet — choose a main name" : ""
        var holds = Object.keys(heldSet)
        if (cleared === "" && (heldNames === null || holds.length > 0))
            return {
                hasName: false,
                name: "",
                turnedOn: false,
                checking: heldNames === null,
                canTurnOn: false,
                whyDisabled: "",
                clearedMainName: "",
                clearedNotice: "",
                title: heldNames === null ? "Looking for your names…" : "Choose your main name",
                subtitle: heldNames === null ? "This can take a minute."
                    : (holds.length === 1 ? "You hold " + holds[0] + ", and it isn't your main name on this computer yet." : "You hold " + holds.length + " names, and none is your main name on this computer yet.")
                        + " People write to you by your main name. Press a name to make it main: it " + makeMainCostWords(feeQuote) + ".",
                buttonLabel: ""
            }
        return {
            hasName: false,
            name: "",
            turnedOn: false,
            checking: false,
            canTurnOn: false,
            whyDisabled: cleared !== "" ? cleared + " is not held by this wallet." : "This wallet has no name on this computer yet.",
            clearedMainName: cleared,
            clearedNotice: clearedNotice,
            title: cleared !== "" ? "Choose a main name" : "No name on this computer yet",
            subtitle: cleared !== "" ? clearedNotice : "Already have a name? Add it under Names, don't register it again. Or get one there. Then people can write to you by name.",
            buttonLabel: "Go to Names"
        }
    }
    if (st.turned_on === true) {
        return {
            hasName: true,
            name: name,
            turnedOn: true,
            checking: false,
            canTurnOn: false,
            whyDisabled: "",
            clearedMainName: "",
            clearedNotice: "",
            title: "Messages for " + name + ": On",
            subtitle: "People can write to " + name + ".",
            buttonLabel: ""
        }
    }
    if (st.main_checking === true || !status || listBehind) {
        return {
            hasName: true,
            name: name,
            turnedOn: false,
            checking: true,
            canTurnOn: false,
            whyDisabled: "",
            clearedMainName: "",
            clearedNotice: "",
            title: "Messages for " + name + ": Checking…",
            subtitle: "Reading " + name + " from the chain. This can take a minute.",
            buttonLabel: ""
        }
    }
    return {
        hasName: true,
        name: name,
        turnedOn: false,
        checking: false,
        canTurnOn: true,
        whyDisabled: "",
        clearedMainName: "",
        clearedNotice: "",
        title: "Messages for " + name + ": Off",
        subtitle: "Turn on messages to publish your messaging address on " + name + ".",
        buttonLabel: "Turn on messages"
    }
}

/// Display title for a conversation row or thread header.
export function msgConvoTitle(convo) {
    if (!convo || typeof convo !== "object")
        return ""
    var peer = clean(convo.peer_name || "")
    if (peer)
        return peer
    // the internal id is "d:<name>" or "a:<address>": never shown as it is
    var id = String(convo.id || "")
    if (id.indexOf("d:") === 0 && clean(id.substr(2)))
        return clean(id.substr(2))
    if (id.indexOf("a:") === 0)
        id = id.substr(2)
    return msgShortAddress(convo.peer_address || id)
}

/// Target string to pass to `msg_send(to, text)` for an open conversation.
export function msgConvoTarget(convo) {
    if (!convo || typeof convo !== "object")
        return ""
    var peer = clean(convo.peer_name || "")
    if (peer)
        return peer
    // a conversation whose name wasn't filled in: its id is "d:<name>"; an address one goes as before
    var id = String(convo.id || "")
    if (!convo.peer_address && id.indexOf("d:") === 0 && clean(id.substr(2)))
        return clean(id.substr(2))
    return msgShareAddress(convo.peer_address || convo.id || "")
}

/// Delivery / verification mark for one message bubble.
export function msgStateInfo(msg, netState) {
    var m = msg && typeof msg === "object" ? msg : {}
    if (m.direction === "out") {
        // Sent while the header says Offline would contradict it: the node took it, and it is
        // said so until the network is back (0.21.6). Without `netState`, as before.
        if (m.state === "sent" && netState !== undefined && netState !== "online")
            return { mark: "✓", label: "Handed to the messaging node", failed: false, waiting: false, unverified: false, reason: "" }
        if (m.state === "sent")
            return { mark: "✓", label: "Sent", failed: false, waiting: false, unverified: false, reason: "" }
        if (m.state === "failed")
            return { mark: "!", label: "Not sent", failed: true, waiting: false, unverified: false, reason: clean(m.error || "") }
        return { mark: "◷", label: "Sending…", failed: false, waiting: true, unverified: false, reason: "" }
    }
    if (m.verified === true)
        return { mark: "", label: "", failed: false, waiting: false, unverified: false, reason: "" }
    return { mark: "Not verified", label: "Not verified", failed: false, waiting: false, unverified: true, reason: "" }
}

/// Warning banner text when a pinned contact's on-chain `msg` address or post-quantum key changed.
export function msgAddressChangedText(convo) {
    if (!convo || !convo.address_changed)
        return ""
    var peer = clean(convo.peer_name || convo.name || "This contact")
    var cur = convo.peer_address || convo.address || ""
    var next = convo.changed_to && convo.changed_to !== cur ? msgShortAddress(convo.changed_to) : ""
    return peer + "'s messaging address changed" + (next ? " to " + next : "") + ". Sending is paused until you accept the new address."
}

/// Keeps line breaks in a message body while removing control characters.
export function msgBodyText(text) {
    return String(text || "").replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F-\u009F\u200E\u200F\u202A-\u202E\u2066-\u2069]/g, "")
}

// ── Messages: selecting across bubbles, and the size of the words (0.26.1) ─────────

/// The sizes A− and A+ step through; the app's own size is 1.
export const MSG_SCALES = [0.85, 1, 1.15, 1.3, 1.5, 1.75, 2]
/// The setting that keeps it (app_settings).
export const MSG_SCALE_KEY = "messages_text_size"

/// The kept size, or 1 for anything that isn't one of ours.
export function msgScaleRead(value) {
    var n = Number(value)
    return MSG_SCALES.indexOf(n) >= 0 ? n : 1
}

/// The next size up (`by` 1) or down (-1); the same one at either end.
export function msgScaleStep(scale, by) {
    var at = MSG_SCALES.indexOf(msgScaleRead(scale)) + by
    return MSG_SCALES[Math.max(0, Math.min(MSG_SCALES.length - 1, at))]
}

/// What is selected between two ends `{id, pos}`, in the order shown: `{from, fromPos, to, toPos}`
/// (places in `messages`), or null when nothing is. Ends go by message id, so a message that
/// arrives meanwhile moves nothing.
export function msgSelRange(messages, a, b) {
    if (!Array.isArray(messages) || !a || !b)
        return null
    var i = messages.findIndex(function(m) { return m.id === a.id })
    var j = messages.findIndex(function(m) { return m.id === b.id })
    if (i < 0 || j < 0 || (i === j && a.pos === b.pos))
        return null
    var ahead = i < j || (i === j && a.pos < b.pos)
    return ahead ? { from: i, fromPos: a.pos, to: j, toPos: b.pos } : { from: j, fromPos: b.pos, to: i, toPos: a.pos }
}

/// The selected part of message `index` of `length` characters, `[start, end]`, or null.
export function msgSelPart(range, index, length) {
    if (!range || index < range.from || index > range.to)
        return null
    var start = index === range.from ? Math.min(range.fromPos, length) : 0
    var end = index === range.to ? Math.min(range.toPos, length) : length
    return end > start ? [start, end] : null
}

/// The selected words, each message on its own line.
export function msgSelText(messages, range) {
    if (!range)
        return ""
    var out = []
    for (var i = range.from; i <= range.to && i < messages.length; i++) {
        var text = msgBodyText(messages[i].text)
        var part = msgSelPart(range, i, text.length)
        if (part)
            out.push(text.slice(part[0], part[1]))
    }
    return out.join("\n")
}

/// The word at `pos`, `[start, end]` (a double click).
export function msgWordAt(text, pos) {
    var start = pos, end = pos
    while (start > 0 && !/\s/.test(text[start - 1])) start--
    while (end < text.length && !/\s/.test(text[end])) end++
    return [start, end]
}

// ── Main name ownership & pending registration cleanup (0.19.19) ─────────

/// Whether a name-list entry belongs to another wallet or is not a held name of this wallet.
function isOtherWalletOrUnheld(entry) {
    if (!entry || typeof entry !== "object")
        return true
    var name = clean(entry.name || "")
    if (name === "")
        return true
    if (entry.failed === true || entry.registering === true)
        return true
    if (entry.held === false || entry.not_held === true || entry.other_wallet === true)
        return true
    var state = clean(entry.state || "").toLowerCase()
    if (/no longer held|held by another|not held by this wallet|not registered/.test(state))
        return true
    return false
}

/// Deduplicated list of this wallet's own names from `myNames` and `cliNames`.
/// Never includes names held by other wallets, pending/failed registrations, or followed/messaged contacts.
/// `opts`: `{ excludeLapsed?: bool, excludeAnon?: string }`.
export function walletOwnNames(myNames, cliNames, opts) {
    var o = opts && typeof opts === "object" ? opts : {}
    var excludeLapsed = o.excludeLapsed === true
    var excludeAnon = clean(o.excludeAnon || "")
    var seen = {}
    var out = []
    var mineList = Array.isArray(myNames) ? myNames : []
    for (var i = 0; i < mineList.length; i++) {
        var m = mineList[i]
        if (isOtherWalletOrUnheld(m))
            continue
        if (excludeLapsed && m.lapsed === true)
            continue
        var mn = clean(m.name || "")
        if (excludeAnon !== "" && mn === excludeAnon)
            continue
        if (!seen[mn]) {
            seen[mn] = true
            out.push(Object.assign({ signer: "wallet", "private": false }, m))
        }
    }
    var cliList = Array.isArray(cliNames) ? cliNames : []
    for (var j = 0; j < cliList.length; j++) {
        var c = cliList[j]
        if (isOtherWalletOrUnheld(c))
            continue
        if (excludeLapsed && c.lapsed === true)
            continue
        var cn = clean(c.name || "")
        if (excludeAnon !== "" && cn === excludeAnon)
            continue
        if (!seen[cn]) {
            seen[cn] = true
            out.push(c)
        }
    }
    return out
}

/// Currently held (non-lapsed, non-pending, non-failed) names owned by this wallet.
export function heldWalletNames(myNames, cliNames, opts) {
    var o = Object.assign({ excludeLapsed: true }, opts && typeof opts === "object" ? opts : {})
    return walletOwnNames(myNames, cliNames, o)
}

/// Extracts held name strings from an array of name strings or `{name}` objects.
function heldNameStrings(heldNames) {
    var list = Array.isArray(heldNames) ? heldNames : []
    var seen = {}
    var out = []
    for (var i = 0; i < list.length; i++) {
        var item = list[i]
        var name = ""
        if (typeof item === "string") {
            name = clean(item)
        } else if (item && typeof item === "object" && !isOtherWalletOrUnheld(item) && item.lapsed !== true) {
            name = clean(item.name || "")
        }
        if (name !== "" && !seen[name]) {
            seen[name] = true
            out.push(name)
        }
    }
    return out
}

/// Resolves the active main name strictly from names currently held by THIS wallet.
/// Never falls back to another name. If `savedMain` is set and not held once known
/// (or reported cleared by the module), clears it and returns the exact plain notice line:
/// `"<name> is no longer held by this wallet — choose a main name"`.
export function resolveMainName(savedMain, heldNames, opts) {
    var o = opts && typeof opts === "object" ? opts : {}
    var saved = clean(savedMain || "")
    var known = o.known !== undefined ? !!o.known : true
    var clearedFromModule = clean(o.clearedMainName || "")
    var held = heldNameStrings(heldNames)

    if (saved !== "" && held.indexOf(saved) >= 0) {
        return {
            mainName: saved,
            clearedMainName: "",
            notice: "",
            heldNames: held
        }
    }
    if (saved !== "" && known) {
        return {
            mainName: "",
            clearedMainName: saved,
            notice: saved + " is no longer held by this wallet — choose a main name",
            heldNames: held
        }
    }
    if (clearedFromModule !== "" && held.indexOf(clearedFromModule) < 0) {
        return {
            mainName: "",
            clearedMainName: clearedFromModule,
            notice: clearedFromModule + " is no longer held by this wallet — choose a main name",
            heldNames: held
        }
    }
    return {
        mainName: "",
        clearedMainName: "",
        notice: "",
        heldNames: held
    }
}

/// Checks whether "Turn on messages" may act on the exact `cardName` shown on the card.
/// Never falls back to another name. If `cardName` is empty or not held by this wallet,
/// returns `{ ok: false, name, reason }`.
export function msgTurnOnCheck(cardName, heldNames) {
    var name = clean(cardName || "")
    if (name === "")
        return { ok: false, name: "", reason: "Choose a main name this wallet holds first." }
    var held = heldNameStrings(heldNames)
    if (held.indexOf(name) < 0)
        return { ok: false, name: name, reason: name + " is not held by this wallet." }
    return { ok: true, name: name, reason: "" }
}

/// Short plain reason extracted from a failed/stopped registration entry for the one-line summary.
function pendingFailureReason(entry, result) {
    var e = entry && typeof entry === "object" ? entry : {}
    var name = clean(e.name || "")
    var raw = clean(e.problem || (result && result.text ? result.text : "") || e.state || "")
        .replace(/^NOT registered\s*:?\s*/i, "")
        .replace(/^the names CLI failed\s*:?\s*/i, "")
        .replace(/^Error\s*:?\s*/i, "")
        .trim()
    if (name !== "" && raw.toLowerCase().indexOf(name.toLowerCase() + ":") === 0)
        raw = raw.substr(name.length + 1).trim()
    if (/already registered/i.test(raw))
        return { reason: "already registered to someone else", resumable: false }
    if (/expired|24-hour|window passed|too old/i.test(raw))
        return { reason: "24-hour window expired", resumable: false }
    var needsMore = /needs\s+(?:about\s+|at least\s+)?([0-9,]+)\s+more/i.exec(raw)
    if (needsMore)
        return { reason: "not enough funds — needs " + needsMore[1] + " more", resumable: true }
    var heldFeeMatch = /holds\s+([0-9,]+)[^0-9]+takes\s+([0-9,]+)[^0-9]+about\s+([0-9,]+)\s+more/i.exec(raw)
    if (heldFeeMatch) {
        var h0 = heldFeeMatch[1].replace(/,/g, "")
        var t0 = heldFeeMatch[2].replace(/,/g, "")
        var f0 = heldFeeMatch[3].replace(/,/g, "")
        if (/^[0-9]+$/.test(h0) && /^[0-9]+$/.test(t0) && /^[0-9]+$/.test(f0)) {
            var totalNeed = addDigits(t0, f0)
            if (!atLeast(h0, totalNeed))
                return { reason: "not enough funds — needs about " + grouped(subDigitsOrZero(totalNeed, h0)) + " more", resumable: true }
        }
        return { reason: "not enough funds", resumable: true }
    }
    var shortMatch = /holds\s+([0-9,]+)[^0-9]+(?:takes|needs|less than)\s+([0-9,]+)/i.exec(raw)
    if (shortMatch) {
        var held = shortMatch[1].replace(/,/g, "")
        var req = shortMatch[2].replace(/,/g, "")
        if (/^[0-9]+$/.test(held) && /^[0-9]+$/.test(req) && !atLeast(held, req))
            return { reason: "not enough funds — needs " + grouped(subDigitsOrZero(req, held)) + " more", resumable: true }
        return { reason: "not enough funds", resumable: true }
    }
    if (/not enough|insufficient|no funds|balance/i.test(raw))
        return { reason: "not enough funds", resumable: true }
    // No step 1 on the chain to finish: only a new Register helps, and its fee was spent (0.21.10:
    // "…landed on this network" matched "network" below and offered a Retry that can't work).
    if (/no registration of .* (has a commitment that landed|is waiting to be revealed)|commitment that landed/i.test(raw))
        return { reason: "step 1 isn't on the chain, so step 2 can't go out; its fee was spent. Register it again", resumable: false }
    if (/could not reach|couldn't reach|connection refused|timed out|didn't answer|503|network (error|is down|unreachable)|tls connection/i.test(raw))
        return { reason: "couldn't reach the network", resumable: true }
    if (raw !== "") {
        var concise = raw.replace(/\s*(?:Open it to (?:register|try) again|Register it again|Add funds and register it again)\.?\s*$/i, "")
            .replace(/[.!?]+$/, "")
            .trim()
        if (concise !== "") {
            var lowered = concise.length > 1 && concise.charAt(0) === concise.charAt(0).toUpperCase() && concise.charAt(1) === concise.charAt(1).toLowerCase()
                ? concise.charAt(0).toLowerCase() + concise.slice(1)
                : concise
            return { reason: lowered, resumable: true }
        }
    }
    return { reason: "stopped before finishing", resumable: true }
}

/// One-line summary for a `pendingNames` or `cliPending` registration entry.
/// Failed/stopped entries collapse to ONE line: `"<name> — registration didn't finish (<plain reason>)"`
/// with `canRetry` (when the module can resume it) and `canDismiss: true`.
/// Entries still in progress keep their progress line (`inProgress: true`, `canDismiss: false`).
export function pendingRowSummary(entry, opts) {
    var e = entry && typeof entry === "object" ? entry : {}
    var o = opts && typeof opts === "object" ? opts : {}
    var name = clean(e.name || "")
    var nowMs = o.nowMs !== undefined ? Number(o.nowMs) : 0
    var expiredByClock = !!(e.reveal_by && nowMs > 0 && nowMs >= Number(e.reveal_by))
    var result = o.result && typeof o.result === "object" ? o.result : null
    var failed = e.failed === true
        || e.expired === true
        || expiredByClock
        || o.refused === true
        || (result !== null && result.kind === "problem")

    if (!expiredByClock && registerCanRepeat(e))
        return { name: name, failed: true, inProgress: false, reason: "", line: name + ": " + registerProgressLine(e), canRetry: true, canRepeat: true, canDismiss: true }
    if (failed) {
        var info = expiredByClock
            ? { reason: "24-hour window expired", resumable: false }
            : pendingFailureReason(e, result)
        var canRetry = info.resumable && o.canResume !== false
        return {
            name: name,
            failed: true,
            inProgress: false,
            reason: info.reason,
            line: name + " — registration didn't finish (" + info.reason + ")",
            canRetry: canRetry,
            canDismiss: true
        }
    }

    var progressLine = ""
    if (e.registering === true) {
        var st = clean(e.state || "")
        if (typeof o.pendingLineFn === "function") {
            progressLine = String(o.pendingLineFn(e))
        } else {
            var minutes = /about (\d+) minutes/.exec(st)
            if (/finishing now/.test(st))
                progressLine = "Step 3 of 3 · usually 5–12 min"
            else
                progressLine = "Step 2 of 3 · " + (minutes ? "waiting " + minutes[1] + " min" : /about a minute/.test(st) ? "waiting 1 min" : "waiting") + ", then about 4"
        }
    } else {
        // With the time, so a step 2 past its time says it is due instead of a past "Finishing at"
        // (0.21.8: the overdue line never showed, the time was left out here).
        progressLine = registerProgressLine(e, o.clock, result, nowMs > 0 ? nowMs : undefined, o.behind === true)
    }
    return {
        name: name,
        failed: false,
        inProgress: true,
        reason: "",
        line: progressLine,
        canRetry: false,
        canDismiss: false
    }
}

/// Quoted network fee for a public program call (`propose_call`) on the approval sheet:
/// uses `reqFee` (`{about, at_most, simulated?, estimating?}`) from the module if present,
/// else computes the same `fees::public` estimate from `cli_fee`'s `quote` and
/// `instructionLen`. "" until fees have been read.
export function callFeeEstimate(quote, instructionLen, reqFee) {
    var about = ""
    var atMost = ""
    var simulated = false
    if (reqFee && /^\d+$/.test(String(reqFee.about || "")) && /^\d+$/.test(String(reqFee.at_most || ""))) {
        about = String(reqFee.about)
        atMost = String(reqFee.at_most)
        simulated = reqFee.simulated === true
    } else if (reqFee && reqFee.estimating === true) {
        return "Estimating the fee for this call…"
    } else if (quote && quote.base_fee_exec !== undefined && quote.base_fee_exec !== null
               && quote.base_fee_stor !== undefined && quote.base_fee_stor !== null) {
        var exec = Number(quote.base_fee_exec)
        var stor = Number(quote.base_fee_stor)
        if (!isNaN(exec) && !isNaN(stor) && exec >= 0 && stor >= 0) {
            var execCeil = quote.next_base_fee_exec_ceiling !== undefined && quote.next_base_fee_exec_ceiling !== null
                ? Number(quote.next_base_fee_exec_ceiling)
                : Math.ceil(exec * 9 / 8)
            var storCeil = quote.next_base_fee_stor_ceiling !== undefined && quote.next_base_fee_stor_ceiling !== null
                ? Number(quote.next_base_fee_stor_ceiling)
                : Math.ceil(stor * 9 / 8)
            var len = Number(instructionLen)
            var bytes = (isNaN(len) || len < 0 ? 0 : Math.floor(len)) + 1000
            about = String(Math.round(150000 * exec + bytes * stor))
            atMost = String(Math.round(225000 * execCeil + bytes * storCeil))
        }
    }
    if (about === "" || atMost === "")
        return ""
    var fig = about === atMost
        ? "about " + groupDigits(about) + " LEZ"
        : "about " + groupDigits(about) + ", at most " + groupDigits(atMost) + " LEZ"
    if (simulated)
        return fig + " (from a dry run of this call; unused fee stays in your account)"
    return fig + " (sized when it's tried, just before sending; if the call would fail, nothing is sent)"
}

/// Checks whether the account chosen for a public program call (`propose_call`) holds enough
/// LEZ to cover what the call moves (`spent`) plus the fee reserve (`at_most`) held while it
/// runs. Returns `{short: true, balance, spent, atMost, needed, message}` when short, or null
/// when covered, still estimating, or the balance/fee is not yet known.
export function callFeeShortfall(request, chosen, feeQuote, walletNet, bridgeNet, cliBalance, cliAccounts) {
    if (!request || request.kind !== "call")
        return null
    var acct = (typeof request.fee_payer === "string" && request.fee_payer.trim() !== "")
        ? String(request.fee_payer).trim()
        : (Array.isArray(chosen) && chosen.length > 0 ? String(chosen[0] || "") : "")
    if (acct === "")
        return null
    // The chosen account's own dry run when there is one (0.21.14).
    var chosenFee = feeForChosen(request, chosen)
    var reqFee = chosenFee && typeof chosenFee === "object" ? chosenFee : null
    if (reqFee && reqFee.estimating === true && !/^\d+$/.test(String(reqFee.at_most || "")))
        return null
    var atMost = ""
    if (reqFee && /^\d+$/.test(String(reqFee.at_most || ""))) {
        atMost = String(reqFee.at_most)
    } else if (feeQuote && feeQuote.base_fee_exec !== undefined && feeQuote.base_fee_exec !== null
               && feeQuote.base_fee_stor !== undefined && feeQuote.base_fee_stor !== null) {
        var exec = Number(feeQuote.base_fee_exec)
        var stor = Number(feeQuote.base_fee_stor)
        if (!isNaN(exec) && !isNaN(stor) && exec >= 0 && stor >= 0) {
            var execCeil = feeQuote.next_base_fee_exec_ceiling !== undefined && feeQuote.next_base_fee_exec_ceiling !== null
                ? Number(feeQuote.next_base_fee_exec_ceiling)
                : Math.ceil(exec * 9 / 8)
            var storCeil = feeQuote.next_base_fee_stor_ceiling !== undefined && feeQuote.next_base_fee_stor_ceiling !== null
                ? Number(feeQuote.next_base_fee_stor_ceiling)
                : Math.ceil(stor * 9 / 8)
            var len = Number(request.instruction_len)
            var bytes = (isNaN(len) || len < 0 ? 0 : Math.floor(len)) + 1000
            atMost = String(Math.round(225000 * execCeil + bytes * storCeil))
        }
    }
    if (atMost === "")
        return null
    var spent = reqFee && /^\d+$/.test(String(reqFee.spent || "")) ? String(reqFee.spent) : "0"
    var bare = acct.replace(/^(Public|Private)\//, "")
    var balance = null
    if (reqFee && String(reqFee.payer || "") === acct && /^\d+$/.test(String(reqFee.balance || ""))) {
        balance = String(reqFee.balance)
    }
    if (balance === null && Array.isArray(request.choices)) {
        for (var ci = 0; ci < request.choices.length; ci++) {
            var choice = request.choices[ci]
            if (choice && String(choice.account || "") === acct && /^\d+$/.test(String(choice.balance || ""))) {
                balance = String(choice.balance)
                break
            }
        }
    }
    if (balance === null && walletNet === "0.4" && bridgeNet && bridgeNet.read && Array.isArray(bridgeNet.read.accounts)) {
        var rows = bridgeNet.read.accounts
        for (var bi = 0; bi < rows.length; bi++) {
            var row = rows[bi]
            // One not read yet isn't known to hold nothing (0.26.10).
            if (row && String(row.account || "") === acct && row.unread !== true) {
                balance = row.found && /^\d+$/.test(String(row.native || "")) ? String(row.native) : "0"
                break
            }
        }
    }
    if (balance === null && Array.isArray(cliAccounts)) {
        for (var ai = 0; ai < cliAccounts.length; ai++) {
            var item = cliAccounts[ai]
            if (item && (String(item.account || "") === acct || String(item.account || "") === bare) && /^\d+$/.test(String(item.balance || ""))) {
                balance = String(item.balance)
                break
            }
        }
    }
    if (balance === null && cliBalance && cliBalance["public"]) {
        var pub = cliBalance["public"]
        if ((String(pub.account || "") === bare || String(pub.account || "") === acct) && /^\d+$/.test(String(pub.balance || "")))
            balance = String(pub.balance)
    }
    if (balance === null)
        return null
    var needed = addDigits(spent, atMost)
    if (atLeast(balance, needed))
        return null
    var message = /^0*$/.test(spent)
        ? "This account holds " + groupDigits(balance) + " LEZ; up to " + groupDigits(atMost) + " is held for the fee while it runs. Add LEZ first."
        : "This account holds " + groupDigits(balance) + " LEZ; this takes " + groupDigits(spent) + " and up to " + groupDigits(atMost) + " is held for the fee while it runs. Add LEZ first."
    return { short: true, account: acct, balance: balance, spent: spent, atMost: atMost, needed: needed, message: message }
}

/// The public account balance read from the same source as the Assets card.
/// On LEZ 0.4, reads ONLY `bridgeNet.read.accounts` and returns `null` until that read has
/// returned for `walletAddress` (never falls back to `cliBalance` on its own, and never
/// fabricates `"0"` while unread). On LEZ 0.3, reads `cliBalance["public"]` or `cliAccounts`
/// and returns `null` while unread.
export function walletHeaderBalance(walletNet, walletAddress, bridgeNet, cliBalance, cliAccounts) {
    var addr = String(walletAddress || "").trim()
    var want = addr === "" ? "" : (/^Public\//.test(addr) ? addr : "Public/" + addr)
    if (walletNet === "0.4") {
        if (want === "" || !bridgeNet || !bridgeNet.read || !Array.isArray(bridgeNet.read.accounts))
            return null
        var rows = bridgeNet.read.accounts
        for (var i = 0; i < rows.length; i++) {
            var row = rows[i]
            if (row && String(row.account || "") === want) {
                if (row.unread === true)
                    return null
                if (!row.found)
                    return "0"
                var nativeBal = row.native !== undefined && row.native !== null ? String(row.native).trim() : ""
                return /^\d+$/.test(nativeBal) ? nativeBal : null
            }
        }
        return null
    }
    var pub = cliBalance && cliBalance["public"] ? cliBalance["public"] : null
    if (pub && pub.balance !== undefined && pub.balance !== null && /^\d+$/.test(String(pub.balance).trim()))
        return String(pub.balance).trim()
    if (want !== "" && Array.isArray(cliAccounts)) {
        for (var j = 0; j < cliAccounts.length; j++) {
            var acct = cliAccounts[j]
            if (acct && String(acct.account || "") === want && acct.balance !== undefined && acct.balance !== null && /^\d+$/.test(String(acct.balance).trim()))
                return String(acct.balance).trim()
        }
    }
    return null
}

/// Formats a public account balance read for display: dots when hidden, "Checking…" while
/// nothing has been read yet (never "0"), or "<grouped> LEZ" once read.
export function walletBalanceShown(balance, hidden) {
    if (hidden)
        return "•••"
    if (balance === null || balance === undefined)
        return "Checking…"
    var digits = String(balance).trim()
    if (!/^\d+$/.test(digits))
        return "Checking…"
    return grouped(digits) + " LEZ"
}

/// One-line account summary for the Wallet home header: "Your account 27KREuzK…dE7F".
export function homeAccountSummary(walletAddress) {
    var bare = String(walletAddress || "").trim().replace(/^(Public|Private)\//, "")
    return bare === "" ? "" : "Your account " + keyShown(bare)
}

/// The fee threshold (decimal digits) for an ordinary public send, from `cli_fee`'s quote
/// (`public_transfer.at_most`, else `public_transfer.about`), or "" when not yet known.
export function publicSendCost(feeQuote) {
    var est = feeQuote && feeQuote.public_transfer && typeof feeQuote.public_transfer === "object"
        ? feeQuote.public_transfer : null
    if (!est)
        return ""
    var atMost = est.at_most !== undefined && est.at_most !== null ? String(est.at_most).trim() : ""
    if (/^\d+$/.test(atMost) && someAmount(atMost))
        return atMost.replace(/^0+(?=\d)/, "")
    var about = est.about !== undefined && est.about !== null ? String(est.about).trim() : ""
    if (/^\d+$/.test(about) && someAmount(about))
        return about.replace(/^0+(?=\d)/, "")
    return ""
}

/// Whether "Get LEZ" should be the primary button on Wallet home: only once the public account's
/// balance has been read AND holds strictly less than the cost of an ordinary public send.
/// While unread (`null`), returns `false` so Send stays primary while checking.
export function getLezIsPrimary(publicBalance, feeQuote) {
    if (publicBalance === null || publicBalance === undefined)
        return false
    var digits = String(publicBalance).trim()
    if (!/^\d+$/.test(digits))
        return false
    var bal = digits.replace(/^0+(?=\d)/, "")
    if (bal === "0")
        return true
    var cost = publicSendCost(feeQuote)
    if (cost === "")
        return false
    return !atLeast(bal, cost)
}

/// Poll update for an approved app request (`private_call` proving/sending or a `call` in
/// `"sent"` waiting for its block). Clears or replaces the waiting banner once the request
/// finishes so stale "Proving it for …" notices never linger.
export function activeAppRequestUpdate(outcome, active) {
    var who = active && active.app ? String(active.app) : "the app"
    var kind = active && active.kind ? String(active.kind) : ""
    if (!outcome || typeof outcome !== "object")
        return { done: false, refresh: false, notice: "", tone: "waiting" }
    var state = String(outcome.state || "")
    var tx = shortTx(outcome.tx)
    if (kind === "own_call") {
        var acct = active && active.account ? String(active.account) : "your account"
        var tok = clean(String(active && active.token_name ? active.token_name : "the token")) || "the token"
        if (state === "running" || state === "sent")
            return { done: false, refresh: false, notice: "Sent; waiting for its block (about 60 seconds)…", tone: "waiting" }
        if (state === "done")
            return { done: true, refresh: true, notice: "Set up. " + acct + " can now receive " + tok + "; it's on your list.", tone: false }
        if (state === "failed")
            return { done: true, refresh: true, notice: "Set-up didn't finish: " + plainNetworkWords(bridgeText(outcome.problem || outcome.error || "it didn't finish", 240)), tone: true }
        return { done: true, refresh: false, notice: "", tone: false }
    }
    if (kind === "own_wrap") {
        var title = clean(String(active && active.title ? active.title : "Wrap")) || "Wrap"
        if (state === "running" || state === "sent")
            return { done: false, refresh: false, notice: title + ": sent, waiting for its block (about 60 seconds)…", tone: "waiting" }
        if (state === "done")
            return { done: true, refresh: true, notice: title + ": done.", tone: false }
        if (state === "failed")
            return { done: true, refresh: true, notice: title + " didn't finish: " + plainNetworkWords(bridgeText(outcome.problem || outcome.error || "it didn't finish", 240)), tone: true }
        return { done: true, refresh: false, notice: "", tone: false }
    }
    if (state === "running") {
        if (outcome.phase === "submit")
            return { done: false, refresh: false, notice: "Submitting for " + who + "…", tone: "waiting" }
        if (outcome.phase === "confirm")
            return { done: false, refresh: false, notice: "Sent for " + who + (tx !== "" ? " (" + tx + ")" : "") + "; waiting for its block…", tone: "waiting" }
        return { done: false, refresh: false, notice: "", tone: "waiting" }
    }
    if (state === "sent")
        return { done: false, refresh: false, notice: "Sent for " + who + (tx !== "" ? " (" + tx + ")" : "") + "; waiting for its block…", tone: "waiting" }
    if (state === "done") {
        var lead = kind === "call" ? "Sent for " : "Done for "
        return { done: true, refresh: true, notice: lead + who + (tx !== "" ? " · " + tx : "") + ".", tone: false }
    }
    if (state === "failed")
        return { done: true, refresh: true, notice: "Couldn't finish for " + who + ": " + bridgeText(outcome.problem || outcome.error || "it didn't finish", 240), tone: true }
    return { done: true, refresh: false, notice: "", tone: false }
}

// ── 0.21.6: first test round of the Names Wallet ─────────────────────────────────────────

/// What to do when the commit call of a public registration fails with `message`: "retry" (the
/// module was busy: nothing was sent, ask again), "follow" (no answer in time: it may have been
/// sent, so the registrations are read until it shows; it is never sent again), or "fail".
export function commitFailure(message, busy, noAnswer) {
    var m = String(message || "")
    // The account's previous change still waiting for its block ("nonce … is already pending",
    // or the sentence it's shown as): nothing was sent, so it is asked again (0.21.11: a Send that
    // got in first dropped the Register as "wasn't registered").
    if (m === busy || /\bbusy\b|still working|already pending|another change waiting for its block/i.test(m))
        return "retry"
    // The module says so when it ended before the send, whatever ran out of time (0.24.5: a read
    // that timed out was shown as handed to the wallet for 12 minutes).
    if (/nothing was sent/i.test(m))
        return "fail"
    // A call that timed out may still have been sent: looked for, never sent again (0.21.7:
    // "async callMethod timed out" was taken as a failure and the registration vanished).
    // The same for a sequencer that didn't answer in time ("Could not reach the sequencer: it
    // didn't answer within 60 s", 0.21.8): the send may have reached it before the answer was lost.
    if (m === noAnswer || /timed out|no answer|didn't answer|did not answer|took more than \d+ s and was stopped/i.test(m))
        return "follow"
    return "fail"
}

/// The line while the locked-name list is got ready (`register_ready`), `seconds` in.
export function listReadyLine(seconds) {
    var spent = Math.floor(Number(seconds) || 0)
    if (spent < 4)
        return "Checking the name against the list of locked names…"
    return "Getting the list of locked names (about 61 MB, only the first time)… " + spent + " s. Nothing is sent yet."
}

/// Why the step before a registration's send failed, with "nothing was sent" said once.
export function unsentReason(message) {
    var why = String(message || "").trim().replace(/[.!?]+$/, "")
    return /nothing was sent/i.test(why) ? why : why + "; nothing was sent"
}

/// A registration whose step 1 never went out because the wallet stayed busy (catching up with
/// the chain) for the whole wait (0.21.9).
export const COMMIT_BUSY_GAVE_UP = "nothing was sent: the wallet was busy catching up with the chain the whole time. Nothing was charged. Press Register on it again in a few minutes."

/// The lasting line for a registration that ended without step 1 on the chain (0.21.7).
export function commitFailedLine(name, reason) {
    var why = String(reason || "").trim().replace(/[.!?]+$/, "")
    return String(name) + " wasn't registered" + (why !== "" ? ": " + why : "") + ". Look in Activity for any fee, then search the name to try again."
}

/// How long a commit whose answer didn't come is looked for in the module's registrations
/// before saying it didn't show (a slow block took 1-8 minutes in the first test round).
export const COMMIT_FOLLOW_MS = 12 * 60 * 1000

/// Where a commit whose answer didn't come (`follow`: {name, at}) stands, from the module's
/// lists: "found" once the name is a registration under way (`pendingNames`) or a name held
/// (`myNames`); "waiting" until `limitMs` after it was asked; then "lost". "none" without one.
/// How long after a commit's answer was lost its absence from the registrations means it was
/// never sent (two 20 s reads, plus slack).
export const COMMIT_NOT_KEPT_MS = 50000

/// Whether `pendingNames` has a commitment for `name` that has landed on the chain (older
/// modules without `landed` count as landed for compatibility).
export function pendingCommitLanded(pendingNames, name) {
    var target = String(name || "")
    if (target === "" || !Array.isArray(pendingNames))
        return false
    return pendingNames.some(function(e) { return e && e.name === target && e.landed !== false })
}

/// Whether `pendingNames` should keep the Register button disabled for `name`: true once the
/// commitment has landed on the chain, or while an unlanded commitment's window is still open
/// (`may_land === true`). A commitment that can no longer land frees the button.
export function pendingCommitBlocksRegister(pendingNames, name) {
    var target = String(name || "")
    if (target === "" || !Array.isArray(pendingNames))
        return false
    return pendingNames.some(function(e) {
        return e && e.name === target && (e.landed !== false || e.may_land === true)
    })
}

/// Whether the top banner `notice` is still showing a "Step 1 of 2 ..." registration line for
/// a name that is already held in `myNames` (returns that name, or "").
export function staleStep1NoticeFinished(notice, myNames) {
    var line = String(notice || "")
    if (!/^Step 1 of 2\b/.test(line) || !Array.isArray(myNames))
        return ""
    for (var i = 0; i < myNames.length; i++) {
        var entry = myNames[i]
        var name = entry && entry.name ? String(entry.name) : ""
        if (name === "")
            continue
        if (line.indexOf("Step 1 of 2 sent for " + name + " ") === 0
            || line.indexOf("Step 1 of 2 for " + name + " ") === 0)
            return name
    }
    return ""
}

/// Returns the module job state for a registration being followed (`{state, note}`) when the app
/// has a tracked background job for it, or `null` when the app cannot tell the job's state (as for
/// the synchronous `register_with_term` call, which has no entry in `running_jobs`).
export function commitFollowJob(follow, boardJob) {
    if (!follow || !follow.name || !boardJob || typeof boardJob !== "object")
        return null
    if (String(boardJob.name || "") !== String(follow.name))
        return null
    var kind = String(boardJob.kind || "")
    if (kind !== "register" && kind !== "cli_register_term" && kind !== "set_text_register")
        return null
    var state = typeof boardJob.state === "string" && boardJob.state !== "" ? boardJob.state : "running"
    return { state: state, note: typeof boardJob.note === "string" ? boardJob.note : "" }
}

export function commitFollowState(follow, pendingNames, myNames, now, limitMs, jobState) {
    if (!follow || !follow.name)
        return "none"
    var name = String(follow.name)
    var pending = Array.isArray(pendingNames) ? pendingNames : []
    var mine = Array.isArray(myNames) ? myNames : []
    var entry = pending.find(function(e) { return e && e.name === name }) || null
    var held = mine.some(function(e) { return e && e.name === name })
    if (held || (entry && entry.landed !== false))
        return "found"
    var elapsed = Number(now) - Number(follow.at || 0)
    var limit = Number(limitMs) > 0 ? Number(limitMs) : COMMIT_FOLLOW_MS
    // Kept in pendingNames with landed === false: the wallet saved it before sending, so it is
    // not "not-sent". Once its commit window has closed (`may_land === false`), it can no longer
    // land ("lost"); otherwise keep waiting until it lands or `limit` passes.
    if (entry) {
        if (entry.may_land === false)
            return "lost"
        return elapsed >= limit ? "lost" : "waiting"
    }
    // Not in pendingNames yet: say "not-sent" ONLY when the app knows the registration job has
    // ended (done/failed) without recording a commitment. While that job is queued or running, or
    // when the app cannot tell its state (e.g. synchronous `register_with_term`), stay amber
    // "waiting" until the 12-minute "lost" rule so we never tell someone "Press Register again"
    // while their first try may still land (0.24.2).
    var job = jobState !== undefined ? jobState : (follow.jobState || null)
    var js = job && typeof job.state === "string" ? job.state : ""
    if (js === "running" || js === "queued")
        return "waiting"
    if (js === "done" || js === "failed" || js === "finished" || js === "ended") {
        if (elapsed >= COMMIT_NOT_KEPT_MS)
            return "not-sent"
        return "waiting"
    }
    return elapsed >= limit ? "lost" : "waiting"
}

/// The line for a commit still being looked for (said under Register and in Names).
/// What a running job's state says it waits for, shown on its line, or "": a Send from the
/// account an upload pays from waits for the upload's next gap between batches (0.21.16, the
/// module's `note`).
export function jobWaitNote(state) {
    if (!state || state.state !== "running" || typeof state.note !== "string")
        return ""
    return clean(state.note)
}

export function commitFollowLine(follow, state, jobState) {
    var name = follow && follow.name ? String(follow.name) : "the name"
    if (state === "lost")
        return "Step 1 of 2 for " + name + " hasn't shown on the chain after 12 minutes, so it most likely didn't go through. Look in Activity before registering again."
    if (state === "not-sent")
        return "Step 1 of 2 for " + name + " wasn't sent: the wallet stopped before sending it. Nothing was charged. Press Register again."
    var job = jobState !== undefined ? jobState : (follow && follow.jobState ? follow.jobState : null)
    var note = job && job.state === "running" ? jobWaitNote(job)
        : (job && job.state === "queued" && typeof job.note === "string" ? clean(job.note) : "")
    if (note !== "") {
        var ended = /[.?!…]$/.test(note) ? note : note + "."
        return "Step 1 of 2 for " + name + ": " + ended + " Checking every 20 seconds: it continues by itself once it shows. Keep Names open."
    }
    return "Step 1 of 2 for " + name + " was handed to the wallet; the chain is slow to answer. Checking every 20 seconds: it continues by itself once it shows. Keep Names open."
}

/// How often the registrations are read while one is under way or being looked for.
export const PENDING_READ_MS = 20000

/// Whether the registrations are to be read again now: while a commit is looked for, or a
/// registration is under way (its reveal must go out even if a read failed or was missed).
export function pendingReadDue(follow, pendingNames) {
    // One the chain refused is over until the person registers it again.
    return !!(follow && follow.name) || (Array.isArray(pendingNames) && pendingNames.some(function(p) { return !(p && p.refused) }))
}

/// How long a change that got no answer (the wallet still working: 1-8 minutes in the first
/// test round) is still followed on the chain, and how often it is read back.
export const CHANGE_FOLLOW_MS = 12 * 60 * 1000
export const CHANGE_FOLLOW_EVERY_MS = 15000

/// Whether a change still being followed (`job`: {asked, unanswered, lastRead, tries}) is to be
/// read back now: an answered one every poll (1.5 s) up to 40 tries, one with no answer every
/// `CHANGE_FOLLOW_EVERY_MS` up to `CHANGE_FOLLOW_MS` after it was asked. "read", "wait" or "over".
export function changeFollowStep(job, now) {
    if (!job)
        return "over"
    if (job.unanswered) {
        if (Number(now) - Number(job.asked || 0) >= CHANGE_FOLLOW_MS)
            return "over"
        return Number(now) - Number(job.lastRead || 0) >= CHANGE_FOLLOW_EVERY_MS ? "read" : "wait"
    }
    return Number(job.tries || 0) >= 40 ? "over" : "read"
}

/// The waiting line for a change the wallet hasn't answered yet (never the red no-answer line).
export function changeFollowLine(what) {
    var thing = String(what || "the change")
    return "Sent " + thing + " to the wallet. The chain is slow right now (up to a few minutes); this shows when it lands. You can keep using Names."
}

/// A change's end, said with its transaction when it is known: "Saved the profile of jef. (Transaction 1a2b3c4d…9f8e)".
export function changeDoneLine(done, tx) {
    var line = String(done || "Done.")
    var hash = String(tx || "").trim()
    return /^(0x)?[0-9a-fA-F]{16,128}$/.test(hash) ? line + " Transaction " + hash.slice(0, 8) + "…" + hash.slice(-6) + ", in Activity." : line
}

/// What a public LEZ transfer is billed, in bytes at the chain's storage base fee: 4,432 paid at a
/// base fee of 8 on the LEZ testnet (9 Dec 2026, Send LEZ to an account and to a name alike); the
/// native transfer runs no program gas (its gas limit was 0), so 554 = message + 440 billed bytes.
export const PUBLIC_TRANSFER_UNITS = 554

/// The network fee line for a LEZ send, the same on every send sheet: realistic ("about 4,432"),
/// from the chain's base fee now times what a public transfer runs, with the quote's ceiling held
/// while it runs; a private one keeps the quote's estimate (paid inside the proof). "" while there
/// is no quote.
export function sendFeeLine(quote, fromPrivate) {
    if (!quote)
        return ""
    if (fromPrivate)
        return feeEstimate(quote, true)
    // Billed bytes, at the storage base fee (the execution one when a quote doesn't give it).
    var base = Number(quote.base_fee_stor) > 0 ? Number(quote.base_fee_stor) : Number(quote.base_fee_exec)
    var est = quote.public_transfer || {}
    var most = /^\d+$/.test(String(est.at_most)) ? String(est.at_most) : ""
    var about = base > 0 && isFinite(base) ? String(Math.ceil(PUBLIC_TRANSFER_UNITS * base)) : (/^\d+$/.test(String(est.about)) ? String(est.about) : "")
    if (about === "")
        return ""
    if (most !== "" && Number(most) < Number(about))
        most = ""
    return "about " + groupDigits(about) + (most !== "" && most !== about ? ", at most " + groupDigits(most) : "") + ". It comes on top of the amount."
}

/// A token step's gas limit when the tool can't try the call first: the names tool's
/// unchecked_limit(UNCHECKED_TOKEN_CYCLES = 200,000). The fee held while a step runs.
export const TOKEN_STEP_LIMIT = 600000
/// What an earlier step is taken to pay (names tool TOKEN_STEP_PAID_CYCLES).
export const TOKEN_STEP_ROOM_CYCLES = 60000
/// What each step ran on the LEZ testnet, 12 Dec 2026 (cycles, billed bytes). `init` was not
/// measured: taken as `create`.
export const TOKEN_STEP_COST = {
    init: { cycles: 58052, bytes: 1113 },
    move: { cycles: 44689, bytes: 1113 },
    create: { cycles: 58052, bytes: 1113 },
    transfer: { cycles: 27704, bytes: 1049 },
}

/// When the app re-reads balances and tokens after a send ends (in ms from the end).
export const AFTER_SEND_REREADS_MS = [1000, 4000, 8000, 15000, 25000, 40000, 70000]

/// Honest fee estimate for a public official-token send on LEZ 0.4, or null without a quote
/// with `base_fee_exec > 0` or an ok plan.
export function tokenSendFee(quote, plan) {
    if (!quote || !plan || plan.ok !== true)
        return null
    var exec = Number(quote.base_fee_exec)
    if (!isFinite(exec) || exec <= 0)
        return null
    var stor = Number(quote.base_fee_stor) > 0 && isFinite(Number(quote.base_fee_stor)) ? Number(quote.base_fee_stor) : exec
    var execCeil = Number(quote.next_base_fee_exec_ceiling) > 0 && isFinite(Number(quote.next_base_fee_exec_ceiling))
        ? Number(quote.next_base_fee_exec_ceiling) : Math.ceil(exec * 9 / 8)
    var storCeil = Number(quote.next_base_fee_stor_ceiling) > 0 && isFinite(Number(quote.next_base_fee_stor_ceiling))
        ? Number(quote.next_base_fee_stor_ceiling) : Math.ceil(stor * 9 / 8)
    var cost = function(step) { return step.cycles * exec + step.bytes * stor }
    var steps = 1 + (plan.needsTopUp ? 1 : 0) + (plan.createsTokenAccount ? 1 : 0)
    var aboutNum = cost(TOKEN_STEP_COST.transfer)
        + (plan.needsTopUp ? cost(TOKEN_STEP_COST.move) : 0)
        + (plan.createsTokenAccount ? cost(TOKEN_STEP_COST.init) : 0)
    var aboutMostNum = aboutNum + cost(TOKEN_STEP_COST.create)
    var heldNum = TOKEN_STEP_LIMIT * execCeil + 1113 * storCeil
    var needNum = heldNum + steps * (TOKEN_STEP_ROOM_CYCLES * exec + 1113 * stor)
    var about = String(Math.ceil(aboutNum))
    var aboutMost = String(Math.ceil(aboutMostNum))
    var held = String(Math.ceil(heldNum))
    var need = String(Math.ceil(needNum))
    var line = steps === 1
        ? "about " + groupDigits(about) + " LEZ (" + groupDigits(aboutMost) + " if the recipient has no receive address yet). Your main account needs up to " + groupDigits(need) + " LEZ while it runs."
        : "about " + groupDigits(about) + " LEZ in " + steps + " steps (" + groupDigits(aboutMost) + " in " + (steps + 1) + " if the recipient has no receive address yet). Your main account needs up to " + groupDigits(need) + " LEZ while it runs."
    return { steps: steps, about: about, aboutMost: aboutMost, held: held, need: need, line: line }
}

/// Refuses a public token send when the main account can't even cover `fee.about`, else "".
export function tokenSendFeeProblem(fee, mainLez) {
    if (!fee || !fee.about || mainLez === null || mainLez === undefined)
        return ""
    var bal = String(mainLez).replace(/,/g, "").trim()
    if (!/^\d+$/.test(bal))
        return ""
    if (!atLeast(bal, fee.about))
        return "Your main account holds " + groupDigits(bal) + " LEZ, less than this send's fees (about " + groupDigits(fee.about) + "). Add LEZ first."
    return ""
}

/// Warns on Review when the main account covers `fee.about` but is below `fee.need`, else "".
export function tokenSendFeeWarning(fee, mainLez) {
    if (!fee || !fee.about || !fee.need || mainLez === null || mainLez === undefined)
        return ""
    var bal = String(mainLez).replace(/,/g, "").trim()
    if (!/^\d+$/.test(bal))
        return ""
    if (atLeast(bal, fee.about) && !atLeast(bal, fee.need))
        return "Your main account holds " + groupDigits(bal) + " LEZ. If that's too little, the send is refused before anything is sent."
    return ""
}

/// The History row of an earlier send of `definition` to `to` whose transfer is still waiting
/// for its block (kind "token_send", state "sending", same token and to, under 60 min old), or null.
export function sendStillWaiting(activityRows, definition, to, nowSeconds) {
    var def = String(definition || "").trim().replace(/^.*:/, "")
    var normTo = function(v) {
        var s = String(v || "").trim()
        if (s === "")
            return ""
        if (/^(Public|Private)\//.test(s))
            return s
        if (/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(s))
            return "Public/" + s
        return s.toLowerCase()
    }
    var wantTo = normTo(to)
    if (def === "" || wantTo === "")
        return null
    var nowS = Number(nowSeconds) > 0 && isFinite(Number(nowSeconds)) ? Number(nowSeconds) : Math.floor(Date.now() / 1000)
    var rows = listOf(activityRows)
    for (var i = 0; i < rows.length; i++) {
        var row = rows[i]
        if (!row || row.kind !== "token_send" || row.state !== "sending" || row.not_sent === true)
            continue
        var rowDef = String(row.token || "").trim().replace(/^.*:/, "")
        if (rowDef !== def)
            continue
        if (normTo(row.to) !== wantTo)
            continue
        var at = Number(row.at)
        if (!isFinite(at) || at <= 0)
            continue
        if (at >= 1e12)
            at = Math.floor(at / 1000)
        if (nowS - at >= 3600)
            continue
        return row
    }
    return null
}

/// Whether a served-read reply (`askLater`'s second argument, or `askWithReply().reply`) is an
/// older cached answer while a newer read is still under way (0.24.2).
export function replyIsUpdating(reply) {
    return !!(reply && reply.updating === true)
}

/// Whether a served-read reply is stale (the refresh failed and the module returned the last value).
export function replyIsStale(reply) {
    return !!(reply && reply.stale === true)
}

/// Turns a `resolve` reply (`found`) into Review's `sendNameAccount` object ({name, account, state, registered?}).
/// `opts`: optional {publicLez: bool, ownAccounts: [{account}]}.
/// State is "none" with `registered: false` when the name is not registered (`found` null/undefined),
/// or "none" with `registered: true` when registered with no public account; "new" when a public LEZ
/// send targets an account `resolve` reported unseen (`found.seen === false`) with no verified
/// `payment_address` and not belonging to this wallet; "ok" otherwise (0.23.9 F8, 0.24.2).
export function sendNameResolved(name, found, opts) {
    if (found === null || found === undefined)
        return { name: name, account: "", state: "none", registered: false }
    var account = found && found.account ? String(found.account).replace(/^Public\//, "") : ""
    if (account === "")
        return { name: name, account: "", state: "none", registered: true }
    var publicLez = !opts || opts.publicLez !== false
    var hasPayKey = !!(found && found.payment_address)
    var own = false
    var accounts = opts && Array.isArray(opts.ownAccounts) ? opts.ownAccounts : []
    for (var i = 0; i < accounts.length; i++) {
        var a = accounts[i] && accounts[i].account ? String(accounts[i].account).replace(/^Public\//, "") : ""
        if (a !== "" && a === account) {
            own = true
            break
        }
    }
    var unseen = publicLez && found && found.seen === false && !hasPayKey && !own
    return { name: name, account: account, state: unseen ? "new" : "ok" }
}

/// Whether Send's Review card can confirm and submit the payment: false while a send is
/// already running, while a name's account isn't `"ok"` (e.g. `"reading"`, `"new"` unseen on
/// LEZ, `"none"`, `"unknown"`), or while a public token plan isn't ok.
export function sendCanConfirm(sendingLine, sendKind, sendNameAccount, usesPublic, tokenPlan) {
    if (String(sendingLine || "") !== "")
        return false
    if (sendKind !== "chain" && sendNameAccount !== null && sendNameAccount !== undefined && sendNameAccount.state !== "ok")
        return false
    if (sendKind === "token" && usesPublic && tokenPlan !== null && tokenPlan !== undefined && !tokenPlan.ok)
        return false
    return true
}

/// Label for Review's Send button: "Sending…" while a send runs, "Checking <name>…" while a
/// recipient name is still being read (never a grey button with no reason), else "Send it" (0.24.2).
export function sendConfirmLabel(sendingLine, sendKind, sendNameAccount) {
    if (String(sendingLine || "") !== "")
        return "Sending…"
    if (sendKind !== "chain" && sendNameAccount !== null && sendNameAccount !== undefined && sendNameAccount.state === "reading")
        return "Checking " + String(sendNameAccount.name || "name") + "…"
    return "Send it"
}

/// The "Its account" line on a send sheet for a name (`it`: {name, account, state, registered?}).
export function sendNameAccountLine(it) {
    if (!it)
        return ""
    if (it.state === "ok")
        return "Public/" + String(it.account)
    if (it.state === "new")
        return "This name's account is new on LEZ: it can't be paid by name yet. Ask for its initial key (66 characters starting 00) and paste that instead."
    if (it.state === "none") {
        if (it.registered === false)
            return String(it.name) + " isn't a registered name."
        return "None: " + String(it.name) + " takes no public payments, so this can't be sent."
    }
    if (it.state === "unknown")
        return "Couldn't read " + String(it.name) + "'s account just now, so this can't be sent yet. Check again in a moment."
    return "Reading " + String(it.name) + "…"
}

/// Where a token send to a name goes on Review (0.23.9, F22):
/// "<name>'s <SYMBOL> receive address (made for its account <short id>)" when resolved.
export function tokenToNameLine(it, symbol) {
    if (!it)
        return ""
    if (it.state === "ok") {
        var sym = clean(String(symbol || "token")).trim()
        return String(it.name) + "'s " + sym + " receive address (made for its account " + idShort(String(it.account || "")) + ")"
    }
    return sendNameAccountLine(it)
}

/// Whether the node's read failed because Basecamp's Logos Blockchain node isn't running (the
/// module's `NOT_LOADED`/`HELD`): not an error the person made, said plainly with the one step.
export function chainNodeDown(error) {
    var text = String(error || "")
    return /blockchain_module isn't loaded|Logos Blockchain node isn't running/i.test(text)
}
export const CHAIN_NODE_DOWN_LINE = "Your Logos Blockchain node isn't running, so there's nothing to bridge from yet. Start it in Basecamp's Blockchain app, then press Refresh."

/// A network choice's short name (Settings, Network): "LEZ 0.4.1", "LEZ 0.3", "the custom network".
export function networkChoiceName(id) {
    return id === "lez-0.3" ? "LEZ 0.3" : id === "custom" ? "the custom network" : "LEZ 0.4.1"
}

/// What switching from network `from` to `to` changes, said before it is done (0.21.6).
export function networkSwitchLine(from, to) {
    var name = networkChoiceName(to)
    var lead = to === "lez-0.3"
        ? "LEZ 0.3 is retired: nothing new happens there, and the public testnet now runs LEZ 0.4.1. "
        : ""
    return lead + "Switching shows " + name + "'s wallet, names and balances instead of " + networkChoiceName(from) + "'s"
        + (to === "lez-0.3" ? "; Collectibles and the bridge from Logos aren't there. " : ". ")
        + "Nothing is moved or sent, and you can switch back here at any time."
}

/// Which account pays for a registration at first (0.21.6): `current` when it holds `needed`
/// (decimal text), else the first that does, else `current` (the panel then says what's short).
export function affordableIndex(balances, needed, current) {
    var list = Array.isArray(balances) ? balances : []
    var need = /^[0-9]+$/.test(String(needed || "")) ? String(needed) : ""
    var cur = Number(current) >= 0 && Number(current) < list.length ? Number(current) : 0
    if (need === "" || list.length === 0)
        return cur
    var can = function(b) { return b !== null && b !== undefined && /^[0-9]+$/.test(String(b)) && atLeast(String(b), need) }
    if (can(list[cur]))
        return cur
    for (var i = 0; i < list.length; i++)
        if (can(list[i]))
            return i
    return cur
}

/// Watch, for one of this wallet's own public accounts (`own`: ["Public/…"]): why it isn't kept
/// (it is on Assets already), or "" for another account (0.21.6).
export function watchOwnLine(account, own) {
    var id = String(account || "").trim().replace(/^Public\//, "")
    var list = (Array.isArray(own) ? own : []).map(function(a) { return String(a).replace(/^Public\//, "") })
    return id !== "" && list.indexOf(id) >= 0 ? "That's one of your own accounts: Assets already shows it, so there's nothing to watch." : ""
}

/// The wallet's own accounts found in the watch list (`watched`, as `bridge_net_balances` says it).
export function ownWatched(watched, own) {
    var list = (Array.isArray(own) ? own : []).map(function(a) { return String(a).replace(/^Public\//, "") })
    return (Array.isArray(watched) ? watched : []).filter(function(w) { return list.indexOf(String(w).replace(/^Public\//, "")) >= 0 })
}

/// A watched account's balance on the Watch tab: "Holds 393,599,653 LEZ" (and how many tokens),
/// or "Not read yet" / "Nothing here yet".
export function watchedBalanceLine(row) {
    var assets = row && Array.isArray(row.assets) ? row.assets : []
    if (!row || (!row.found && assets.length === 0))
        return row && row.found === false ? "Nothing here yet: the chain has no such account, or it holds nothing." : "Not read yet."
    var lez = assets.filter(function(a) { return a.symbol === "LEZ" })[0]
    var others = assets.length - (lez ? 1 : 0) + (Array.isArray(row.canonical) ? row.canonical.length : 0)
    return "Holds " + (lez ? lez.amount + " LEZ" : "no LEZ") + (others > 0 ? " and " + others + (others === 1 ? " token" : " tokens") : "") + "."
}

/// A name's term in the Names list: "Permanent", "Held until 9 December 2027", "In its 30-day
/// grace period", "Lapsed", or "" while unread. `dated` turns the chain's time into a date.
export function nameTermLine(term, dated) {
    if (!term)
        return ""
    if (term.never)
        return "Permanent"
    if (term.in_grace)
        return "In its 30-day grace period: renew it before it can be taken"
    if (term.lapsed)
        return "Lapsed"
    if (term.expires === null || term.expires === undefined || term.expires === "")
        return ""
    return "Held until " + (typeof dated === "function" ? dated(term.expires) : String(term.expires))
}

/// The registration results still worth showing once another action starts: a problem stays
/// (it has its own Retry or Dismiss), a finished "is yours." goes (0.21.6).
export function unfinishedResults(results) {
    var out = {}
    var all = results && typeof results === "object" ? results : {}
    Object.keys(all).forEach(function(name) {
        if (all[name] && all[name].kind !== "done")
            out[name] = all[name]
    })
    return out
}

/// Why a press started nothing while another change is still being confirmed (`pending`).
export function busyLine(pending) {
    var what = pending && pending.what ? String(pending.what) : pending && pending.name ? "the change to " + String(pending.name) : "another change"
    return "Wait a moment: " + what + " is still being confirmed (it can take a few minutes). Press again once it ends."
}

/// A time of the history for a sentence, in local time: "9 Dec 11:47" (`at` in seconds or ms).
export function whenShown(at) {
    var n = Number(at)
    if (!(n > 0))
        return ""
    var d = new Date(n < 1e12 ? n * 1000 : n)
    var months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    var two = function(v) { return (v < 10 ? "0" : "") + v }
    return d.getDate() + " " + months[d.getMonth()] + " " + two(d.getHours()) + ":" + two(d.getMinutes())
}


/// After "Pay from this" (0.21.8): connected apps keep the accounts they were shared, so one that
/// wasn't shared the new paying account still pays from its own: said, with how to change it.
/// `grants` [{app, accounts}], `shown(app)` the app's display name. "" when every app has it.
export function appsKeepAccountsLine(grants, account, shown) {
    var acc = String(account || "")
    var bare = acc.replace(/^(Public|Private)\//, "")
    var apps = (Array.isArray(grants) ? grants : []).filter(function(g) {
        var list = (g && Array.isArray(g.accounts)) ? g.accounts : []
        return list.length > 0 && !list.some(function(a) { return String(a).replace(/^(Public|Private)\//, "") === bare })
    }).map(function(g) { return typeof shown === "function" ? String(shown(g.app)) : String(g.app) })
    if (bare === "" || apps.length === 0)
        return ""
    var names = apps.length === 1 ? apps[0] : apps.slice(0, -1).join(", ") + " and " + apps[apps.length - 1]
    return " Connected apps keep the accounts you shared with them: " + names + (apps.length === 1 ? " still pays" : " still pay") + " from those. To change that, disconnect and connect again in the app."
}

/// The index in `wallet` ([{account}]) of the account that pays (`address`, "Public/<id>" or bare),
/// or -1 (0.21.9: the Register panel started at the list's first account, not the one marked Pays).
export function payingIndex(wallet, address) {
    var want = String(address || "").replace(/^Public\//, "")
    var list = Array.isArray(wallet) ? wallet : []
    if (want === "")
        return -1
    for (var i = 0; i < list.length; i++)
        if (list[i] && String(list[i].account || "").replace(/^Public\//, "") === want)
            return i
    return -1
}

function makeMainCostWords(feeQuote) {
    var cost = changeCost(feeQuote)
    return cost > 0 ? "may cost about " + grouped(String(cost)) + " LEZ" : "may cost a network fee"
}
/// About what one change of a name costs in LEZ, 0 when the fee isn't known.
function changeCost(feeQuote) {
    var base = feeQuote ? Number(feeQuote.base_fee_exec) : NaN
    return base > 0 && isFinite(base) ? Math.ceil(CALL_CYCLES.change * base / 1000) * 1000 : 0
}

/// Welcome, before there is a wallet: what restoring brings back. LEZ 0.4.1 makes the same account
/// IDs from a phrase each time; an earlier LEZ made other IDs from it.
export function welcomeRestoreLine(net) {
    return net === "0.4"
        ? "Create a new wallet, or restore the one you have. A wallet made on LEZ v0.4.1 comes back with the same account IDs, from its recovery phrase or a backup file. A phrase from an earlier LEZ (0.3, or a 0.4 release candidate) gives new account IDs here; its old names come over with Names → Move my names to the LEZ testnet."
        : "Restore if you already have a wallet on LEZ 0.3 and want the same accounts here. Create a new one if you don't."
}

/// The same, once a phrase restore is done.
export function phraseRestoredLine(net) {
    return net === "0.4"
        ? "Your wallet is restored on LEZ 0.4.1. If it was made on LEZ 0.4.1, it has the same account IDs as before. A phrase from an earlier LEZ gives new account IDs here; old names come over via Move my names."
        : "Your wallet is restored: the same public accounts as the wallet this phrase made."
}

/// After a file restore: where the settings file that was in the folder went, or nothing.
export function restoreKeptLine(result) {
    var kept = result && typeof result.kept === "string" ? result.kept.split("/").pop() : ""
    return kept === "" ? "" : "The settings file that was in the wallet folder is kept as " + kept + "."
}

/// The one name this wallet holds while it has no main name (a restored wallet: the main name is a
/// setting of the computer it was on), or nothing. Only offered: making it main can cost a fee.
export function onlyNameNotMain(mainName, heldNames, known) {
    var held = heldNameStrings(heldNames)
    return known && mainName === "" && held.length === 1 ? held[0] : ""
}

export function onlyNameLine(name, feeQuote) {
    return "You hold " + name + ", and it isn't your main name on this computer yet. Your main name is the one Names shows for you and uses for messages. Making it main " + makeMainCostWords(feeQuote) + "."
}

/// The Make main link, with the network fee it may cost said before the press (0.21.13: making a
/// name main also records where to pay it, one network fee, and nothing said so beforehand).
export function makeMainLabel(feeQuote) {
    return "Make main (" + makeMainCostWords(feeQuote) + ")"
}

/// The fee to show on a call's sheet (0.21.14): the dry run with the account the person chose
/// (`request.fees[account]`), else the request's own estimate (tried with the first account).
export function feeForChosen(request, chosen) {
    if (!request || typeof request !== "object")
        return null
    var picked = Array.isArray(chosen) && chosen.length > 0 ? String(chosen[0] || "") : ""
    var fees = request.fees && typeof request.fees === "object" ? request.fees : null
    if (picked !== "" && fees && fees[picked] && typeof fees[picked] === "object")
        return fees[picked]
    return request.fee || null
}

// ── Swap (Names 0.22, extended 0.23): Logos's AMM, through the module's cli_swap_quote and cli_swap ──
//
// Offers the network profile's tokens (`known`) plus any token added with "Add a token" (`added`),
// each once. Symbol, name and decimals come from the profile when listed, else from the token
// definition on chain (reusing Assets' read). Decimals are never guessed: `null` means base units.
// Every amount the screen shows comes from the module as text: no amount maths here (QML has no
// big integers; 18 decimals pass 2^53).

function swapUsable(r) {
    return r && r.canonical === true && r.older !== true && r.priv !== true && r.watched !== true && r.viewOnly !== true
}

function swapDecimalsOf(value) {
    if (typeof value !== "number" || !isFinite(value) || Math.floor(value) !== value || value < 0 || value > 38)
        return null
    return value
}

function swapTokenLabel(token) {
    if (!token)
        return "that token"
    if (typeof token === "string")
        return clean(token).trim() || "that token"
    var sym = typeof token.symbol === "string" ? clean(token.symbol).trim() : ""
    if (sym !== "")
        return sym
    var name = typeof token.name === "string" ? clean(token.name).trim() : ""
    if (name !== "")
        return name
    return token.definition ? "token " + idShort(String(token.definition)) : "that token"
}

/// The tokens Swap offers: the network profile's tokens (`known`), plus the profile's optional
/// `wrapped_native` token when configured (decimals 0), plus the tokens added with "Add a token"
/// (`added`: `tokens_added`, current token program only), each once. Symbol, name and decimals
/// come from the profile when listed; otherwise the on-chain definition name (from `added`, or
/// from Assets' `rows` when `added` had none), with `decimals: null` when unknown and a
/// `lookalikeWarning` whenever the on-chain name collides with a profile token or wrapped_native.
export function swapTokens(known, added, rows, wrappedNative) {
    var out = []
    var seen = {}
    var rowNames = {}
    ;(Array.isArray(rows) ? rows : []).forEach(function(r) {
        if (!r || !r.canonical || r.older === true || !r.definition)
            return
        var def = String(r.definition).trim()
        var sym = typeof r.symbol === "string" ? clean(r.symbol).trim() : ""
        if (def !== "" && !rowNames[def] && sym !== "" && sym.indexOf("Token ") !== 0)
            rowNames[def] = sym
    })
    ;(Array.isArray(known) ? known : []).forEach(function(t) {
        if (!t || !t.definition)
            return
        var def = String(t.definition).trim()
        if (def === "" || seen[def])
            return
        seen[def] = true
        var sym = typeof t.symbol === "string" ? clean(t.symbol).trim() : ""
        var name = typeof t.name === "string" ? clean(t.name).trim() : ""
        var label = sym !== "" ? sym : (name !== "" ? name : "token " + idShort(def))
        out.push({
            symbol: label,
            name: name !== "" ? name : label,
            definition: def,
            decimals: swapDecimalsOf(t.decimals),
            profile: t.profile !== false,
            wrappedNative: t.wrappedNative === true,
            lookalikeWarning: typeof t.lookalikeWarning === "string" ? t.lookalikeWarning : ""
        })
    })
    var wn = wrappedNativeToken(wrappedNative)
    if (wn && !seen[wn.definition]) {
        seen[wn.definition] = true
        out.push(wn)
    }
    ;(Array.isArray(added) ? added : []).forEach(function(t) {
        if (!t || !t.definition || t.older === true)
            return
        var def = String(t.definition).trim()
        if (def === "" || seen[def])
            return
        seen[def] = true
        var raw = typeof t.name === "string" ? clean(t.name).trim() : ""
        if (raw === "" && typeof t.symbol === "string")
            raw = clean(t.symbol).trim()
        if (raw === "" && rowNames[def])
            raw = rowNames[def]
        var lookalike = tokenLookalikeWarning(def, raw, known, wrappedNative)
        if (raw.length > 24)
            raw = raw.substr(0, 23) + "…"
        var label = raw !== "" ? raw : "token " + idShort(def)
        out.push({
            symbol: label,
            name: label,
            definition: def,
            decimals: swapDecimalsOf(t.decimals),
            profile: false,
            wrappedNative: false,
            lookalikeWarning: lookalike
        })
    })
    return out
}

/// Whether `(fromDef, toDef)` is the 1:1 native LEZ <-> profile `wrapped_native` pair:
/// "wrap" (LEZ -> wLEZ), "unwrap" (wLEZ -> LEZ), or "" (AMM / not wrapped_native).
/// Matches ONLY the profile's exact `wrapped_native.definition`, never a look-alike.
export function swapWrapMode(fromDef, toDef, wrappedNative) {
    var wn = wrappedNativeToken(wrappedNative)
    if (!wn)
        return ""
    var from = String(fromDef || "").trim()
    var to = String(toDef || "").trim()
    if (from === NATIVE_LEZ && to === wn.definition)
        return "wrap"
    if (from === wn.definition && to === NATIVE_LEZ)
        return "unwrap"
    return ""
}

/// Pure 1:1 quote object for Wrap / Unwrap (matching the module's `wrap_quote_view`), or null
/// when not a wrap/unwrap pair or `amountText` isn't a valid positive whole amount.
export function swapWrapQuote(fromDef, toDef, amountText, wrappedNative) {
    var mode = swapWrapMode(fromDef, toDef, wrappedNative)
    if (mode === "")
        return null
    var wn = wrappedNativeToken(wrappedNative)
    var read = amountRead(amountText)
    if (read.problem !== "")
        return null
    var amt = grouped(read.digits)
    var wrap = mode === "wrap"
    return {
        from: wrap ? NATIVE_LEZ : wn.definition,
        to: wrap ? wn.definition : NATIVE_LEZ,
        amount: read.digits,
        amount_out: read.digits,
        min_out: read.digits,
        mode: mode,
        headline: wrap ? ("Wrap " + amt + " LEZ into " + amt + " " + wn.symbol) : ("Unwrap " + amt + " " + wn.symbol + " into " + amt + " LEZ"),
        pay_shown: amt + " " + (wrap ? "LEZ" : wn.symbol),
        get_shown: amt + " " + (wrap ? wn.symbol : "LEZ"),
        min_shown: amt + " " + (wrap ? wn.symbol : "LEZ"),
        fee_shown: "None (network fee only)",
        impact_shown: "0.00%",
        impact_high: false,
        slippage_shown: "",
        from_decimals: 0,
        to_decimals: 0
    }
}

/// The public accounts holding a swappable asset, to pay a swap from:
/// [{account, definition, symbol, amount, short, ata, decimals, native, lookalikeWarning}]
/// from the Assets rows. Native LEZ accounts appear ONLY when the profile has an active
/// `wrapped_native` entry. Tokens received at the main account's receive address (`ata`) count too.
export function swapFromRows(rows, known, main, added, wrappedNative) {
    var list = swapTokens(known, added, rows, wrappedNative)
    var byDef = {}
    list.forEach(function(t) { byDef[t.definition] = t })
    var wnActive = wrappedNativeActive(wrappedNative)
    var mainId = String(main || "").replace(/^Public\//, "")
    var out = []
    ;(Array.isArray(rows) ? rows : []).forEach(function(r) {
        if (!r || !amountHolds(r.amount))
            return
        if (wnActive && r.lez === true && r.priv !== true && r.viewOnly !== true && r.watched !== true) {
            out.push({
                account: String(r.account),
                definition: NATIVE_LEZ,
                symbol: "LEZ",
                amount: String(r.amount),
                short: String(r.short || ""),
                ata: "",
                decimals: 0,
                native: true,
                lookalikeWarning: ""
            })
            return
        }
        if (swapUsable(r) && !!byDef[String(r.definition)]
            && (!r.ata || String(r.account).replace(/^Public\//, "") === mainId)) {
            var t = byDef[String(r.definition)]
            out.push({
                account: String(r.account),
                definition: String(r.definition),
                symbol: t ? t.symbol : String(r.symbol),
                amount: String(r.amount),
                short: String(r.short || ""),
                ata: r.ata ? String(r.ata) : "",
                decimals: t ? t.decimals : null,
                native: false,
                lookalikeWarning: t && t.lookalikeWarning ? t.lookalikeWarning : ""
            })
        }
    })
    return out
}

/// The tokens a swap can buy:
/// - When paying with LEZ: ONLY the profile's `wrapped_native` token (if configured).
/// - When paying with the profile's `wrapped_native` token: LEZ (for 1:1 Unwrap) plus all other
///   swappable tokens (for AMM swaps).
/// - For any other token (including a look-alike named wLEZ): all other swappable tokens, NEVER LEZ.
export function swapToTokens(known, fromDefinition, added, wrappedNative) {
    var from = String(fromDefinition || "").trim()
    var wn = wrappedNativeToken(wrappedNative)
    // 0.23.2 (Jef: "what if there are other tokens"): paying with LEZ also lists the pool's
    // tokens, marked `viaWrap`: LEZ reaches the pool only as wLEZ, so picking one says to wrap
    // first (the sheet never quotes LEZ against a pool directly).
    if (from === NATIVE_LEZ) {
        if (!wn)
            return []
        var pool = swapTokens(known, added, null, wrappedNative).filter(function(t) { return t.definition !== wn.definition && !t.lookalikeWarning })
        return [wn].concat(pool.map(function(t) { return Object.assign({}, t, { viaWrap: true }) }))
    }
    var rest = swapTokens(known, added, null, wrappedNative).filter(function(t) { return t.definition !== from })
    if (wn && from === wn.definition) {
        return [{
            symbol: "LEZ",
            name: "Native LEZ",
            definition: NATIVE_LEZ,
            decimals: 0,
            native: true,
            profile: true,
            wrappedNative: false,
            lookalikeWarning: ""
        }].concat(rest)
    }
    return rest
}

/// The "Pay with" row a flip (⇅) turns to: one holding the token now in "Get" (the main account's
/// first), or null when none of the public accounts holds it (0.23.2, Jef: "what if i want to swap
/// wlez to lez").
export function swapFlipRow(fromRows, toDefinition, main) {
    var to = String(toDefinition || "")
    if (to === "")
        return null
    var mainId = String(main || "").replace(/^Public\//, "")
    var held = (Array.isArray(fromRows) ? fromRows : []).filter(function(r) { return r && String(r.definition) === to })
    var own = held.filter(function(r) { return String(r.account).replace(/^Public\//, "") === mainId })
    return own[0] || held[0] || null
}

/// How a "Pay with" row reads in the Swap panel.
export function swapFromLabel(row) {
    if (!row)
        return ""
    var amt = String(row.amount) + " " + String(row.symbol)
    return amt + " · " + String(row.short || "") + (row.ata !== "" && row.ata ? " · received" : "")
}

/// Plain message when no AMM pool exists for the chosen pair.
export function swapNoPoolMessage(fromToken, toToken) {
    return "There's no pool for " + swapTokenLabel(fromToken) + " and " + swapTokenLabel(toToken) + " yet."
}

/// Maps a Swap error into plain words: any missing-pool answer becomes
/// "There's no pool for <A> and <B> yet.".
export function swapProblemMessage(message, fromToken, toToken) {
    var text = String(message === null || message === undefined ? "" : message).trim()
    text = text.replace(/^The names CLI failed:\s*/i, "").replace(/^Error:\s*/i, "").trim()
    if (text === "")
        return ""
    var lower = text.toLowerCase()
    if (lower.indexOf("no amm pool exists") >= 0 || lower.indexOf("there's no pool for ") >= 0 || lower.indexOf("no pool for ") >= 0 || lower.indexOf("pool does not exist") >= 0)
        return swapNoPoolMessage(fromToken, toToken)
    var small = text.match(/input amount ([0-9]+) is too small to produce any output/i)
    if (small) {
        var fromSym = swapTokenLabel(fromToken)
        var toSym = swapTokenLabel(toToken)
        var fromDec = fromToken && fromToken.decimals !== null && fromToken.decimals !== undefined ? Number(fromToken.decimals) : null
        var inShown = fromDec !== null && !isNaN(fromDec)
            ? decimalShown(small[1], fromDec) + " " + fromSym
            : grouped(small[1]) + " base units of " + fromSym
        var toDec = toToken && toToken.decimals !== null && toToken.decimals !== undefined ? Number(toToken.decimals) : null
        var oneOut = toDec === 0 ? "1 " + toSym
            : (toDec !== null && !isNaN(toDec) ? decimalShown("1", toDec) + " " + toSym : "1 base unit of " + toSym)
        return inShown + " is too small for this pool: it would get less than " + oneOut + "."
    }
    return text
}

/// Network fee line shown before Swap/Wrap/Unwrap when the quote or chain fee state gives a
/// figure; "" when neither is available yet.
export function swapNetworkFeeLine(quote, feeQuote, tool) {
    var about = quote && /^[0-9]+$/.test(String(quote.network_fee_about || "")) ? String(quote.network_fee_about) : ""
    var atMost = quote && /^[0-9]+$/.test(String(quote.network_fee_at_most || "")) ? String(quote.network_fee_at_most) : ""
    if (about === "" && feeQuote && feeQuote.base_fee_exec !== undefined && feeQuote.base_fee_exec !== null
        && feeQuote.base_fee_stor !== undefined && feeQuote.base_fee_stor !== null) {
        var exec = Number(feeQuote.base_fee_exec)
        var stor = Number(feeQuote.base_fee_stor)
        if (!isNaN(exec) && !isNaN(stor) && exec >= 0 && stor >= 0) {
            var execCeil = feeQuote.next_base_fee_exec_ceiling !== undefined && feeQuote.next_base_fee_exec_ceiling !== null
                ? Number(feeQuote.next_base_fee_exec_ceiling)
                : Math.ceil(exec * 9 / 8)
            var storCeil = feeQuote.next_base_fee_stor_ceiling !== undefined && feeQuote.next_base_fee_stor_ceiling !== null
                ? Number(feeQuote.next_base_fee_stor_ceiling)
                : Math.ceil(stor * 9 / 8)
            var isWrap = quote && (quote.mode === "wrap" || quote.mode === "unwrap")
            var cycles = isWrap ? 400000 : 600000
            var bare = !tool || tool.bare !== false
            var limit = bare ? cycles * 3 : Math.round(cycles * 3 / 2)
            var bytes = 1160
            about = String(Math.round(cycles * exec + bytes * stor))
            atMost = String(Math.round(limit * execCeil + bytes * storCeil))
        }
    }
    if (about === "")
        return ""
    if (atMost !== "" && atMost !== about)
        return "Network fee: about " + grouped(about) + " LEZ (holds up to " + grouped(atMost) + " LEZ while this runs), paid from your main account."
    return "Network fee: about " + grouped(about) + " LEZ, paid from your main account."
}

/// Placeholder for the Swap amount input: whole tokens when decimals are known, base units when
/// decimals aren't known.
export function swapAmountHint(fromToken) {
    if (fromToken && fromToken.native === true)
        return "Amount to wrap, in LEZ (like 5)"
    if (fromToken && (fromToken.decimals === null || fromToken.decimals === undefined))
        return "Amount to pay, in base units (like 1000)"
    if (fromToken && fromToken.decimals === 0)
        return "Amount to pay, in whole tokens (like 10)"
    return "Amount to pay, in whole tokens (like 1.5)"
}

/// Plain note when either token's decimals can't be read (so amounts are in base units rather than
/// guessing); "" when both tokens have known decimals.
export function swapDecimalsNote(fromToken, toToken) {
    var aUnknown = !!fromToken && (fromToken.decimals === null || fromToken.decimals === undefined)
    var bUnknown = !!toToken && (toToken.decimals === null || toToken.decimals === undefined)
    if (aUnknown && bUnknown)
        return "Decimals aren't known for " + swapTokenLabel(fromToken) + " or " + swapTokenLabel(toToken) + ", so amounts are shown in base units."
    if (aUnknown)
        return "Decimals aren't known for " + swapTokenLabel(fromToken) + ", so the amount you pay is in base units."
    if (bUnknown)
        return "Decimals aren't known for " + swapTokenLabel(toToken) + ", so the amount you get is shown in base units."
    return ""
}

/// Validates a typed Swap amount for `fromToken`: whole tokens with `decimals` when known, or
/// whole-integer base units (refusing decimal points) when decimals are unknown.
export function swapAmountProblem(text, fromToken) {
    if (fromToken && (fromToken.decimals === null || fromToken.decimals === undefined)) {
        var t = wholeAmountText(text)
        if (t === "")
            return "Type an amount in base units."
        if (t.indexOf(".") >= 0)
            return "Enter a whole number of base units: " + swapTokenLabel(fromToken) + "'s decimals aren't known."
        if (!/^[0-9]+$/.test(t))
            return "Enter a whole number of base units, like 1000."
        if (!/[1-9]/.test(t))
            return "The amount must be more than 0."
        if (t.replace(/^0+/, "").length > 39)
            return "That amount is too large."
        return ""
    }
    return wholeAmountProblem(text, fromToken ? fromToken.decimals : 18)
}

/// The account that receives the bought token: for Unwrap (to LEZ), the main public account
/// (`main`); otherwise one of this wallet's public accounts already set up for it (not the paying
/// one), else "" (created on first wrap / during the swap).
export function swapOutputAccount(rows, toDefinition, inputAccount, ready, main) {
    var to = String(toDefinition || "")
    if (to === NATIVE_LEZ)
        return String(main || "")
    var input = String(inputAccount || "")
    var found = (Array.isArray(rows) ? rows : []).filter(function(r) {
        if (!swapUsable(r) || String(r.definition) !== to) return false
        var acc = r.holdingAccount ? String(r.holdingAccount) : (!r.ata ? String(r.account) : "")
        return acc !== "" && acc !== input
    })[0]
    if (found)
        return String(found.holdingAccount || found.account)
    var added = (Array.isArray(ready) ? ready : []).map(function(t) {
        return t && t.older !== true && String(t.definition) === to ? "Public/" + String(t.account || "").replace(/^Public\//, "") : ""
    }).filter(function(account) { return account !== "Public/" && account !== "" && account !== input })[0]
    return added || ""
}

/// Cuts decimal numbers in `text` to at most `places` digits after the point (truncating, never
/// rounding up) and drops trailing fractional zeros and any trailing point (0.23.9, F24b).
export function shortDecimal(text, places) {
    var raw = String(text === null || text === undefined ? "" : text)
    var p = Math.max(0, Math.floor(Number(places) || 0))
    return raw.replace(/([0-9][0-9,]*)\.([0-9]+)/g, function(full, whole, frac) {
        var cut = p === 0 ? "" : frac.slice(0, p).replace(/0+$/, "")
        return cut === "" ? whole : whole + "." + cut
    })
}

/// The quote as the Swap screen says it: [{label, value}].
/// For 1:1 Wrap / Unwrap: no pool fee, no slippage, no minimum-out.
export function swapQuoteLines(quote) {
    if (!quote || quote.pool_exists === false)
        return []
    if (quote.mode === "wrap" || quote.mode === "unwrap") {
        return [
            { label: "You pay", value: shortDecimal(String(quote.pay_shown), 6) },
            { label: "You get", value: shortDecimal(String(quote.get_shown), 6) },
            { label: "Rate", value: "1:1 (exact)" },
            { label: "Fee", value: String(quote.fee_shown || "None (network fee only)") }
        ]
    }
    return [
        { label: "You pay", value: shortDecimal(String(quote.pay_shown), 6) },
        { label: "You get about", value: shortDecimal(String(quote.get_shown), 6) },
        { label: "At least", value: shortDecimal(String(quote.min_shown), 6) + " (" + String(quote.slippage_shown || "1%") + " price move allowed)" },
        { label: "Pool fee", value: String(quote.fee_shown) },
        { label: "Price impact", value: String(quote.impact_shown) }
    ]
}

/// Receive tabs on LEZ 0.4 (0.23.9, F12): one tab per added token and per held profile token;
/// each `{definition, symbol, name, address, account, older}` where `address` is the main
/// account's receive address (ATA) when there is one, else the token account.
export function receiveTabs(addedTokens, assetRowsNow, myPublic, knownTokens) {
    var bare = function(a) { return String(a || "").trim().replace(/^(Public|Private)\//, "") }
    var byDef = {}
    ;(Array.isArray(knownTokens) ? knownTokens : []).forEach(function(k) {
        if (k && k.definition && !byDef[String(k.definition)])
            byDef[String(k.definition)] = k
    })
    var rows = Array.isArray(assetRowsNow) ? assetRowsNow : []
    var added = (Array.isArray(addedTokens) ? addedTokens : []).filter(function(t) {
        return t && t.account && t.definition && (!t.state || t.state === "ready" || t.state === "held")
    })
    var addedByDef = {}
    var defs = []
    var seen = {}
    var addDef = function(def) {
        var d = String(def || "").trim()
        if (d !== "" && !seen[d]) { seen[d] = true; defs.push(d) }
    }
    added.forEach(function(t) {
        var d = String(t.definition).trim()
        if (d !== "" && !addedByDef[d]) addedByDef[d] = t
        addDef(d)
    })
    rows.forEach(function(r) {
        if (r && r.canonical && !r.older && !r.priv && !r.watched && !r.viewOnly && r.definition && amountHolds(r.amount) && byDef[String(r.definition)])
            addDef(r.definition)
    })
    var out = []
    defs.forEach(function(def) {
        var t = addedByDef[def] || null
        var k = byDef[def] || null
        var places = tokenPlaces(def, rows, [], [], {}, [], myPublic, knownTokens)
        var ataId = places && places.ata ? bare(places.ata) : ""
        var addedAcc = t && t.account ? bare(t.account) : ""
        var taId = addedAcc !== "" ? addedAcc : (places && places.tokenAccount ? bare(places.tokenAccount) : "")
        var otherId = places && places.otherAccounts && places.otherAccounts.length > 0 ? bare(places.otherAccounts[0].account) : ""
        var addrBare = ataId !== "" ? ataId : (taId !== "" ? taId : otherId)
        if (addrBare === "")
            return
        var rowMatch = rows.filter(function(r) { return r && r.canonical && String(r.definition) === def })[0] || null
        var symbol = (k && k.symbol) ? String(k.symbol)
            : (t && t.name && String(t.name).trim() !== "") ? String(t.name).trim()
            : (rowMatch && rowMatch.symbol) ? String(rowMatch.symbol)
            : idShort(def)
        out.push({
            definition: def,
            symbol: symbol,
            name: symbol,
            address: "Public/" + addrBare,
            account: taId !== "" ? "Public/" + taId : "",
            older: t ? t.older === true : false,
        })
    })
    return out
}

/// New `contentY` for a Flickable so an item at `[top, top + height]` is in view with `pad`
/// pixels of breathing room, clamped to `[0, max(0, contentHeight - viewHeight)]`.
/// Returns `contentY` unchanged when the item is already fully in view (0.23.9, F18).
export function scrollToShow(top, height, contentY, viewHeight, contentHeight, pad) {
    var t = Number(top) || 0
    var h = Number(height) || 0
    var y = Number(contentY) || 0
    var vh = Number(viewHeight) || 0
    var ch = Number(contentHeight) || 0
    var p = Number(pad) || 0
    var maxY = Math.max(0, ch - vh)
    if (vh <= 0)
        return Math.max(0, Math.min(y, maxY))
    if (t >= y && t + h <= y + vh)
        return y
    var want = y
    if (t + h + p > y + vh)
        want = t + h + p - vh
    else if (t - p < y)
        want = t - p
    return Math.max(0, Math.min(want, maxY))
}

// ── LNS-named tokens (SPEC.md §7 `token` text entry) ──

function validLnsLabel(label) {
    return /^[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?$/.test(label) && label.indexOf("--") < 0
}

/// Normalises an LNS name (SPEC.md §2) for verified token labels; returns "" if invalid.
export function lnsTokenNameValid(raw) {
    if (typeof raw !== "string")
        return ""
    var t = clean(raw).trim().replace(/[A-Z]/g, function(ch) { return ch.toLowerCase() })
    if (t.indexOf("lns://") === 0)
        t = t.slice(6)
    else if (t.indexOf("lns:") === 0)
        t = t.slice(4)
    if (t.indexOf("@") === 0)
        t = t.slice(1)
    if (t.length > 4 && t.slice(-4) === ".lez")
        t = t.slice(0, -4)
    if (t === "")
        return ""
    var dot = t.indexOf(".")
    if (dot < 0)
        return validLnsLabel(t) ? t : ""
    if (t.length > 62 || t.indexOf(".", dot + 1) >= 0)
        return ""
    var left = t.slice(0, dot)
    var right = t.slice(dot + 1)
    return validLnsLabel(left) && validLnsLabel(right) ? t : ""
}

/// Verified LNS label ("lns:<name>") for an added-token entry: shown ONLY when the entry is on
/// the current token program, `lns_verified === true`, `lns_name` is a valid LNS name, and the
/// token's definition matches (including `lns_definition` if supplied).
export function tokenLnsLabel(entry, definition) {
    if (!entry || typeof entry !== "object" || entry.older === true || entry.lns_verified !== true)
        return ""
    var name = lnsTokenNameValid(entry.lns_name)
    if (name === "")
        return ""
    var def = definition !== undefined && definition !== null && String(definition).trim() !== ""
        ? String(definition).trim()
        : (entry.definition ? String(entry.definition).trim() : "")
    if (def !== "" && entry.definition && String(entry.definition).trim() !== def)
        return ""
    if (entry.lns_definition !== undefined && entry.lns_definition !== null && String(entry.lns_definition).trim() !== def)
        return ""
    return "lns:" + name
}

/// Map of `definition -> "lns:<name>"` for verified LNS-named tokens in `added` (`tokens_added`).
export function tokenLnsLabels(added) {
    var map = {}
    ;(Array.isArray(added) ? added : []).forEach(function(t) {
        if (!t || !t.definition)
            return
        var def = String(t.definition).trim()
        if (def === "" || map[def])
            return
        var label = tokenLnsLabel(t, def)
        if (label !== "")
            map[def] = label
    })
    return map
}

/// What "Add a token" shows when the pasted input was an LNS name:
/// `"<name> → <short address>"`, or `"<from> → <name> → <short address> (forwarded from <from>)"`
/// when a `forward` entry was followed one hop. Empty when checked by raw address.
export function addTokenResolvedLine(info) {
    if (!info || !info.definition || !info.lns_name || info.lns_verified === false)
        return ""
    var name = lnsTokenNameValid(info.lns_name)
    if (name === "")
        return ""
    var short = idShort(String(info.definition))
    var from = info.forwarded_from ? lnsTokenNameValid(info.forwarded_from) : ""
    if (from !== "" && from !== name)
        return from + " → " + name + " → " + short + " (forwarded from " + from + ")"
    return name + " → " + short
}

/// How a Swap "Pay with" row reads when the token has a verified `lns:<name>` label: delegates
/// to `swapFromLabel` with ` (<lns>)` next to the symbol.
export function swapFromLabelWithLns(row, lnsMap) {
    if (!row)
        return ""
    var lns = row.definition && lnsMap && lnsMap[String(row.definition)] ? String(lnsMap[String(row.definition)]) : ""
    if (lns === "")
        return swapFromLabel(row)
    var copy = {}
    for (var k in row)
        copy[k] = row[k]
    copy.symbol = String(row.symbol || "") + " (" + lns + ")"
    return swapFromLabel(copy)
}

/// Verified `lns:<name>` label for a token transfer approval request, from the module's
/// `request.token_lns` or `lnsMap[request.asset]`.
export function tokenLnsForRequest(request, lnsMap) {
    if (!request)
        return ""
    if (typeof request.token_lns === "string" && request.token_lns.indexOf("lns:") === 0) {
        var name = lnsTokenNameValid(request.token_lns)
        if (name !== "")
            return "lns:" + name
    }
    if (request.asset && lnsMap && lnsMap[String(request.asset)])
        return String(lnsMap[String(request.asset)])
    return ""
}

/// The "Token" fact on a token transfer approval sheet: shows the verified `lns:<name>` label
/// next to the token name when matched, otherwise keeps "(named by its maker; not LEZ)".
export function tokenTransferFact(request, lnsMap) {
    var shown = tokenShown(request ? request.token_name : null)
    var lns = tokenLnsForRequest(request, lnsMap)
    return lns !== "" ? shown + " · " + lns + " (not LEZ)" : shown + " (named by its maker; not LEZ)"
}

/// Formats a token transfer amount with an optional verified `lns:<name>` label next to its symbol.
export function tokenAmountShownWithLns(known, definition, base, name, lns) {
    var shown = tokenAmountShown(known, definition, base, name)
    var tag = typeof lns === "string" ? clean(lns).trim() : ""
    return tag !== "" ? shown + " (" + tag + ")" : shown
}

// ── Pools (Names 0.23.3, Jef: "there should be pools to wLez FOR ALL TOKENS"): Logos's AMM
// through the module's cli_pools, cli_pool_check and cli_pool ──

/// A pool's pair as one key, whichever order the two tokens come in (pool ids are order-free).
export function poolKey(a, b) {
    var x = String(a || ""), y = String(b || "")
    return x < y ? x + "|" + y : y + "|" + x
}

/// cli_pools' value as a set of pair keys; null while it hasn't been read (nothing is hidden then).
export function poolPairs(pools) {
    if (!pools || !Array.isArray(pools.pools))
        return null
    var set = {}
    pools.pools.forEach(function(p) {
        if (p && p.a && p.b)
            set[poolKey(p.a, p.b)] = true
    })
    return set
}

/// The Get list, kept to tokens a pool trades for the pay token (LEZ trades as wLEZ). The 1:1
/// steps stay: LEZ → wLEZ (wrap) and wLEZ → LEZ (unwrap). `pairs` null: the list as it is.
export function swapToWithPools(list, payDefinition, pairs, wrappedNative) {
    var all = Array.isArray(list) ? list : []
    if (!pairs)
        return all
    var wn = wrappedNativeToken(wrappedNative)
    var pay = String(payDefinition || "")
    var via = pay === NATIVE_LEZ && wn ? wn.definition : pay
    return all.filter(function(t) {
        if (!t)
            return false
        if (t.native === true || t.definition === NATIVE_LEZ)
            return true
        if (pay === NATIVE_LEZ && wn && t.definition === wn.definition)
            return true
        return !!pairs[poolKey(via, t.definition)]
    })
}

/// The Get token to keep: `to` when the offered list (already pool-filtered) has it and it isn't the pay token, else "".
export function swapToKept(offered, to, payDefinition) {
    var t = String(to || "")
    if (t === "" || t === String(payDefinition || ""))
        return ""
    var list = Array.isArray(offered) ? offered : []
    return list.some(function(x) { return x && String(x.definition) === t }) ? t : ""
}

/// Whether a Pay-with row is the chosen one: same account, same token, same receive-address flag.
export function swapFromPicked(row, from, fromDefinition, fromAta) {
    if (!row || !from)
        return false
    return String(row.account || "") === String(from)
        && String(row.definition || "") === String(fromDefinition || "")
        && (String(row.ata || "") !== "") === (fromAta === true)
}

/// The tokens a pool can be made with: every swappable token but LEZ itself (it pools as wLEZ).
export function poolTokens(known) {
    return (Array.isArray(known) ? known : []).filter(function(t) { return t && t.definition && t.definition !== NATIVE_LEZ && t.native !== true })
}

/// The public account paying a pool deposit of `definition`: the one holding most of it (not the
/// receive address: "" lets the names tool use the token's own account, topped up from there).
export function poolAccountFor(fromRows, definition) {
    var best = null
    ;(Array.isArray(fromRows) ? fromRows : []).forEach(function(r) {
        if (!r || String(r.definition) !== String(definition) || r.ata)
            return
        if (best === null || shownMore(r.amount, best.amount))
            best = r
    })
    return best ? String(best.account) : ""
}

/// What a checked pool plan's send carries back (",max_a=…,max_b=…,min_lp=…" for an add,
/// ",lp=…,min_a=…,min_b=…" for a removal; "" for a new pool), so the send never goes through at
/// a worse price than the plan showed. null when the plan lacks them: check again.
export function poolAgreedText(plan, kind) {
    if (kind !== "add" && kind !== "remove")
        return ""
    var agreed = plan && plan.agreed
    if (!agreed || typeof agreed !== "object")
        return null
    var keys = kind === "add" ? ["max_a", "max_b", "min_lp"] : ["lp", "min_a", "min_b"]
    var out = ""
    for (var i = 0; i < keys.length; i++) {
        var v = String(agreed[keys[i]] === undefined || agreed[keys[i]] === null ? "" : agreed[keys[i]])
        if (!/^[0-9]{1,39}$/.test(v))
            return null
        out += "," + keys[i] + "=" + v
    }
    return out
}

/// A pool share as a percentage string ("99.99", "90.51", "100", "0.001"): "100" only when
/// `held` equals `supply` as text; otherwise capped at "99.99" so locked LP never reads as 100%.
export function sharePercent(held, supply) {
    var h = String(held === null || held === undefined ? "" : held).replace(/^0+(?=\d)/, "")
    var s = String(supply === null || supply === undefined ? "" : supply).replace(/^0+(?=\d)/, "")
    if (!/^[0-9]+$/.test(h) || !/^[1-9][0-9]*$/.test(s))
        return "0.00"
    if (h === s)
        return "100"
    var pct = Math.min(Number(h) / Number(s), 1) * 100
    var text = pct.toFixed(pct < 1 ? 3 : 2)
    return Number(text) >= 100 ? "99.99" : text
}

/// The kind chips offered in Pools: "Remove" only when the wallet holds a pool share.
export function poolKinds(hasShare) {
    var all = [{ k: "create", t: "Create a pool" }, { k: "add", t: "Add" }]
    if (hasShare === true)
        all.push({ k: "remove", t: "Remove" })
    return all
}

/// One pool as its list row reads: "TKNA / wLEZ · 10,000 TKNA and 10,000 wLEZ · yours 99.99%".
export function poolRowText(pool, known) {
    if (!pool)
        return ""
    var sym = function(def) {
        var k = (Array.isArray(known) ? known : []).filter(function(t) { return t && String(t.definition) === String(def) })[0]
        return k ? clean(String(k.symbol)) : "token " + idShort(String(def))
    }
    var mine = ""
    if (pool.lp_held && /^[0-9]+$/.test(String(pool.lp_held)) && /^[1-9][0-9]*$/.test(String(pool.lp_supply))) {
        mine = " · yours " + sharePercent(pool.lp_held, pool.lp_supply) + "%"
    }
    // At most 4 decimals in the list (Jef 2026-12-12: "496.537382485198630026 TKNB").
    var few = function(text) {
        return String(text).replace(/\.([0-9]+)/, function(m, f) { var t = f.slice(0, 4).replace(/0+$/, ""); return t === "" ? "" : "." + t })
    }
    return sym(pool.a) + " / " + sym(pool.b) + " · "
        + few(tokenAmountShown(known, pool.a, pool.reserve_a, sym(pool.a))) + " and "
        + few(tokenAmountShown(known, pool.b, pool.reserve_b, sym(pool.b))) + mine
}

// ── Pool shares (Names 0.23.7, Jef 2026-12-12: "WTF is LP token supposed to mean", then "we need
// to pull the LP data out too, we need some more details on a subpage"): a pool's LP token isn't a
// token row in Assets; each share is listed under "Your pools" and opens its own page. ──

/// A pool's LP token as the wallet names it (Jef 2026-12-12: "the LP token should be called like
/// NAMESWLEZ"): its two symbols run together in capitals. On chain Logos's exchange names every
/// pool's token "LP Token", so the wallet names it after its pair instead.
export function lpSymbol(symbolA, symbolB) {
    var a = clean(String(symbolA || "")).replace(/[^A-Za-z0-9]/g, ""), b = clean(String(symbolB || "")).replace(/[^A-Za-z0-9]/g, "")
    return a !== "" && b !== "" ? (a + b).toUpperCase() : "LP"
}

function poolsByLp(pools) {
    var byLp = {}
    ;(pools && Array.isArray(pools.pools) ? pools.pools : []).forEach(function(p) {
        if (p && p.lp_definition) byLp[String(p.lp_definition)] = p
    })
    return byLp
}

/// Whether an Assets row holds a pool share: a known pool's LP token, or a token Logos's exchange
/// named "LP Token" (the name it gives every pool's share; before the pools are read).
export function isPoolShareRow(row, pools) {
    if (!row || row.canonical !== true || !row.definition)
        return false
    return !!poolsByLp(pools)[String(row.definition)] || String(row.symbol) === "LP Token"
}

/// Assets rows without the pool shares (also what Swap's lists choose from: a share is taken out in Pools, not swapped).
export function withoutPoolShares(rows, pools) {
    return (Array.isArray(rows) ? rows : []).filter(function(r) { return !isPoolShareRow(r, pools) })
}

/// Each pool share the wallet holds, ready to show: its pool, the share, what it's worth now, the
/// pool's details for its page, and the three addresses behind it.
export function poolShares(rows, pools, known) {
    var byLp = poolsByLp(pools)
    var sym = function(def) {
        var k = (Array.isArray(known) ? known : []).filter(function(t) { return t && String(t.definition) === String(def) })[0]
        return k ? clean(String(k.symbol)) : "token " + idShort(String(def))
    }
    var whole = function(def, base) {
        return Number(String(tokenAmountShown(known, def, base, sym(def))).split(" ")[0].replace(/,/g, ""))
    }
    var shown = function(n) {
        if (!(n > 0)) return "0"
        // grouped(), not toLocaleString: Qt's JavaScript doesn't group digits ("10000").
        return n >= 1e21 ? String(Number(n.toPrecision(4))) : n >= 1000 ? grouped(String(Math.round(n))) : String(Number(n.toPrecision(4)))
    }
    var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "") }
    var out = []
    ;(Array.isArray(rows) ? rows : []).forEach(function(r) {
        if (!isPoolShareRow(r, pools))
            return
        var p = byLp[String(r.definition)] || null
        var held = r.asset && r.asset.base !== undefined && r.asset.base !== null && /^[0-9]+$/.test(String(r.asset.base))
            ? String(r.asset.base)
            : (/^[0-9,]+$/.test(String(r.amount)) && /[0-9]/.test(String(r.amount)) ? String(r.amount).replace(/,/g, "") : "0")
        var s = { key: String(r.key), account: String(r.account), lpDefinition: String(r.definition), held: held, known: p !== null,
                  title: "Pool share", line: "Reading which pool it is…", lines: [], addresses: [], a: "", b: "", pool: "" }
        s.addresses = [{ label: "Held at", id: bare(r.account) }, { label: "Pool token", id: String(r.definition) }]
        s.lp = "LP"
        if (p === null) {
            out.push(s)
            return
        }
        var supply = Number(p.lp_supply)
        var f = supply > 0 ? Math.min(Number(held) / supply, 1) : 0
        var ra = whole(p.a, p.reserve_a), rb = whole(p.b, p.reserve_b)
        var bps = Number(p.swap_fee_bps)
        s.pool = String(p.pool)
        s.a = String(p.a)
        s.b = String(p.b)
        s.title = sym(p.a) + " / " + sym(p.b) + " pool"
        s.lp = lpSymbol(sym(p.a), sym(p.b))
        s.addresses = [{ label: "Held at", id: bare(r.account) }, { label: s.lp, id: String(r.definition) }]
        s.share = sharePercent(held, p.lp_supply) + "%"
        s.worth = shown(ra * f) + " " + sym(p.a) + " + " + shown(rb * f) + " " + sym(p.b)
        s.line = grouped(held) + " " + s.lp + " · " + s.share + " of the pool · about " + s.worth
        s.lines = [
            { label: "Your share", value: s.share + " of the pool (" + grouped(held) + " of " + grouped(String(p.lp_supply)) + " " + s.lp + ")", mine: true },
            { label: "Worth now", value: "about " + s.worth + ", what you'd get back if you took it all out", mine: true },
            { label: "Pool holds", value: shown(ra) + " " + sym(p.a) + " and " + shown(rb) + " " + sym(p.b), mine: false },
            { label: "Price", value: ra > 0 && rb > 0 ? poolStartPrice(ra, rb, sym(p.a), sym(p.b)) : "none yet", mine: false },
            { label: "Swap fee", value: (bps >= 0 ? String(bps / 100) + "%" : "unknown") + " of each swap, kept in the pool: it adds to what every share is worth", mine: false },
            { label: "Locked", value: "1,000 " + s.lp + " stay in the pool forever, so it is never empty", mine: false },
            { label: "Name", value: s.lp + " is the wallet's name for this pool's token (on chain the exchange calls every pool's token \"LP Token\")", mine: false }
        ]
        s.addresses = [{ label: "Pool", id: String(p.pool) }].concat(s.addresses)
        out.push(s)
    })
    return out
}

/// The starting price a new pool's two deposits set, from the whole amounts typed: "1 TKNA = 2 wLEZ".
export function poolStartPrice(amountA, amountB, symbolA, symbolB) {
    var a = Number(String(amountA || "").replace(/,/g, "")), b = Number(String(amountB || "").replace(/,/g, ""))
    if (!(a > 0) || !(b > 0))
        return ""
    var p = b / a
    var shown = p >= 1000 ? grouped(String(Math.round(p))) : String(Number(p.toPrecision(6)))
    return "1 " + clean(String(symbolA)) + " = " + shown + " " + clean(String(symbolB))
}

/// What a pool check (the names tool's dry run) says will happen, as label/value lines.
export function poolPlanLines(plan, kind, symbolA, symbolB, amountA, amountB) {
    if (!plan)
        return []
    var neat = function(x) { return String(x).replace(/ \([0-9]+ base units\)$/, "") }
    var lp = lpSymbol(plan.name_a || symbolA, plan.name_b || symbolB)
    var lines = [{ label: "Pool", value: clean(String(plan.name_a || symbolA)) + " / " + clean(String(plan.name_b || symbolB)) }]
    if (kind === "remove") {
        lines.push({ label: "You burn", value: grouped(String(plan.lp)) + " of your " + grouped(String(plan.lp_held)) + " " + lp })
        lines.push({ label: "You get back", value: "about " + neat(plan.shown_a) + " and " + neat(plan.shown_b) })
        if (/^[0-9]+$/.test(String(plan.fee_hold || ""))) {
            var rFee = /^[0-9]+$/.test(String(plan.fee_about || ""))
                ? "about " + grouped(String(plan.fee_about)) + " LEZ (holds about " + grouped(String(plan.fee_hold)) + " LEZ while this runs)"
                : "holds about " + grouped(String(plan.fee_hold)) + " LEZ while this runs"
            lines.push({ label: "Network fee", value: rFee })
        }
        return lines
    }
    lines.push({ label: "You put in", value: neat(plan.shown_a) + " and " + neat(plan.shown_b) })
    if (kind === "create") {
        var price = poolStartPrice(amountA, amountB, plan.name_a || symbolA, plan.name_b || symbolB)
        if (price !== "")
            lines.push({ label: "Starting price", value: price })
        lines.push({ label: "You get", value: grouped(String(plan.lp_yours)) + " " + lp + ": the whole pool, less " + grouped(String(plan.lp_locked || "1000")) + " locked in it forever" })
        if (/^[0-9]+$/.test(String(plan.swap_fee_bps || "")))
            lines.push({ label: "Swap fee", value: (Number(plan.swap_fee_bps) / 100) + "% of every trade, kept by the pool for its LP holders" })
    } else {
        lines.push({ label: "You get", value: "about " + grouped(String(plan.lp_minted)) + " " + lp + " (" + String(plan.share_of_new || "") + " of the pool)" })
    }
    var moved = []
    if (/^[1-9][0-9]*$/.test(String(plan.from_receive_a || "")))
        moved.push(String(plan.name_a || symbolA))
    if (/^[1-9][0-9]*$/.test(String(plan.from_receive_b || "")))
        moved.push(String(plan.name_b || symbolB))
    if (moved.length > 0)
        lines.push({ label: "First", value: "moves " + moved.join(" and ") + " from your receive address to its own account (one more network fee)" })
    if (/^[0-9]+$/.test(String(plan.fee_hold || ""))) {
        var feeVal = /^[0-9]+$/.test(String(plan.fee_about || ""))
            ? "about " + grouped(String(plan.fee_about)) + " LEZ (holds about " + grouped(String(plan.fee_hold)) + " LEZ while this runs)"
            : "holds about " + grouped(String(plan.fee_hold)) + " LEZ while this runs"
        lines.push({ label: "Network fee", value: feeVal })
    }
    return lines
}

/// Whether the paying account can cover a checked pool plan's fee hold before any step is sent.
/// Returns `{ enough: true, line: "" }` when covered (or when an older tool reported no fee hold),
/// else `{ enough: false, line: "Needs about X LEZ held for fees; your main account has Y LEZ." }`.
export function poolFeeShortfall(plan, cliPublic) {
    if (!plan || typeof plan !== "object")
        return { enough: true, line: "" }
    var hold = String(plan.fee_hold || "").trim()
    if (!/^[0-9]+$/.test(hold))
        return { enough: true, line: "" }
    var bal = String(plan.fee_payer_balance !== undefined && plan.fee_payer_balance !== null
        ? plan.fee_payer_balance
        : (cliPublic && cliPublic.balance !== undefined && cliPublic.balance !== null ? cliPublic.balance : "")).trim()
    var short = plan.fee_covered === false
    if (!short && /^[0-9]+$/.test(bal)) {
        var sa = bal.replace(/^0+/, "") || "0"
        var sb = hold.replace(/^0+/, "") || "0"
        short = sa.length !== sb.length ? sa.length < sb.length : sa < sb
    }
    if (!short)
        return { enough: true, line: "" }
    var hasPart = /^[0-9]+$/.test(bal) ? "; your main account has " + grouped(bal) + " LEZ." : "."
    return {
        enough: false,
        line: "Needs about " + grouped(hold) + " LEZ held for fees" + hasPart
    }
}

/// The plan's heading: what really was checked.
export function poolPlanHeading() {
    return "worked out from the pool now"
}

/// The lines under the plan: what is and isn't checked, the fee, the limits. `tool` = cli_status().tool.
export function poolPlanNotes(kind, tool) {
    var first = tool && tool.bare === true
        ? "The amounts come from the pool and your balances now. This computer can't try the call before sending: if the network refuses it, its fee is still paid."
        : tool && tool.bare === false
            ? "The amounts come from the pool and your balances now. The call itself is tried on this computer when you press, before anything is sent."
            : "The amounts come from the pool and your balances now. The call itself isn't tried until you press."
    var fee = "Network fee: paid from your main account; worked out when you press and shown while it runs."
    var limit = kind === "create"
        ? "It expires 10 minutes after you press."
        : "It stops, sending nothing, if the pool's price moves more than 1% first; it expires 10 minutes after you press."
    return [first, fee, limit]
}

/// A running pool/swap job's line, with its fee estimate once the tool printed it.
export function poolWorkingLine(label, fee, logTail) {
    var base = label + ": sending it publicly, one block at a time (about a minute or more)."
    if (String(logTail || "").indexOf("can't check the call first") >= 0)
        return base + " This computer couldn't try the call first; if the network refuses it, its fee is still paid."
    var about = fee && fee.about !== null && fee.about !== undefined ? String(fee.about).trim() : ""
    if (/^[0-9]+$/.test(about))
        return base + " Network fee about " + shortAmount(about) + "."
    return base
}

/// The pool action's button and the job's label.
export function poolActionLabel(kind) {
    return kind === "create" ? "Create the pool" : kind === "add" ? "Add to the pool" : "Take it out"
}

/// A pool job's label: "Creating the TKNA / wLEZ pool".
export function poolJobLabel(kind, symbolA, symbolB) {
    var pair = clean(String(symbolA)) + " / " + clean(String(symbolB))
    return kind === "create" ? "Creating the " + pair + " pool" : kind === "add" ? "Adding to the " + pair + " pool" : "Taking your share out of the " + pair + " pool"
}

/// The block a finished job landed in: `value.block`, else the last "applied in block N" /
/// "paid in block N" / "Transaction is included in block N" line of `value.log_tail`. "" when none.
export function jobBlock(value) {
    if (!value || typeof value !== "object")
        return ""
    if (typeof value.block === "number" && Number.isInteger(value.block) && value.block >= 0)
        return String(value.block)
    if (typeof value.block === "string" && /^[0-9]+$/.test(value.block.trim()))
        return value.block.trim()
    var lines = String(value.log_tail || "").split(/\r?\n/)
    for (var i = lines.length - 1; i >= 0; i--) {
        var m = lines[i].trim().match(/^(?:applied in block|paid in block|Transaction is included in block) ([0-9]+)\.?$/)
        if (m)
            return m[1]
    }
    return ""
}

/// "<label>: done, in block 15162 (network fee 3,584,600)." Block and fee only when known.
export function jobDoneLine(label, value) {
    var block = jobBlock(value)
    var paid = value && value.fee && value.fee.paid !== null && value.fee.paid !== undefined ? String(value.fee.paid).trim() : ""
    var fee = /^[0-9]+$/.test(paid) ? paid : ""
    return label + ": done" + (block !== "" ? ", in block " + block : "") + (fee !== "" ? " (network fee " + grouped(fee) + ")" : "") + "."
}

/// A pool refusal in plain words (the names tool's own sentences, without the error plumbing).
export function poolProblemMessage(message) {
    var m = String(message || "").trim()
    m = m.replace(/^Error:\s*/i, "").replace(/^refused:\s*/i, "")
    var guest = m.match(/Guest panicked:\s*(.*)$/)
    if (guest)
        m = "The network refused it: " + guest[1]
    if (/pool exists already/.test(m))
        return m.replace(/:\s*add to it instead.*$/, "").trim() + ". Use Add in the list above."
    return m === "" ? "That didn't work. Try again." : m
}

// ── Names 0.21.18: fewer reads of every account ─────────────────────────────────────────────

/// What `loadWallet` says when the wallet answered and none of its accounts holds anything.
export const WALLET_NO_FUNDS = "None of the wallet's accounts has funds."
/// What it says while an account with nothing known of it is still to be read.
export const WALLET_NOT_READ = "Your accounts haven't all been read yet."

/// How long before the wallet is asked again while it has no funded account (Names 0.21.18).
/// The ask reads every public account of the wallet from the sequencer, so once the wallet has
/// answered "no funds" it is asked again only every 3 to 5 minutes (`random` in [0, 1) spreads
/// it), not every 6 s; money arriving is noticed sooner by the balance read (`loadCliBalance`
/// asks the wallet again when it sees funds). A wallet module that isn't running reads no
/// account, and is asked every 30 s as before; anything else (the first answer) every 6 s.
export function walletRecheckMs(problem, random) {
    if (problem === WALLET_NO_FUNDS || problem === WALLET_NOT_READ) {
        var r = Number(random)
        if (!(r >= 0 && r < 1)) r = 0
        return 180000 + Math.floor(r * 120000)
    }
    if (/not running/.test(String(problem || ""))) return 30000
    return 6000
}

/// A new draw in [0, 1) for `walletRecheckMs` (kept here: Main.qml draws nothing itself).
export function walletRecheckDraw() {
    return Math.random()
}

/// Whether a balance read (`cli_balance`'s value) shows a public account holding LEZ, so a
/// wallet read "no funds" is out of date and worth asking again now.
export function balanceShowsFunds(value) {
    var rows = value && Array.isArray(value.accounts) ? value.accounts : (Array.isArray(value) ? value : [])
    return rows.some(function(row) {
        if (!row || String(row.kind || "public") !== "public") return false
        var b = String(row.balance == null ? "" : row.balance).replace(/,/g, "")
        return /^[0-9]+$/.test(b) && /[1-9]/.test(b)
    })
}

/// How often the app asks the module for the balances quietly (Names 0.21.18). The ask is local:
/// the module answers with what it last read and reads at most one public account per ask when
/// one is due on its spaced plan, never every account together.
export const BALANCE_TICK_MS = 10000

/// A token amount in base units formatted for display (0.23.8): whole units for profile tokens
/// (`known` with `decimals > 0`), grouped integer otherwise.
export function tokenAmountDisplay(baseDigits, definition, known) {
    var digits = String(baseDigits === null || baseDigits === undefined ? "" : baseDigits).replace(/,/g, "")
    if (!/^\d+$/.test(digits))
        return digits
    var k = (Array.isArray(known) ? known : []).filter(function(t) { return t && String(t.definition) === String(definition) })[0] || null
    return k && Number(k.decimals) > 0 ? decimalShown(digits, k.decimals) : grouped(digits)
}

/// `x` as an array: a JS array as it is, a QML list (length + indexes) copied, else [].
export function listOf(x) {
    if (Array.isArray(x)) return x
    var out = []
    if (x && typeof x === "object" && typeof x.length === "number")
        for (var i = 0; i < x.length; i++) out.push(x[i])
    return out
}

/// One line listing each place an Assets row's token sits (used on the opened Assets row when
/// a token is held in more than one place).
export function assetPlacesLine(places, definition, known) {
    return listOf(places).filter(function(p) { return p && p.base && /[1-9]/.test(String(p.base)) }).map(function(p) {
        var shown = tokenAmountDisplay(p.base, definition, known)
        return p.ata ? shown + " at receive address " + idShort(p.ata) : shown + " in " + idShort(p.id || p.account)
    }).join(" · ")
}

/// Every public place a token `definition` sits in this wallet (0.23.8):
/// - the CLI's per-token holding account (`tokenAccount`, `tokenAccountBalance`),
/// - the main public account's receive address / ATA (`ata`, `ataBalance`),
/// - every other public holding account (`otherAccounts`), largest balance first.
///
/// Combines `assetRows` (bridge_net_balances canonical rows, including merged rows with `places`),
/// `holdings` (cli_token_holdings.holdings), `byDefinition` (cli_token_holdings.by_definition),
/// `tokenAccounts` (cli_token_holdings.token_accounts from names.json), and `cliAccounts`
/// (labels `token:<first 8 of def>`), deduplicating by bare account ID so every place counts once.
export function tokenPlaces(definition, assetRows, holdings, byDefinition, tokenAccounts, cliAccounts, main, known) {
    var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "").trim() }
    var cleanDigits = function(v) {
        var s = String(v === null || v === undefined ? "" : v).replace(/,/g, "").trim()
        return /^\d+$/.test(s) ? s.replace(/^0+(?=\d)/, "") : "0"
    }
    var def = String(definition || "").trim()
    var mainId = bare(main)
    var prefix = def.length >= 8 ? "token:" + def.substr(0, 8) : ""
    var knownTok = (Array.isArray(known) ? known : []).filter(function(t) { return t && String(t.definition) === def })[0] || null
    var byDef = (Array.isArray(byDefinition) ? byDefinition : []).filter(function(d) { return d && String(d.definition) === def })[0] || null

    // 1. Identify the CLI's per-token account (`find_token_account(def)`).
    var tokenAccount = ""
    if (byDef && byDef.token_account)
        tokenAccount = bare(byDef.token_account)
    if (tokenAccount === "" && tokenAccounts && typeof tokenAccounts === "object" && tokenAccounts[def])
        tokenAccount = bare(tokenAccounts[def])
    if (tokenAccount === "" && prefix !== "") {
        var labeled = (Array.isArray(cliAccounts) ? cliAccounts : []).filter(function(a) {
            return a && a.kind === "public" && String(a.label || "").trim() === prefix
        })[0] || null
        if (labeled && labeled.account)
            tokenAccount = bare(labeled.account)
    }

    // 2. Collect main account's ATA and direct public holdings from `assetRows`.
    var ata = ""
    var ataBalance = "0"
    var ataFromAssets = false
    var byAccount = {}
    var fromAssets = {}
    var assetSymbol = ""
    var rowBase = function(r) {
        if (r && r.asset && r.asset.base !== undefined && r.asset.base !== null)
            return cleanDigits(r.asset.base)
        if (r && r.base !== undefined && r.base !== null)
            return cleanDigits(r.base)
        return cleanDigits(r ? r.amount : "0")
    }
    ;(Array.isArray(assetRows) ? assetRows : []).forEach(function(r) {
        if (!r || !r.canonical || r.older || r.priv || r.watched || r.viewOnly || String(r.definition) !== def)
            return
        if (assetSymbol === "" && r.symbol)
            assetSymbol = String(r.symbol)
        var rPlaces = listOf(r.places)
        if (rPlaces.length > 0) {
            rPlaces.forEach(function(p) {
                if (!p) return
                var bal = cleanDigits(p.base !== undefined ? p.base : p.amount)
                if (p.ata) {
                    if (mainId !== "" && bare(p.account) === mainId) {
                        ata = bare(p.ata)
                        ataBalance = bal
                        ataFromAssets = true
                    }
                } else {
                    var pid = bare(p.account || p.id)
                    if (pid !== "") {
                        byAccount[pid] = bal
                        fromAssets[pid] = true
                    }
                }
            })
            return
        }
        var bal = rowBase(r)
        if (r.ata) {
            if (mainId !== "" && bare(r.account) === mainId) {
                ata = bare(r.ata)
                ataBalance = bal
                ataFromAssets = true
            }
        } else {
            var id = bare(r.account)
            if (id !== "") {
                byAccount[id] = bal
                fromAssets[id] = true
            }
        }
    })

    // 3. Fill in anything not yet read by `assetRows` from `byDefinition` and `holdings`.
    if (!ataFromAssets && byDef && byDef.ata) {
        ata = bare(byDef.ata)
        ataBalance = cleanDigits(byDef.ata_balance)
    }
    if (byDef) {
        if (byDef.token_account) {
            var taId = bare(byDef.token_account)
            if (taId !== "" && !fromAssets[taId])
                byAccount[taId] = cleanDigits(byDef.token_account_balance)
        }
        ;(Array.isArray(byDef.other) ? byDef.other : []).forEach(function(o) {
            if (!o || o.account_kind === "private" || o.private === true) return
            var oid = bare(o.account)
            if (oid !== "" && !fromAssets[oid] && byAccount[oid] === undefined)
                byAccount[oid] = cleanDigits(o.balance)
        })
    }
    var holdingSymbol = ""
    ;(Array.isArray(holdings) ? holdings : []).forEach(function(h) {
        if (!h || h.account_kind === "private" || h.private === true || String(h.definition) !== def)
            return
        if (holdingSymbol === "" && h.name)
            holdingSymbol = tokenShown(h.name)
        var hid = bare(h.account)
        if (hid !== "" && byAccount[hid] === undefined)
            byAccount[hid] = cleanDigits(h.balance)
    })

    // 4. Compute exact totals and ordered places.
    var tokenAccountBalance = tokenAccount !== "" && byAccount[tokenAccount] !== undefined ? byAccount[tokenAccount] : "0"
    var autoBalance = addDigits(tokenAccountBalance, ataBalance) || "0"
    var otherAccounts = Object.keys(byAccount).filter(function(id) {
        return id !== tokenAccount && byAccount[id] !== "0"
    }).map(function(id) {
        return { account: "Public/" + id, id: id, balance: byAccount[id] }
    }).sort(function(a, b) {
        return a.balance === b.balance ? (a.id < b.id ? -1 : a.id > b.id ? 1 : 0) : atLeast(a.balance, b.balance) ? -1 : 1
    })
    var total = otherAccounts.reduce(function(sum, a) { return addDigits(sum, a.balance) || sum }, autoBalance)
    var places = []
    if (tokenAccount !== "" && tokenAccountBalance !== "0")
        places.push({ kind: "token_account", account: "Public/" + tokenAccount, id: tokenAccount, balance: tokenAccountBalance })
    if (ata !== "" && ataBalance !== "0")
        places.push({ kind: "ata", account: "Public/" + ata, id: ata, balance: ataBalance })
    otherAccounts.forEach(function(a) {
        places.push({ kind: "account", account: a.account, id: a.id, balance: a.balance })
    })
    var symbol = knownTok && knownTok.symbol ? String(knownTok.symbol)
        : assetSymbol !== "" ? assetSymbol
        : byDef && byDef.name ? tokenShown(byDef.name)
        : holdingSymbol !== "" ? holdingSymbol
        : "token " + idShort(def)

    return {
        definition: def,
        symbol: symbol,
        decimals: knownTok ? Number(knownTok.decimals) || 0 : 0,
        tokenAccount: tokenAccount,
        tokenAccountBalance: tokenAccountBalance,
        ata: ata,
        ataBalance: ataBalance,
        autoBalance: autoBalance,
        otherAccounts: otherAccounts,
        total: total,
        places: places,
    }
}

/// Plans a public token send of `amountBase` (base-unit digits) from `places` (output of
/// `tokenPlaces`). Returns:
/// - `{ ok: true, mode: "auto"|"account", source, fromLine, needsTopUp, topUp, createsTokenAccount, problem: "" }`
/// - `{ ok: false, mode: "short"|"split", source: "", fromLine: "", needsTopUp: false, topUp: "0", createsTokenAccount: false, problem }`
/// - `null` when `places` or `amountBase` isn't a positive integer.
export function tokenSendPlan(places, amountBase, known) {
    if (!places || typeof places !== "object")
        return null
    var amt = String(amountBase === null || amountBase === undefined ? "" : amountBase).replace(/,/g, "").trim()
    if (!/^\d+$/.test(amt) || /^0*$/.test(amt))
        return null
    amt = amt.replace(/^0+(?=\d)/, "")
    var fmt = function(d) { return tokenAmountDisplay(d, places.definition, known) }
    var breakdown = function() {
        return (places.places || []).map(function(p) {
            return p.kind === "ata"
                ? fmt(p.balance) + " at receive address " + idShort(p.id)
                : fmt(p.balance) + " in " + idShort(p.id)
        }).join(", ")
    }
    if (!atLeast(places.total, amt)) {
        var shortMsg = places.total === "0"
            ? "You hold 0 " + places.symbol + ", less than " + fmt(amt) + "."
            : "You hold " + fmt(places.total) + " " + places.symbol + " in all (" + breakdown() + "), less than " + fmt(amt) + "."
        return { ok: false, mode: "short", source: "", fromLine: "", splitNote: "", needsTopUp: false, topUp: "0", createsTokenAccount: false, problem: shortMsg }
    }
    // Official path: token account + optional top-up from main receive address (ATA).
    if (places.autoBalance !== "0" && atLeast(places.autoBalance, amt)) {
        var taId = places.tokenAccount
        var taBal = places.tokenAccountBalance
        var ataId = places.ata
        var ataBal = places.ataBalance
        var needsTopUp = !atLeast(taBal, amt)
        var topUp = needsTopUp ? (subDigits(amt, taBal) || "0") : "0"
        var fromLine = ""
        var splitNote = ""
        if (!needsTopUp) {
            fromLine = "Your " + places.symbol + " token account " + idShort(taId) + " (" + fmt(taBal) + ")"
        } else if (taId !== "" && taBal !== "0") {
            fromLine = "Your " + places.symbol + " token account " + idShort(taId) + " (" + fmt(taBal) + "), topped up with " + fmt(topUp) + " from your receive address " + idShort(ataId)
            splitNote = "Your token account holds " + fmt(taBal) + " " + places.symbol + "; moving " + fmt(topUp) + " more from your receive address, then sending " + fmt(amt) + "."
        } else if (taId !== "") {
            fromLine = "Your receive address " + idShort(ataId) + " (" + fmt(ataBal) + "), via your " + places.symbol + " token account " + idShort(taId)
        } else {
            fromLine = "Your receive address " + idShort(ataId) + " (" + fmt(ataBal) + ") — sets up a " + places.symbol + " token account first"
        }
        return {
            ok: true,
            mode: "auto",
            source: "auto",
            fromLine: fromLine,
            splitNote: splitNote,
            needsTopUp: needsTopUp,
            topUp: topUp,
            createsTokenAccount: needsTopUp && taId === "",
            problem: "",
        }
    }
    // Single other public holding account that covers `amt` on its own.
    var others = Array.isArray(places.otherAccounts) ? places.otherAccounts : []
    for (var i = 0; i < others.length; i++) {
        if (atLeast(others[i].balance, amt)) {
            return {
                ok: true,
                mode: "account",
                source: others[i].account,
                fromLine: "Your " + places.symbol + " account " + idShort(others[i].id) + " (" + fmt(others[i].balance) + ")",
                splitNote: "",
                needsTopUp: false,
                topUp: "0",
                createsTokenAccount: false,
                problem: "",
            }
        }
    }
    // Total covers `amt`, but balances are split across accounts that one send can't combine.
    var bestOther = others.length > 0 ? others[0] : null
    var maxDesc = ""
    if (bestOther === null || atLeast(places.autoBalance, bestOther.balance)) {
        if (places.tokenAccount !== "" && places.tokenAccountBalance !== "0" && places.ata !== "" && places.ataBalance !== "0")
            maxDesc = fmt(places.autoBalance) + " (" + idShort(places.tokenAccount) + " plus receive address " + idShort(places.ata) + ")"
        else if (places.ata !== "" && places.ataBalance !== "0")
            maxDesc = fmt(places.autoBalance) + " from receive address " + idShort(places.ata)
        else
            maxDesc = fmt(places.autoBalance) + " from " + idShort(places.tokenAccount)
    } else {
        maxDesc = fmt(bestOther.balance) + " from " + idShort(bestOther.id)
    }
    return {
        ok: false,
        mode: "split",
        source: "",
        fromLine: "",
        splitNote: "",
        needsTopUp: false,
        topUp: "0",
        createsTokenAccount: false,
        problem: "You hold " + fmt(places.total) + " " + places.symbol + " in all, split across accounts (" + breakdown() + "). One send can take at most " + maxDesc + "; send in two steps, or move them into one account first.",
    }
}

/// The Send row for a public token from `tokenPlaces` (null when the wallet holds 0).
export function tokenSendRowFromPlaces(places, known) {
    if (!places || !places.definition || /^0*$/.test(String(places.total || "0")))
        return null
    var acct = places.tokenAccount !== "" ? "Public/" + places.tokenAccount
        : (places.otherAccounts && places.otherAccounts.length > 0 ? places.otherAccounts[0].account : "")
    return {
        id: "token-" + places.definition + "-public",
        kind: "token",
        title: places.symbol,
        sub: "Public · token on LEZ",
        address: places.definition,
        balance: places.total,
        amountShown: tokenAmountDisplay(places.total, places.definition, known),
        fromPrivate: false,
        definition: places.definition,
        key: "",
        account: acct,
        canSend: true,
        places: places,
    }
}

/// The total to show for a token while one of its sends is running or just ended.
/// `hold`: null, or {definition, before, amount, own, ended}: `before` = the total (base units) when Send it was
/// pressed; `amount` = what is being sent; `own` = true when it goes to another account of this wallet;
/// `ended` = the job ended in "done". While it runs the figure never exceeds `before`; once it ended it never
/// exceeds `before − amount` (or `before` when `own`). Lower readings pass through.
export function totalDuringSend(total, definition, hold) {
    var t = String(total === null || total === undefined ? "" : total)
    if (!hold || typeof hold !== "object" || String(hold.definition || "") !== String(definition || ""))
        return t
    var before = String(hold.before === null || hold.before === undefined ? "" : hold.before).trim()
    var amount = String(hold.amount === null || hold.amount === undefined ? "0" : hold.amount).trim()
    if (!/^[0-9]+$/.test(t) || !/^[0-9]+$/.test(before))
        return t
    var cap = !hold.ended || hold.own === true ? before : subDigitsOrZero(before, /^[0-9]+$/.test(amount) ? amount : "0")
    return atLeast(t, cap) ? cap : t
}

/// The Assets rows with a token's figure marked `checking` while its own token account (`tokenAccounts`:
/// definition → account) is among the accounts not read yet (`blocks`: each {account, unread}).
export function withPartialTotals(rows, tokenAccounts, blocks) {
    var list = Array.isArray(rows) ? rows : []
    var map = tokenAccounts && typeof tokenAccounts === "object" ? tokenAccounts : null
    if (!map || !Array.isArray(blocks) || blocks.length === 0)
        return list
    var bare = function(a) { return String(a || "").replace(/^(Public|Private)\//, "") }
    var unread = {}
    for (var i = 0; i < blocks.length; i++) {
        var b = blocks[i]
        if (b && b.unread === true) {
            var id = bare(b.account)
            if (id !== "") unread[id] = true
        }
    }
    return list.map(function(r) {
        if (!r || !r.canonical || r.priv === true || !r.definition)
            return r
        var acct = map[r.definition]
        if (!acct)
            return r
        var ta = bare(acct)
        if (ta !== "" && unread[ta] === true)
            return Object.assign({}, r, { checking: true })
        return r
    })
}

/// Send's deduplicated "From" list (0.23.8): LEZ accounts, Logos Blockchain keys, private tokens
/// (when not on LEZ 0.4), and one combined row per public token counting every public holding
/// account plus the main account's receive address (ATA).
export function buildSendFromRows(walletRows, assetRows, holdings, byDefinition, tokenAccounts, cliAccounts, main, known, namesNet, hold) {
    var out = []
    var pubDefs = []
    var seenDef = {}
    var addDef = function(def) {
        var d = String(def || "").trim()
        if (d !== "" && !seenDef[d]) { seenDef[d] = true; pubDefs.push(d) }
    }
    ;(Array.isArray(walletRows) ? walletRows : []).forEach(function(row) {
        if (!row) return
        if (row.kind === "token" && !row.fromPrivate) {
            addDef(row.definition)
            return
        }
        if (row.balance !== null && row.balance !== "0" && !(namesNet === "0.4" && row.fromPrivate))
            out.push(row)
    })
    ;(Array.isArray(assetRows) ? assetRows : []).forEach(function(r) {
        if (r && r.canonical && !r.older && !r.priv && !r.watched && !r.viewOnly && r.definition && amountHolds(r.amount))
            addDef(r.definition)
    })
    ;(Array.isArray(byDefinition) ? byDefinition : []).forEach(function(d) {
        if (d && d.definition) addDef(d.definition)
    })
    ;(Array.isArray(holdings) ? holdings : []).forEach(function(h) {
        if (h && h.account_kind !== "private" && h.private !== true && h.definition && h.balance !== "0")
            addDef(h.definition)
    })
    pubDefs.forEach(function(def) {
        var p = tokenPlaces(def, assetRows, holdings, byDefinition, tokenAccounts, cliAccounts, main, known)
        p = Object.assign({}, p, { total: totalDuringSend(p.total, def, hold) })
        var row = tokenSendRowFromPlaces(p, known)
        if (row !== null)
            out.push(row)
    })
    return out
}

/// Encodes the first argument (`definition`) to `cli_token_send`: plain `definition` for private
/// or non-official sends, or `JSON.stringify({ definition, from })` on official public sends so
/// the module sends strictly from the source Review named (`"auto"` or `"Public/<id>"`).
export function tokenSendTarget(definition, plan, fromPrivate, isOfficial) {
    var def = String(definition || "").trim()
    if (fromPrivate || !isOfficial || !plan || !plan.ok || !plan.source)
        return def
    return JSON.stringify({ definition: def, from: plan.source })
}

// ── 0.24.2: no empty pages, no false alarms ──────────────────────────────────────────────

/// Rewrites any legacy "bridge test network" phrasing from module replies into "LEZ testnet".
export function plainNetworkWords(text) {
    var s = String(text === undefined || text === null ? "" : text)
    if (s === "")
        return ""
    return s
        .replace(/\bThe bridge test network\b/g, "The LEZ testnet")
        .replace(/\bthe bridge test network\b/g, "the LEZ testnet")
        .replace(/\bBridge test network\b/g, "LEZ testnet")
        .replace(/\bbridge test network\b/g, "LEZ testnet")
}

/// What the Register page shows when `wallet` has no usable (funded) public account yet,
/// so an available name never lands on an empty page below "Register from a public account below."
/// Returns `null` for locked/reserved names, else `{title, text, actionLabel, faucetAccount, faucetLabel}`.
export function registerEmptyState(opts) {
    var o = opts || {}
    if (o.locked === true)
        return null
    var hasWallet = o.hasWallet === true
    var pubRaw = String(o.publicAccount || "").trim()
    var pubId = pubRaw.replace(/^Public\//, "")
    var pub = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(pubId) ? "Public/" + pubId : ""
    var net = String(o.namesNet || "0.4")
    if (!hasWallet) {
        return {
            title: "Create a wallet first",
            text: "You need a wallet with a funded public account to register a name.",
            actionLabel: "Create my wallet",
            faucetAccount: "",
            faucetLabel: ""
        }
    }
    if (pub !== "") {
        var faucetOn = o.faucetOffered === true
        var amt = String(o.faucetAmount || "0")
        return {
            title: faucetOn ? "Get test LEZ to register" : "Add LEZ to register",
            text: faucetOn
                ? "Your public account has no LEZ yet. Claim free test LEZ from the faucet below, or open your Wallet."
                : "Your public account has no LEZ yet.",
            unfunded: true,
            getLez: !faucetOn,
            actionLabel: "Open Wallet",
            faucetAccount: faucetOn ? pub : "",
            faucetLabel: faucetOn ? "Get " + grouped(amt) + " test LEZ" : ""
        }
    }
    return {
        title: "No public account yet",
        text: net === "0.4"
            ? "Names on LEZ 0.4.1 are registered from a public account. Open your Wallet to add one."
            : "Registering publicly needs a public account. Open your Wallet to add one.",
        actionLabel: "Open Wallet",
        faucetAccount: "",
        faucetLabel: ""
    }
}

/// Estimated network fee (digit string) for registering a name, or "" when no quote is available.
export function registerFeeAbout(feeQuote, fromPrivate) {
    if (fromPrivate) {
        var est = feeQuote ? feeQuote.private_transfer : null
        var about = est && est.about !== null && est.about !== undefined ? String(est.about).trim() : ""
        return /^[0-9]+$/.test(about) ? about : ""
    }
    var base = feeQuote ? Number(feeQuote.base_fee_exec) : NaN
    if (base > 0 && isFinite(base))
        return String(Math.ceil(CALL_CYCLES.register * base / 1000) * 1000)
    return ""
}

/// Registration price line with explicit LEZ unit and the estimated network fee when known.
export function registerPriceLine(qp, feeQuote, fromPrivate) {
    if (!qp || typeof qp !== "object")
        return ""
    if (qp.mode === "unconfigured")
        return "This registry isn't open for registrations yet."
    var fee = registerFeeAbout(feeQuote, fromPrivate)
    if (qp.mode === "deposit") {
        return "Deposit " + grouped(qp.total) + " LEZ, refunded in full when you release it"
            + (fee !== "" ? ", plus a network fee of about " + grouped(fee) + " LEZ." : ", plus a network fee.")
    }
    var breakdown = someAmount(qp.premium)
        ? " (base " + grouped(qp.base) + " LEZ + re-release premium " + grouped(qp.premium) + " LEZ)"
        : ""
    return "Price for " + qp.label + ": " + grouped(qp.total) + " LEZ" + breakdown
        + (fee !== "" ? ", plus a network fee of about " + grouped(fee) + " LEZ." : ", plus a network fee.")
}

/// Chosen account's LEZ balance next to what registering needs (price + fee/hold).
export function registerBalanceLine(balance, shortfall) {
    var bal = balance !== undefined && balance !== null ? String(balance).trim() : ""
    if (!/^[0-9]+$/.test(bal))
        return ""
    var sf = shortfall || null
    var needed = sf && sf.needed && /^[0-9]+$/.test(String(sf.needed)) ? String(sf.needed) : ""
    if (needed === "" || needed === "0")
        return "Your account has " + grouped(bal) + " LEZ."
    if (sf.enough === false) {
        var shortAmt = sf.short && /^[0-9]+$/.test(String(sf.short)) ? String(sf.short) : subDigitsOrZero(needed, bal)
        return "Your account has " + grouped(bal) + " LEZ — needs about " + grouped(needed) + " LEZ (" + grouped(shortAmt) + " LEZ short)."
    }
    return "Your account has " + grouped(bal) + " LEZ (needs about " + grouped(needed) + " LEZ including fee hold)."
}

/// What an account with no LEZ is short of for the price read (`qp`); "" without a price.
export function registerNoFundsLine(qp, tool, feeQuote) {
    if (!qp || qp.mode === "unconfigured")
        return ""
    if (registerHold(tool, feeQuote) !== null)
        return registerBalanceLine("0", registerShortfall("0", { deposit: qp.total, mode: qp.mode }, tool, feeQuote))
    return "Your account has 0 LEZ — needs " + grouped(qp.total) + " LEZ and the network fee."
}

/// The page that registers a name in the browser, paid from its own free test LEZ. It runs on the
/// public LEZ testnet only: "" on LEZ 0.3, a custom network or another zone.
export const REGISTER_SITE = "https://nameswallet.app/lns"
export function registerSite(net, choice, zoneHome) {
    return net === "0.4" && choice === "lez-0.4" && zoneHome !== false ? REGISTER_SITE : ""
}

/// How to get a name without LEZ. The site's free LEZ goes to the page's own address and pays for
/// the name (8 or more characters, up to a year: its words), so it isn't said to fill this wallet.
export function getLezLine(name, site) {
    if (!site)
        return "Ask a friend to send you LEZ."
    var at = String(site).replace(/^https:\/\//, "")
    if (String(name || "").length >= 8)
        return "Short of LEZ? " + at + " registers " + name + " to your account with free test LEZ, for up to a year. It runs in your web browser, takes about 30 minutes, and asks for your account's initial key: Receive shows it. Or ask a friend to send you LEZ."
    return "Ask a friend to send you LEZ. Or pick a name of 8 or more characters: " + at + " registers one to your account with free test LEZ, in your web browser."
}

/// When the chosen term doesn't fit `balance`, returns the longest shorter term that fits
/// (`{term, label, total, needed}`), or `null` if none fits (or already on 30 days / deposit mode).
export function registerShorterTerm(quote, currentTerm, balance, tool, feeQuote) {
    if (!quote || typeof quote !== "object" || quote.mode === "deposit")
        return null
    var order = ["30d", "1y", "5y", "permanent"]
    var idx = order.indexOf(String(currentTerm || "1y"))
    if (idx <= 0)
        return null
    for (var i = idx - 1; i >= 0; i--) {
        var t = order[i]
        var qp = quotePrice(quote, t)
        if (!qp)
            continue
        var sf = registerShortfall(balance, { deposit: qp.total }, tool, feeQuote)
        if (sf.enough)
            return { term: t, label: qp.label, total: qp.total, needed: sf.needed }
    }
    return null
}

/// What Search says of a name nobody holds: "underway" (this wallet is registering it privately),
/// "reserved", "free", "failed" (its price and tier couldn't be read) or "checking". Only a tier that
/// was read makes a name free. `lockedUpTo` is the active registry's own setting (0: not known): a
/// name that short is reserved without waiting; the registry's answer for the name wins over it.
export function missingState(opts) {
    var o = opts || {}
    if (o.underway)
        return "underway"
    if (o.deposit)
        return o.deposit.tier === "locked" ? "reserved" : "free"
    var name = String(o.name || "")
    if (name !== "" && name.indexOf(".") < 0 && name.length <= (Number(o.lockedUpTo) || 0))
        return "reserved"
    return o.failed ? "failed" : "checking"
}

/// Why a reserved name can't be registered, with the registry's own length when it is known.
export function reservedLine(lockedUpTo) {
    var n = Number(lockedUpTo) || 0
    var words = ["", "one", "two", "three", "four", "five", "six"]
    var short_ = n <= 0 ? "some short names" : n === 1 ? "names of one character" : "names of one to " + (words[n] || n) + " characters"
    return "Reserved: common names and " + short_ + " are locked. Please ask Jef to release this name."
}

/// Plain-English reason when the public Register button is disabled and no other notice explains why.
export function registerDisabledReason(opts) {
    var o = opts || {}
    if (o.sending || o.followed || o.pendingCommitBlocks || o.inGrace || (o.shortfallEnough === false && !o.balanceChecking))
        return ""
    if (o.alreadyMine)
        return "You already hold this name."
    if (o.balanceChecking)
        return "Checking what the account holds…"
    if (o.quoteLoading)
        return "Checking the price…"
    if (!o.deposit)
        return "Checking the registry price…"
    if (o.deposit.tier === "locked")
        return "This name is locked. Please ask Jef to release it."
    if (o.deposit.mode === "unconfigured")
        return "This registry isn't open for registrations yet."
    if (o.priceUnread)
        return "Registering waits for the price."
    return ""
}

export const FAUCET_WAITING_LINE = "Asked the faucet. Test LEZ usually arrives in a minute or two."
export const FAUCET_POLL_MS = 15000
export const FAUCET_POLL_WINDOW_MS = 600000
/// How long a claim whose test LEZ hasn't shown yet makes the faucet's "already got it" mean
/// "it was sent", not "no" (0.26.2).
export const FAUCET_CLAIM_KEEP_MS = 1800000
export const FAUCET_SENT_LINE = "The faucet already sent it, and it is on its way. Names shows it here as soon as it arrives."
export const FAUCET_LATE_LINE = "Not here yet. The network can take a while; Names shows it as soon as your balance has it."

/// A press of "Get test LEZ": the claim to carry, {before, claimAt, earlier}. A claim made in the
/// last half hour and not seen to arrive keeps its own balance to compare with (`earlier`); else
/// a new one starts from `balance`.
export function faucetClaimStart(prior, balance, nowMs) {
    var p = prior && typeof prior === "object" ? prior : {}
    var at = Number(p.claimAt) || 0
    var now = Number(nowMs) || 0
    if (at > 0 && now - at < FAUCET_CLAIM_KEEP_MS)
        return { before: String(p.before === undefined || p.before === null ? "" : p.before), claimAt: at, earlier: true }
    return { before: String(balance === undefined || balance === null ? "" : balance), claimAt: 0, earlier: false }
}

/// The account's state after the faucet's answer `reply` (`faucetReply`) for `claim`. A "done" is
/// watched until the balance shows it; an "already got it" for a claim of ours that hasn't shown
/// is a wait; any other answer is as the faucet said it.
export function faucetAnswered(reply, claim, nowMs) {
    var now = Number(nowMs) || 0
    var c = claim || {}
    if (reply.kind === "done")
        return { busy: false, line: reply.line, kind: "done", before: c.before, claimAt: now, watchUntil: now + FAUCET_POLL_WINDOW_MS }
    // Still no answer after minutes of asking: it was asked, so it is watched for.
    if (reply.pending)
        return faucetUnanswered(c, now)
    if (reply.already && c.earlier)
        return { busy: false, line: FAUCET_SENT_LINE, kind: "waiting", before: c.before, claimAt: c.claimAt, watchUntil: now + FAUCET_POLL_WINDOW_MS }
    return { busy: false, line: reply.line, kind: reply.kind, before: c.before, claimAt: c.earlier ? c.claimAt : 0, watchUntil: c.earlier ? now + FAUCET_POLL_WINDOW_MS : 0 }
}

/// The state of a claim the faucet was asked for and didn't answer in time.
export function faucetUnanswered(claim, nowMs) {
    var now = Number(nowMs) || 0
    var c = claim || {}
    return { busy: false, line: FAUCET_WAITING_LINE, kind: "waiting", before: c.before, claimAt: c.earlier ? c.claimAt : now, watchUntil: now + FAUCET_POLL_WINDOW_MS }
}

/// True when a faucet request was sent and then timed out waiting for the HTTP/RPC response
/// (the faucet waits ~60-70 s for its transaction to land in a block). False when the request
/// could not be sent (DNS/connect refused) or the faucet itself refused.
export function faucetTimedOutAfterSend(message) {
    var s = String(message || "")
    if (s === "")
        return false
    if (/dns|resolve|connection refused|failed to connect|connect timed out|timed out connecting|network is unreachable|host is unreachable|refused bridge_faucet|no such method|HTTP 4\d\d|isn't a public account|LEZ 0\.3/i.test(s))
        return false
    return /timed out reading response|read timed out|timeout reading|response timed out|timed out waiting|gateway time-?out|HTTP 504|reply broke off|took too long|didn't answer|no answer/i.test(s)
}

/// Classifies a `faucet_claim` error callback: post-send response timeouts become amber "waiting"
/// (and trigger balance polling); real send failures or refusals stay red "problem".
export function faucetClaimError(message, format) {
    if (faucetTimedOutAfterSend(message))
        return { timedOutAfterSend: true, line: FAUCET_WAITING_LINE, kind: "waiting" }
    var text = plainNetworkWords(typeof format === "function" ? format(message) : String(message || ""))
    return { timedOutAfterSend: false, line: text, kind: noticeKind(text, true) }
}

/// Native LEZ balance (digit string) for `account` from `bridgeNet.read.accounts` or `wallet`,
/// or `""` when not yet read. An account read as `found: false` has `"0"`.
export function bridgeNetNativeFor(bridgeNet, account, wallet) {
    var want = String(account || "").replace(/^Public\//, "")
    if (want === "")
        return ""
    var accts = bridgeNet && bridgeNet.read && Array.isArray(bridgeNet.read.accounts) ? bridgeNet.read.accounts : []
    var unseen = ""
    for (var i = 0; i < accts.length; i++) {
        var a = accts[i]
        if (!a || String(a.account || "").replace(/^Public\//, "") !== want)
            continue
        if (a.found === true && a.native !== undefined && a.native !== null && /^[0-9]+$/.test(String(a.native)))
            return String(a.native)
        // Not on the chain when it was read; the wallet's own read may be newer (0.26.2: this
        // "0" hid test LEZ the wallet already showed).
        if (a.found === false)
            unseen = "0"
    }
    var w = Array.isArray(wallet) ? wallet : []
    for (var j = 0; j < w.length; j++) {
        var wa = w[j]
        if (wa && String(wa.account || "").replace(/^Public\//, "") === want && wa.balance !== undefined && wa.balance !== null && /^[0-9]+$/.test(String(wa.balance)))
            return String(wa.balance)
    }
    return unseen
}

/// Reconciles `faucetState` against the latest balances:
/// - When an account's balance rises above its pre-faucet `before` snapshot, clears any waiting or
///   stale red faucet error and replaces it with `"Arrived: +X LEZ."` (`kind: "done"`).
/// - When a timeout-wait window (`watchUntil`) elapses with no rise yet, stops polling cleanly.
/// Returns `{state, changed, arrived}`.
export function reconcileFaucetStates(faucetState, bridgeNet, wallet, nowMs) {
    var cur = faucetState && typeof faucetState === "object" ? faucetState : {}
    var keys = Object.keys(cur)
    var next = {}
    var changed = false
    var arrived = false
    var now = Number(nowMs) || 0
    for (var i = 0; i < keys.length; i++) {
        var acct = keys[i]
        var st = cur[acct]
        if (!st || typeof st !== "object") {
            next[acct] = st
            continue
        }
        var watchUntil = Number(st.watchUntil) || 0
        var before = st.before !== undefined && st.before !== null ? String(st.before) : ""
        var claimed = Number(st.claimAt) > 0
        var canClear = !st.busy && (claimed || st.kind === "waiting" || st.kind === "problem" || watchUntil > 0)
        if (canClear) {
            var nowBal = bridgeNetNativeFor(bridgeNet, acct, wallet)
            var rose = false
            var diff = "0"
            if (/^[0-9]+$/.test(nowBal)) {
                if (/^[0-9]+$/.test(before)) {
                    diff = subDigitsOrZero(nowBal, before)
                    rose = someAmount(diff)
                } else if (before === "" && someAmount(nowBal)) {
                    diff = nowBal
                    rose = true
                }
            }
            if (rose) {
                // "Got X LEZ" is said already; now it shows in the balance, and the claim is over.
                next[acct] = st.kind === "done" ? Object.assign({}, st, { before: "", claimAt: 0, watchUntil: 0 }) : { busy: false, line: "Arrived: +" + grouped(diff) + " LEZ.", kind: "done", before: "", watchUntil: 0 }
                changed = true
                arrived = true
                continue
            }
            if (watchUntil > 0 && now > 0 && now >= watchUntil) {
                next[acct] = Object.assign({}, st, st.kind === "done" ? { watchUntil: 0 } : { line: FAUCET_LATE_LINE, kind: "waiting", watchUntil: 0 })
                changed = true
                continue
            }
        }
        next[acct] = st
    }
    return { state: changed ? next : cur, changed: changed, arrived: arrived }
}

/// True while any account in `faucetState` is polling for a timed-out faucet grant to arrive.
export function faucetAnyWatching(faucetState) {
    if (!faucetState || typeof faucetState !== "object")
        return false
    var keys = Object.keys(faucetState)
    for (var i = 0; i < keys.length; i++) {
        var st = faucetState[keys[i]]
        if (st && Number(st.watchUntil) > 0)
            return true
    }
    return false
}

/// True if `bridgeNet.read.accounts` shows at least one of `ownAccounts` holding native LEZ > 0.
export function bridgeNetHasFunded(bridgeNet, ownAccounts) {
    var accts = bridgeNet && bridgeNet.read && Array.isArray(bridgeNet.read.accounts) ? bridgeNet.read.accounts : []
    var own = Array.isArray(ownAccounts) ? ownAccounts.map(function(a) { return String(a || "").replace(/^Public\//, "") }) : null
    for (var i = 0; i < accts.length; i++) {
        var a = accts[i]
        if (!a || a.found !== true || a.watched === true)
            continue
        var id = String(a.account || "").replace(/^Public\//, "")
        if (own !== null && own.length > 0 && own.indexOf(id) < 0)
            continue
        if (someAmount(a.native))
            return true
    }
    return false
}

/// True when `notice` is a token set-up / new-account waiting notice that should clear once set-up lands.
export function isTokenSetupWaitNotice(text) {
    var s = String(text || "")
    return /^Sent; waiting for its block\b/.test(s)
        || (/^Sending [0-9,]+ LEZ to your new account for /.test(s) && /then it is set up\.$/.test(s))
}

/// Built-in metadata for the one-time download of RISC Zero's prover, shared by Logos apps in
/// `~/.config/logos-prover` (Names 0.24.4; mirrors `basecamp-module/rust-lib/src/prover_tool.json`,
/// verified against it in `logic.test.mjs`).
export const PROVER_TOOL = {
    lez_version: "0.4.1",
    r0vm_version: "3.1.0",
    url: "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-aarch64-apple-darwin.tgz",
    sha256: "3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990",
    approx_mb: 52,
    verify_line: "Checked against the fingerprint built into this app before it is used."
}

export const PROVER_SETUP_LEAD = "One-time setup: download RISC Zero's prover (about 52 MB, shared with other Logos apps) so Names can preview what calls move and prove private transactions on this computer."

/// True only when a platform prover entry has a real HTTPS URL and a 64-hex SHA-256 (not build
/// placeholders like `@PROVER_URL_linux-x86_64@`).
export function proverEntryHasSource(entry) {
    if (!entry || typeof entry !== "object")
        return false
    var url = typeof entry.url === "string" ? entry.url.trim() : ""
    var sha = typeof entry.sha256 === "string" ? entry.sha256.trim() : ""
    return /^https:\/\//.test(url) && url.indexOf("@") < 0 && /^[0-9a-f]{64}$/i.test(sha)
}

/// Built-in prover metadata per Qt.platform.os ("osx", "linux", ...). Mirrors
/// `basecamp-module/rust-lib/src/prover_tool.json`: each OS shows only its own URL and SHA-256
/// (0.24.2); since 0.24.4 Linux has RISC Zero's Linux archive.
export const PROVER_TOOL_PLATFORMS = {
    osx: {
        url: PROVER_TOOL.url,
        sha256: PROVER_TOOL.sha256,
        approx_mb: PROVER_TOOL.approx_mb
    },
    linux: {
        url: "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz",
        sha256: "415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871",
        approx_mb: 54
    }
}

/// Proving tool metadata for the current OS (`Qt.platform.os`). `hasSource` is true only when
/// that platform has a real release URL and SHA-256 to show on From / SHA-256 lines.
export function proverToolForPlatform(os, platforms) {
    var key = String(os || "").trim().toLowerCase()
    if (key === "macos" || key === "macos-arm64" || key === "darwin")
        key = "osx"
    else if (key === "linux-x86_64")
        key = "linux"
    var table = platforms && typeof platforms === "object" ? platforms : PROVER_TOOL_PLATFORMS
    var entry = table[key] || null
    var hasSource = proverEntryHasSource(entry)
    var mb = entry && Number(entry.approx_mb) > 0 ? Number(entry.approx_mb) : 80
    return {
        os: key,
        hasSource: hasSource,
        url: hasSource ? String(entry.url).trim() : "",
        sha256: hasSource ? String(entry.sha256).trim() : "",
        approx_mb: mb,
        verify_line: PROVER_TOOL.verify_line
    }
}

export function proverSetupLead(os, platforms) {
    var info = proverToolForPlatform(os, platforms)
    return "One-time setup: download RISC Zero's prover (about " + info.approx_mb + " MB, shared with other Logos apps) so Names can preview what calls move and prove private transactions on this computer."
}

/// True on LEZ 0.4 when the wallet is set up and the active names tool cannot yet prove or
/// produce the token-movement report, so the proving tool setup step should be offered up front.
export function proverSetupNeeded(namesNet, hasCliWallet, toolNow, cliPath) {
    if (String(namesNet || "") !== "0.4" || hasCliWallet !== true || !cliPath)
        return false
    if (!toolNow || typeof toolNow !== "object")
        return false
    return toolNow.bare === true || toolNow.prove !== true || toolNow.token_report !== true
}

/// Short form of a token definition address: first 6 … last 4 (e.g. `A8gixP…bVzm`).
export function tokenAddressShort(definition) {
    var id = String(definition || "").trim()
    if (id === "")
        return ""
    return id.length > 12 ? id.substr(0, 6) + "…" + id.substr(id.length - 4) : id
}
