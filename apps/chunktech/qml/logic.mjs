// Pure logic for ChunkTech (qml/Main.qml). Tested under Node (logic.test.mjs).
// No BigInt and no JS reserved words after `.` (Qt's QML engine rejects both).

export const MAX_FILE_BYTES = 8 * 1024 * 1024
export const PIECE_SIZE = 65536
export const FEE_PER_PIECE = 2800000
export const ADDRESS_PREFIX = "lezchunk:"
export const NEEDED_MODULE = "0.19.9"

/// Untrusted text cleaned for one plain line: removes control, bidi, zero-width and markup chars.
export function clean(s) {
    return String(s === undefined || s === null ? "" : s)
        .replace(/\r\n|[\n\r\u000B\u000C\u0085\u2028\u2029]/g, " ")
        .replace(/[\u0000-\u001F\u007F-\u009F\u00AD\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2064\u2066-\u206F\uFEFF\uFFF9-\uFFFB<>&]|\uDB40[\uDC00-\uDC7F]/g, "")
        .trim()
}

/// Formats decimal digits with thousands commas (`44800000` -> `"44,800,000"`).
export function grouped(digits) {
    var text = String(digits === null || digits === undefined ? "" : digits)
    return /^\d+$/.test(text) ? text.replace(/\B(?=(\d{3})+(?!\d))/g, ",") : text
}

/// Human-readable byte count (`"512 B"`, `"142 KiB"`, `"1.25 MiB"`).
export function formatBytes(bytes) {
    var n = Number(bytes)
    if (!isFinite(n) || n < 0)
        return "0 B"
    if (n < 1024)
        return Math.round(n) + " B"
    if (n < 1024 * 1024)
        return (n / 1024 < 10 ? (n / 1024).toFixed(1) : Math.round(n / 1024)) + " KiB"
    return (n / (1024 * 1024)).toFixed(n < 10 * 1024 * 1024 ? 2 : 1) + " MiB"
}

/// Estimates piece count and approximate LEZ fee for a file of `bytes` bytes.
export function estimateForSize(bytes) {
    var n = Number(bytes)
    if (!isFinite(n) || n <= 0)
        return { pieces: 0, fee: "0", feeNote: "" }
    var pieces = Math.ceil(n / PIECE_SIZE)
    var fee = String(pieces * FEE_PER_PIECE)
    return { pieces: pieces, fee: fee, feeNote: "about " + grouped(fee) + " LEZ" }
}

/// Decodes a `file://` URL from a QML FileDialog into a local path; plain paths pass through.
export function dialogPath(url) {
    var text = String(url === null || url === undefined ? "" : url).trim()
    if (text.indexOf("file://localhost/") === 0)
        text = text.substr(16)
    else if (text.indexOf("file://") === 0)
        text = text.substr(7)
    try { return decodeURIComponent(text) } catch (e) { return text }
}

/// Extracts the base filename from a path or `file://` URL.
export function fileNameOf(path) {
    var p = dialogPath(path).replace(/\/+$/, "")
    var slash = p.lastIndexOf("/")
    return slash >= 0 ? p.substr(slash + 1) : p
}

/// Validates a local file path entered by the user; returns "" when acceptable.
export function filePathProblem(path) {
    var p = dialogPath(path)
    if (p === "")
        return "Choose a file to store on LEZ."
    if (p.charAt(0) !== "/")
        return "Give the file's full path (starting with /), or press Choose a file."
    return ""
}

/// Parses and normalizes a `lezchunk:<64 hex>`, `0x<64 hex>`, or bare 64-hex address.
/// Returns `{ ok, address, hex, error }`.
export function parseChunkAddress(raw) {
    var text = String(raw === null || raw === undefined ? "" : raw).trim()
    if (text.toLowerCase().indexOf(ADDRESS_PREFIX) === 0)
        text = text.substr(ADDRESS_PREFIX.length)
    if (text.toLowerCase().indexOf("0x") === 0)
        text = text.substr(2)
    if (!/^[0-9a-fA-F]{64}$/.test(text))
        return { ok: false, address: "", hex: "", error: "Enter a file address: lezchunk: followed by 64 hex characters." }
    var hex = text.toLowerCase()
    return { ok: true, address: ADDRESS_PREFIX + hex, hex: hex, error: "" }
}

/// Shortens a `lezchunk:<64 hex>` address for compact lines (`lezchunk:01234567…abcdef`).
export function chunkAddressShort(addr) {
    var parsed = parseChunkAddress(addr)
    if (!parsed.ok)
        return clean(addr)
    return ADDRESS_PREFIX + parsed.hex.substr(0, 8) + "…" + parsed.hex.substr(parsed.hex.length - 6)
}

/// Normalizes a typed LNS name (`"@MyCat.LEZ"`, `"lns://mycat"`, `"mycat"` -> `"mycat"`).
export function normalizeName(typed) {
    var s = String(typed === null || typed === undefined ? "" : typed).trim().toLowerCase()
    if (s.indexOf("lns://") === 0) s = s.substr(6)
    else if (s.indexOf("lns:") === 0) s = s.substr(4)
    if (s.indexOf("@") === 0) s = s.substr(1)
    if (s.length > 4 && s.substr(s.length - 4) === ".lez")
        s = s.substr(0, s.length - 4)
    return s
}

/// Validates a single LNS label (1-32 chars of a-z, 0-9, '-', no leading/trailing '-', no '--').
function labelProblem(label) {
    if (label.length === 0 || label.length > 32)
        return "A name is 1 to 32 characters (a-z, 0-9 or '-')."
    if (!/^[a-z0-9-]+$/.test(label))
        return "Use only lowercase letters (a-z), digits (0-9) or '-'."
    if (label.charAt(0) === "-" || label.charAt(label.length - 1) === "-")
        return "A name can't start or end with '-'."
    if (label.indexOf("--") >= 0)
        return "A name can't contain '--'."
    return ""
}

/// Validates a typed LNS name for pointing at a file; returns "" when valid.
export function nameProblem(typed) {
    var s = normalizeName(typed)
    if (s === "")
        return "Enter a name, such as mycat."
    if (s.indexOf(".") >= 0) {
        var dot = s.indexOf(".")
        var sub = s.substr(0, dot)
        var parent = s.substr(dot + 1)
        if (parent.indexOf(".") >= 0)
            return "Subnames may only have one level (label.parent)."
        return labelProblem(sub) || labelProblem(parent)
    }
    var p = labelProblem(s)
    if (p !== "")
        return p
    if (s.length <= 2)
        return "1- and 2-character names are reserved; choose at least 3 characters."
    return ""
}

/// The `lns://<name>` URL for opening the file in the LNS Browser.
export function lnsUrl(typed) {
    var name = normalizeName(typed)
    return name === "" ? "" : "lns://" + name
}

/// The completion sentence shown once `point_name` succeeds.
export function doneNameLine(typed) {
    var name = normalizeName(typed)
    return name === "" ? "Done." : "Done: lns://" + name + " shows your file in the LNS Browser"
}

/// Parses a raw reply from `logos.callModuleAsync("names", ...)`.
/// Returns `{ kind: "ok" | "error" | "busy" | "missing", value, error }`.
export function replyKind(reply) {
    if (reply === undefined || reply === null || String(reply) === "")
        return { kind: "busy", value: null, error: "Names Wallet is busy and didn't answer in time." }
    var parsed = reply
    for (var depth = 0; depth < 2 && typeof parsed === "string"; depth++) {
        try { parsed = JSON.parse(parsed) } catch (e) { break }
    }
    if (parsed && typeof parsed === "object" && parsed.busy === true)
        return { kind: "busy", value: null, error: clean(parsed.error || "Names Wallet is busy; try again in a moment.") }
    if (parsed && typeof parsed === "object" && parsed.success !== undefined) {
        return parsed.success
            ? { kind: "ok", value: parsed.value, error: "" }
            : { kind: "error", value: null, error: clean(parsed.error || "Something went wrong.") }
    }
    var text = typeof reply === "string" ? reply : JSON.stringify(parsed)
    if (/module not connected|module not reachable|no such (module|method)|unknown (module|method)|method not found|module not found|not loaded|is not installed/i.test(text))
        return { kind: "missing", value: null, error: "Install Names " + NEEDED_MODULE + " or later to use ChunkTech." }
    return { kind: "busy", value: null, error: clean(text || "Names Wallet didn't answer in time.") }
}

/// Checks `get_config`'s value for `store_file` and `point_name` support and LEZ 0.4 network.
/// Returns `{ ready, outdated, on04, host, lezChunk, warning }`.
export function walletCapabilities(config) {
    if (!config || typeof config !== "object")
        return { ready: false, outdated: false, on04: false, host: "", lezChunk: "", warning: "" }
    var features = Array.isArray(config.features) ? config.features : []
    var hasChunk = features.indexOf("store_file") >= 0 && features.indexOf("point_name") >= 0
    var netObj = config.names_network && typeof config.names_network === "object" ? config.names_network : null
    var netId = netObj ? String(netObj.id || "") : ""
    var on04 = netId === "lez-0.4"
    var seq = String(config.sequencer || "")
    var host = hostOf(seq)
    var lezChunk = config.lez_chunk ? clean(config.lez_chunk) : ""
    var warning = ""
    if (!hasChunk)
        warning = "ChunkTech needs Names " + NEEDED_MODULE + " or later (this build is " + clean(config.module_version || "older") + ")."
    else if (!on04)
        warning = "Names Wallet is on LEZ 0.3 right now. Switch to the LEZ testnet (LEZ 0.4) in Names Wallet → Settings → Network."
    return { ready: hasChunk && on04, outdated: !hasChunk, on04: on04, host: host, lezChunk: lezChunk, warning: warning }
}

/// Extracts `host` from a sequencer URL for the `Runs on` line.
export function hostOf(url) {
    var m = /^https?:\/\/([^\/?#]+)/i.exec(String(url || "").trim())
    return m ? m[1] : ""
}

/// Human-readable status line for a `store_file` request (`request_status` value).
export function storeProgressLine(status) {
    if (!status || typeof status !== "object")
        return ""
    var state = String(status.state || "")
    if (state === "pending") {
        var pieces = Number(status.pieces || 0)
        var fee = clean(status.fee_note || "")
        var detail = pieces > 0 ? " (" + pieces + (pieces === 1 ? " piece" : " pieces") + (fee !== "" ? ", " + fee : "") + ")" : ""
        return "Approve in Names Wallet to store " + clean(status.filename || "your file") + detail + "."
    }
    if (state === "running") {
        var progress = clean(status.progress || "")
        if (progress !== "")
            return progress
        var total = Number(status.total || status.pieces || 0)
        var piece = Number(status.piece || 0)
        if (piece > 0 && total > 0)
            return "Piece " + piece + " of " + total + " stored…"
        if (total > 0)
            return "Storing piece 1 of " + total + "…"
        return "Storing on LEZ…"
    }
    if (state === "done")
        return "Stored on LEZ."
    if (state === "rejected")
        return "Rejected in Names Wallet. Nothing was stored."
    if (state === "cancelled")
        return "Cancelled. Nothing was stored."
    if (state === "expired")
        return "The request expired before it was approved. Try again."
    if (state === "failed")
        return clean(status.error || "Storing the file didn't finish.")
    return ""
}

/// Human-readable status line for a `point_name` request (`request_status` value).
export function pointProgressLine(status) {
    if (!status || typeof status !== "object")
        return ""
    var state = String(status.state || "")
    var display = clean(status.display || (status.name ? status.name + ".lez" : "your name"))
    if (state === "pending") {
        var two = status.action === "register_and_set"
        return two
            ? "Approve in Names Wallet to register " + display + " (1 year) and point it at this file."
            : "Approve in Names Wallet to point " + display + " at this file."
    }
    if (state === "running") {
        var progress = clean(status.progress || "")
        if (progress !== "")
            return progress
        var step = Number(status.step || 1)
        var total = Number(status.steps_total || 1)
        if (total >= 2 && step === 1)
            return "Step 1 of 2: Registering " + display + " (commit + ~5 min wait + reveal)…"
        if (total >= 2 && step >= 2)
            return "Step 2 of 2: Pointing " + display + " at your file…"
        return "Pointing " + display + " at your file…"
    }
    if (state === "done")
        return doneNameLine(status.name || display)
    if (state === "rejected")
        return "Rejected in Names Wallet. Nothing was changed."
    if (state === "cancelled")
        return "Cancelled. Nothing was changed."
    if (state === "expired")
        return "The request expired before it was approved. Try again."
    if (state === "failed")
        return clean(status.error || "Pointing the name didn't finish.")
    return ""
}
