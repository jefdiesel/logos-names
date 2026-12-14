// Pure logic for ChunkTech (qml/Main.qml). Tested under Node (logic.test.mjs).
// No BigInt and no JS reserved words after `.` (Qt's QML engine rejects both).

export const MAX_FILE_BYTES = 128 * 1024 * 1024
export const MAX_FOLDER_FILES = 64
export const MAX_FOLDER_BYTES = 128 * 1024 * 1024
export const MAX_FOLDER_DEPTH = 32
export const PIECE_SIZE = 65536
export const FEE_PER_PIECE = 2800000
export const ADDRESS_PREFIX = "lezchunk:"
export const LINKS_CONTENT_TYPE = "text/vnd.logos.lns-links"
export const NEEDED_MODULE = "0.23.0"
export const DEFAULT_CHUNK_PROGRAM = "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb"
export const LEZ_CHUNK_CODEC = 0x300c01

var B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
// CIDv1 (0x01) + uvarint(0x300c01) (0x81,0x98,0xc0,0x01) + sha2-256 multihash (0x12, 0x20)
var CID_PREFIX = [0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20]

function b58Encode(bytes) {
    var zeros = 0
    while (zeros < bytes.length && bytes[zeros] === 0) zeros++
    var digits = []
    for (var i = 0; i < bytes.length; i++) {
        var carry = bytes[i] & 0xff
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
    for (var z = 0; z < zeros; z++) out += "1"
    for (var k = digits.length - 1; k >= 0; k--) out += B58_ALPHABET.charAt(digits[k])
    return out
}

function b58Decode(str) {
    if (typeof str !== "string" || str.length === 0)
        return null
    var zeros = 0
    while (zeros < str.length && str.charAt(zeros) === "1") zeros++
    var bytes = []
    for (var i = 0; i < str.length; i++) {
        var val = B58_ALPHABET.indexOf(str.charAt(i))
        if (val < 0)
            return null
        var carry = val
        for (var j = 0; j < bytes.length; j++) {
            carry += bytes[j] * 58
            bytes[j] = carry & 0xff
            carry = Math.floor(carry / 256)
        }
        while (carry > 0) {
            bytes.push(carry & 0xff)
            carry = Math.floor(carry / 256)
        }
    }
    var out = []
    for (var z = 0; z < zeros; z++) out.push(0)
    for (var k = bytes.length - 1; k >= 0; k--) out.push(bytes[k])
    return out
}

function hexToBytes32(hex) {
    var s = String(hex === null || hex === undefined ? "" : hex).trim()
    if (s.toLowerCase().indexOf("0x") === 0)
        s = s.substr(2)
    if (!/^[0-9a-fA-F]{64}$/.test(s))
        return null
    var out = new Array(32)
    for (var i = 0; i < 32; i++)
        out[i] = parseInt(s.substr(i * 2, 2), 16)
    return out
}

function bytesToHex(bytes, start) {
    var hexChars = "0123456789abcdef"
    var out = ""
    for (var i = start; i < bytes.length; i++) {
        var b = bytes[i] & 0xff
        out += hexChars.charAt((b >>> 4) & 0x0f) + hexChars.charAt(b & 0x0f)
    }
    return out
}

/// Encodes a 64-char hex manifest transaction hash as a `lez-chunk` CID (`z…`).
/// Returns `""` if `hex` is not 32 bytes of hex.
export function lezChunkCidFromHash(hex) {
    var hashBytes = hexToBytes32(hex)
    if (!hashBytes)
        return ""
    var raw = CID_PREFIX.concat(hashBytes)
    return "z" + b58Encode(raw)
}

/// Extracts the 64-char lowercase hex manifest transaction hash from a `lez-chunk` CID,
/// or returns `null` for any other string or CID.
export function lezChunkHashFromCid(cid) {
    if (typeof cid !== "string")
        return null
    var trimmed = cid.trim()
    if (trimmed.indexOf("z") !== 0 || trimmed.length > 80)
        return null
    var raw = b58Decode(trimmed.substr(1))
    if (!raw || raw.length !== CID_PREFIX.length + 32)
        return null
    for (var i = 0; i < CID_PREFIX.length; i++) {
        if (raw[i] !== CID_PREFIX[i])
            return null
    }
    return bytesToHex(raw, CID_PREFIX.length)
}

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

/// Formats seconds as `m:ss` (e.g. `40` -> `"0:40"`, `125` -> `"2:05"`).
export function formatDuration(seconds) {
    var s = Math.max(0, Math.floor(Number(seconds) || 0))
    var mins = Math.floor(s / 60)
    var rem = s % 60
    return mins + ":" + (rem < 10 ? "0" + rem : String(rem))
}

/// Pieces that land in one block: up to 15 are sent at once (about one block of data).
export const PIECES_PER_BLOCK = 15

/// Blocks a file of `pieces` takes: its pieces 15 to a block, then one for the manifest.
export function estimateBlocks(pieces) {
    var n = Math.max(0, Math.floor(Number(pieces) || 0))
    return Math.ceil(n / PIECES_PER_BLOCK) + 1
}

/// Sheet summary for piece count and rough duration (about 60 s a block):
/// `"N pieces, about M min"` (or `"1 piece, about 2 min"`).
export function sheetPiecesNote(pieces) {
    var n = Math.max(0, Math.floor(Number(pieces) || 0))
    var mins = Math.max(1, estimateBlocks(n))
    return n + (n === 1 ? " piece" : " pieces") + ", about " + mins + " min"
}

/// Estimated remaining seconds: blocks left (15 pieces a block, then the manifest) × seconds per
/// block (60 s before the first piece lands, then as measured). Not 60 s per piece: the pieces in
/// flight land together.
export function estimateRemainingSeconds(inBlock, total, elapsedSec) {
    var rem = Math.max(0, Math.floor(Number(total) || 0) - Math.floor(Number(inBlock) || 0))
    if (rem === 0)
        return 0
    var done = Math.max(0, Math.floor(Number(inBlock) || 0))
    var elapsed = Math.max(0, Math.floor(Number(elapsedSec) || 0))
    var blocksLeft = estimateBlocks(rem)
    if (done === 0)
        return Math.max(30, blocksLeft * 60 - elapsed)
    var perBlock = Math.max(1, Math.floor(elapsed / Math.ceil(done / PIECES_PER_BLOCK)))
    return blocksLeft * perBlock
}

/// Estimates piece count, duration note, and an upper bound on the LEZ fee for a file of `bytes`
/// bytes stored uncompressed (`FEE_PER_PIECE` was measured with the version 1 lez-chunk program;
/// the version 2 program and compression cost less). The real estimate is the module's reply
/// (`fee_note`, `time_note`, `stored_size`): see `storeProgressLine` and `compressNote`.
export function estimateForSize(bytes) {
    var n = Number(bytes)
    if (!isFinite(n) || n <= 0)
        return { pieces: 0, fee: "0", feeNote: "", timeNote: "" }
    var pieces = Math.ceil(n / PIECE_SIZE)
    var fee = String(pieces * FEE_PER_PIECE)
    return { pieces: pieces, fee: fee, feeNote: "up to about " + grouped(fee) + " LEZ", timeNote: sheetPiecesNote(pieces) }
}

/// `"compressed: 731 KiB → 85 KiB"` when Names Wallet will store `req` compressed (its reply
/// has `compressed`, `size` and `stored_size`, or `compress_note`); `""` otherwise, and from a
/// Names module that doesn't compress.
export function compressNote(req) {
    if (!req || typeof req !== "object" || req.compressed !== true)
        return ""
    var size = Number(req.size || 0)
    var stored = Number(req.stored_size || 0)
    if (size > 0 && stored > 0)
        return "compressed: " + formatBytes(size) + " → " + formatBytes(stored)
    return clean(req.compress_note || "")
}

/// The stored file's line: `"site.tar (731 KiB, 2 pieces, compressed to 85 KiB)"`.
export function fileSummaryLine(name, size, pieces, req) {
    var n = Math.max(0, Math.floor(Number(size || 0)))
    var pcs = Math.max(0, Math.floor(Number(pieces || 0)))
    if (n <= 0)
        return clean(name)
    var stored = req && req.compressed === true ? Number(req.stored_size || 0) : 0
    return clean(name) + " (" + formatBytes(n) + ", " + pcs + (pcs === 1 ? " piece" : " pieces")
        + (stored > 0 ? ", compressed to " + formatBytes(stored) : "") + ")"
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

/// Validates a local folder path entered by the user; returns "" when acceptable.
export function folderPathProblem(path) {
    var p = dialogPath(path)
    if (p === "")
        return "Choose a folder to publish on LEZ."
    if (p.charAt(0) !== "/")
        return "Give the folder's full path (starting with /), or press Choose a folder."
    return ""
}

/// Summarizes a `store_folder` request's plan: files, total size, and total pieces.
export function folderPlanLine(req) {
    if (!req || typeof req !== "object")
        return ""
    var files = Math.max(0, Math.floor(Number(req.file_count || 0)))
    var size = Math.max(0, Number(req.size || 0))
    var pieces = Math.max(0, Math.floor(Number(req.total || req.pieces || 0)))
    if (files === 0 && pieces === 0)
        return ""
    var parts = []
    if (files > 0)
        parts.push(files + (files === 1 ? " file" : " files"))
    if (size > 0)
        parts.push(formatBytes(size))
    if (pieces > 0)
        parts.push(pieces + (pieces === 1 ? " piece" : " pieces"))
    return parts.join(" · ")
}

/// Estimated duration string for a `store_folder` request (`"about M min"`).
export function folderTimeLine(req) {
    if (!req || typeof req !== "object")
        return ""
    var mins = Math.max(0, Math.floor(Number(req.estimated_minutes || 0)))
    if (mins > 0)
        return "about " + mins + " min"
    return clean(req.time_note || "")
}

/// Compact summary line for a stored folder in the Stored CID card.
export function folderSummaryLine(name, fileCount, size, pieces) {
    var label = clean(name || "")
    var details = []
    var files = Math.max(0, Math.floor(Number(fileCount || 0)))
    var bytes = Math.max(0, Number(size || 0))
    var pcs = Math.max(0, Math.floor(Number(pieces || 0)))
    if (files > 0)
        details.push(files + (files === 1 ? " file" : " files"))
    if (bytes > 0)
        details.push(formatBytes(bytes))
    if (pcs > 0)
        details.push(pcs + (pcs === 1 ? " piece" : " pieces"))
    if (details.length === 0)
        return label
    return label !== "" ? label + " (" + details.join(", ") + ")" : details.join(", ")
}

/// Parses and normalizes a `lez-chunk` CID (`z…`), `lezchunk:<64 hex>`, `0x<64 hex>`, or bare 64-hex.
/// Returns `{ ok, cid, address, hex, error }`, with canonical `cid` (also in `address`).
export function parseChunkAddress(raw) {
    var text = String(raw === null || raw === undefined ? "" : raw).trim()
    if (text.indexOf("z") === 0) {
        var decodedHex = lezChunkHashFromCid(text)
        if (!decodedHex)
            return { ok: false, cid: "", address: "", hex: "", error: "Enter a file CID (z…), lezchunk:<64 hex>, or 64 hex characters." }
        var canonical = lezChunkCidFromHash(decodedHex)
        return { ok: true, cid: canonical, address: canonical, hex: decodedHex, error: "" }
    }
    if (text.toLowerCase().indexOf(ADDRESS_PREFIX) === 0)
        text = text.substr(ADDRESS_PREFIX.length)
    if (text.toLowerCase().indexOf("0x") === 0)
        text = text.substr(2)
    if (!/^[0-9a-fA-F]{64}$/.test(text))
        return { ok: false, cid: "", address: "", hex: "", error: "Enter a file CID (z…), lezchunk:<64 hex>, or 64 hex characters." }
    var hex = text.toLowerCase()
    var cid = lezChunkCidFromHash(hex)
    return { ok: true, cid: cid, address: cid, hex: hex, error: "" }
}

/// Shortens a file CID for compact lines (`zz3MgqSM51…VEAxNp`).
export function chunkAddressShort(addr) {
    var parsed = parseChunkAddress(addr)
    if (!parsed.ok)
        return clean(addr)
    var cid = parsed.cid
    if (cid.length <= 20)
        return cid
    return cid.substr(0, 10) + "…" + cid.substr(cid.length - 6)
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
export function doneNameLine(typed, isFolder) {
    var name = normalizeName(typed)
    if (name === "")
        return "Done."
    return isFolder
        ? "Done: lns://" + name + " opens your site in the LNS Browser"
        : "Done: lns://" + name + " shows your file in the LNS Browser"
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
    // Basecamp gave up on the call: `{"error":"timeout","method":…,"module":…}`. Names Wallet not
    // installed (or installed but not loaded yet) ends the same way in Basecamp 0.4.1.
    if (parsed && typeof parsed === "object" && parsed.error === "timeout")
        return { kind: "timeout", value: null, error: parsed.module && parsed.module !== "names" ? parsed.module + " didn't answer in time." : "Names Wallet didn't answer." }
    var text = typeof reply === "string" ? reply : JSON.stringify(parsed)
    if (/module not connected|module not reachable|no such (module|method)|unknown (module|method)|method not found|module not found|not loaded|is not installed/i.test(text))
        return { kind: "missing", value: null, error: "Install Names " + NEEDED_MODULE + " or later to use ChunkTech." }
    return { kind: "busy", value: null, error: clean(text || "Names Wallet didn't answer in time.") }
}

/// Names Wallet's download page: the signed module and app files, with install steps.
export const NAMES_PAGE = "https://nameswallet.app/basecamp/#download"
/// The Names package repository. App Manager lists Names Wallet only after it is added.
export const NAMES_REPO = "https://logos-names.wrapit.workers.dev/basecamp/logos-repo.json"

/// The notice when Names Wallet can't be reached at start. `kind` is replyKind's: "missing" when
/// Basecamp says the module isn't there, "timeout" when it never answered (not installed, or
/// installed but not loaded yet).
export function namesNeededLine(kind) {
    if (kind === "missing")
        return "ChunkTech needs Names Wallet " + NEEDED_MODULE + " or later: it signs every step. Install Names Wallet, then press Try again."
    return "ChunkTech needs Names Wallet to sign every step, and it didn't answer. If Names Wallet isn't installed, install it. If it is, open it once, then press Try again."
}

/// How to install Names Wallet from App Manager: it isn't in the Logos list until our repository is added.
export const APP_MANAGER_LINE = "In App Manager, press Manage Repositories and add the Names package repository (Copy repository address, below). Then find Names Wallet, install it, and press Try again here."

/// Basecamp's answer to `apps.install`: "ok", "cancelled", "not_declared", "unavailable" or "other".
export function intentAnswer(res) {
    if (res && res.ok === true)
        return "ok"
    var error = res && typeof res === "object" ? String(res.error || "") : ""
    if (error === "cancelled" || error === "not_declared" || error === "unavailable")
        return error
    return "other"
}

/// The line after `apps.install` answers, or "" to keep the App Manager steps on screen. Basecamp 0.4.1
/// opens App Manager but has no handler there, so the request ends in a timeout ("other") even when it worked.
export function installAnswerLine(answer) {
    if (answer === "cancelled")
        return "Cancelled. Press Get Names Wallet to download it instead."
    if (answer === "not_declared")
        return "Basecamp reads ChunkTech's permission to open App Manager at its next start. Until then, press Get Names Wallet."
    if (answer === "unavailable")
        return "App Manager isn't available here. Press Get Names Wallet to download it."
    return ""
}

/// Checks Names Wallet's `capabilities()` (and `get_config()`) for generic `calls` and `set_text`
/// support and LEZ 0.4 network. ChunkTech never requires chunk-specific wallet methods.
/// Returns `{ ready, outdated, on04, host, lezChunk, warning }`.
export function walletCapabilities(config, caps) {
    if (!config || typeof config !== "object")
        return { ready: false, outdated: false, on04: false, host: "", lezChunk: DEFAULT_CHUNK_PROGRAM, warning: "" }
    var kinds = caps && Array.isArray(caps.kinds) ? caps.kinds : []
    var features = Array.isArray(config.features) ? config.features : []
    var hasCalls = kinds.indexOf("calls") >= 0 || features.indexOf("calls") >= 0
    var hasSetText = kinds.indexOf("set_text") >= 0 || features.indexOf("set_text") >= 0
    var supported = hasCalls && hasSetText
    var netObj = config.names_network && typeof config.names_network === "object" ? config.names_network : null
    var netId = netObj ? String(netObj.id || "") : ""
    var on04 = netId === "lez-0.4"
    var seq = String(config.sequencer || "")
    var host = hostOf(seq)
    var lezChunk = config.lez_chunk ? clean(config.lez_chunk) : DEFAULT_CHUNK_PROGRAM
    var warning = ""
    if (!supported)
        warning = "ChunkTech needs a wallet supporting API v1 `calls` and `set_text` (Names " + NEEDED_MODULE + " or later; this build is " + clean(config.module_version || "older") + ")."
    else if (!on04)
        warning = "Names Wallet is on LEZ 0.3 right now. Switch to the LEZ testnet (LEZ 0.4) in Names Wallet → Settings → Network."
    return { ready: supported && on04, outdated: !supported, on04: on04, host: host, lezChunk: lezChunk, warning: warning }
}

/// Extracts `host` from a sequencer URL for the `Runs on` line.
export function hostOf(url) {
    var m = /^https?:\/\/([^\/?#]+)/i.exec(String(url || "").trim())
    return m ? m[1] : ""
}

/// Human-readable status line for a `store_file` or `store_folder` request (`request_status` value).
/// Shows pieces in flight & in blocks (or per-file + overall folder progress) with live elapsed time.
export function storeProgressLine(status, nowMs) {
    if (!status || typeof status !== "object")
        return ""
    var isFolder = String(status.kind || "") === "store_folder"
    var state = String(status.state || "")
    var total = Math.max(0, Math.floor(Number(status.total || status.pieces || 0)))
    var sent = Math.max(0, Math.floor(Number(status.sent || 0)))
    var inBlock = Math.max(0, Math.floor(Number(status.in_block !== undefined ? status.in_block : (status.piece || 0))))
    var phase = String(status.phase || "")
    var started = Number(status.started || status.decided || 0)
    var finished = Number(status.finished || 0)
    var clock = nowMs !== undefined ? Number(nowMs) : Date.now()
    var elapsedSec = started > 0
        ? Math.max(0, Math.floor(((state === "done" && finished > 0 ? finished : clock) - started) / 1000))
        : 0
    var soFar = formatDuration(elapsedSec)

    if (isFolder) {
        var folderName = clean(status.folder_name || status.filename || "your folder")
        var fileCount = Math.max(0, Math.floor(Number(status.file_count || 0)))
        if (state === "pending") {
            var folderTime = clean(status.time_note || "")
            var folderFee = clean(status.fee_note || "")
            var folderDetail = folderTime !== ""
                ? " (" + folderTime + (folderFee !== "" ? ", " + folderFee : "") + ")"
                : (folderFee !== "" ? " (" + folderFee + ")" : "")
            return "Approve in Names Wallet to publish " + folderName + folderDetail + "."
        }
        if (state === "running") {
            var folderProgress = clean(status.progress || "")
            if (folderProgress !== "")
                return folderProgress
            return "Publishing " + folderName + " · " + soFar + " so far"
        }
        if (state === "done") {
            var folderDone = clean(status.progress || "")
            if (folderDone.indexOf("Stored ") === 0)
                return folderDone
            if (fileCount > 0 && total > 0)
                return "Stored " + fileCount + (fileCount === 1 ? " file" : " files") + " in " + total + (total === 1 ? " piece" : " pieces") + " · " + soFar
            return "Published on LEZ."
        }
        if (state === "rejected")
            return "Rejected in Names Wallet. Nothing was stored."
        if (state === "cancelled")
            return "Cancelled. Nothing was stored."
        if (state === "expired")
            return "The request expired before it was approved. Try again."
        if (state === "failed")
            return clean(status.error || "Storing the folder didn't finish.")
        return ""
    }

    if (state === "pending") {
        var piecesNote = clean(status.time_note || "") || (total > 0 ? sheetPiecesNote(total) : "")
        var fee = clean(status.fee_note || "")
        var squeezed = compressNote(status)
        var parts = []
        if (piecesNote !== "")
            parts.push(piecesNote)
        if (fee !== "" && piecesNote !== "")
            parts.push(fee)
        if (squeezed !== "")
            parts.push(squeezed)
        var detail = parts.length > 0 ? " (" + parts.join(", ") + ")" : ""
        return "Approve in Names Wallet to store " + clean(status.filename || "your file") + detail + "."
    }
    if (state === "running") {
        if (phase === "manifest") {
            if (total > 0)
                return total + " of " + total + " sent · " + total + " in a block · writing manifest · " + soFar + " so far"
            return "Writing manifest · " + soFar + " so far"
        }
        if (total > 0) {
            var leftSec = estimateRemainingSeconds(inBlock, total, elapsedSec)
            if (sent > 0) {
                if (inBlock < total && leftSec > 0)
                    return sent + " of " + total + " sent · " + inBlock + " in a block · " + soFar + " so far · about " + formatDuration(leftSec) + " left"
                return sent + " of " + total + " sent · " + inBlock + " in a block · " + soFar + " so far"
            }
            if (started > 0 || inBlock > 0) {
                var current = Math.min(inBlock + 1, total)
                if (leftSec > 0)
                    return "Piece " + current + " of " + total + " · " + soFar + " so far · about " + formatDuration(leftSec) + " left"
                return "Piece " + current + " of " + total + " · " + soFar + " so far"
            }
        }
        var progress = clean(status.progress || "")
        if (progress !== "")
            return progress
        return "Storing on LEZ…"
    }
    if (state === "done") {
        var doneProgress = clean(status.progress || "")
        if (doneProgress.indexOf("Stored in ") === 0)
            return doneProgress
        if (total > 0)
            return "Stored in " + total + (total === 1 ? " piece" : " pieces") + " · " + soFar
        return "Stored on LEZ."
    }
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
export function pointProgressLine(status, isFolder) {
    if (!status || typeof status !== "object")
        return ""
    var state = String(status.state || "")
    var display = clean(status.display || (status.name ? status.name + ".lez" : "your name"))
    var noun = isFolder ? "folder" : "file"
    if (state === "pending") {
        var two = status.action === "register_and_set"
        return two
            ? "Approve in Names Wallet to register " + display + " (1 year) and point it at this " + noun + "."
            : "Approve in Names Wallet to point " + display + " at this " + noun + "."
    }
    if (state === "running") {
        var progress = clean(status.progress || "")
        if (progress !== "")
            return progress
        if (String(status.phase || "") === "waiting_upload")
            return "Waiting for " + noun + " upload to finish before pointing " + display + "…"
        var step = Number(status.step || 1)
        var total = Number(status.steps_total || 1)
        if (total >= 2 && step === 1)
            return "Step 1 of 2: Registering " + display + " (commit + ~5 min wait + reveal)…"
        if (total >= 2 && step >= 2)
            return "Step 2 of 2: Pointing " + display + " at your " + noun + "…"
        return "Pointing " + display + " at your " + noun + "…"
    }
    if (state === "done")
        return doneNameLine(status.name || display, !!isFolder)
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

// ── LEZ Wallet path (chunktech_core 0.2.0, lez_core 0.8.0 or later) ─────────────────────────────

/// Basecamp's own LEZ Wallet app, opened by "Open LEZ Wallet".
export const LEZ_WALLET_APP = "lez_wallet_ui"

/// Why ChunkTech's own approval is the only prompt on this path (lez_core has no prompt of its own:
/// logos-execution-zone-module#94).
export const LEZ_WALLET_NOTE = "Names Wallet isn't here, so ChunkTech can pay through Basecamp's own LEZ Wallet. ChunkTech shows you the account and the fee before anything is sent; LEZ Wallet itself doesn't ask again while it is unlocked."

/// Short account id for a picker row: `FZMnBJ…hj2V`.
export function shortAccount(id) {
    var text = clean(id)
    return text.length > 14 ? text.slice(0, 6) + "…" + text.slice(-4) : text
}

/// One picker row: `FZMnBJ…hj2V · 20,000,000 LEZ` (or `balance unknown`).
export function lezAccountLine(account) {
    if (!account || typeof account !== "object")
        return ""
    var bal = account.balance === null || account.balance === undefined ? "" : String(account.balance)
    return shortAccount(account.account) + " · " + (/^\d+$/.test(bal) ? grouped(bal) + " LEZ" : "balance unknown")
}

/// The line under the LEZ Wallet card for a `lez_status` value.
export function lezStatusLine(status) {
    if (!status || typeof status !== "object")
        return "Checking LEZ Wallet…"
    var line = clean(status.line || "")
    if (line !== "")
        return line
    if (status.state === "ready") {
        var n = Array.isArray(status.accounts) ? status.accounts.length : 0
        return "LEZ Wallet is unlocked (" + n + (n === 1 ? " public account" : " public accounts") + "). Choose the account that pays."
    }
    return "LEZ Wallet isn't ready. Open LEZ Wallet and unlock it, then press Try again."
}

/// Whether the LEZ Wallet path can be offered: Names Wallet missing and LEZ Wallet answering.
export function lezUsable(namesMissing, status) {
    return !!namesMissing && !!status && status.state === "ready" && Array.isArray(status.accounts) && status.accounts.length > 0
}

/// The account to preselect: the one kept if still listed, else the richest, else the first.
export function lezPickAccount(accounts, kept) {
    if (!Array.isArray(accounts) || accounts.length === 0)
        return ""
    for (var i = 0; i < accounts.length; i++)
        if (accounts[i] && accounts[i].account === kept)
            return kept
    var best = accounts[0]
    for (var j = 1; j < accounts.length; j++) {
        var a = accounts[j]
        if (a && /^\d+$/.test(String(a.balance)) && (!/^\d+$/.test(String(best.balance)) || decimalLess(String(best.balance), String(a.balance))))
            best = a
    }
    return best ? String(best.account || "") : ""
}

/// Decimal string compare (no big integers in QML): whether a < b.
function decimalLess(a, b) {
    var x = a.replace(/^0+/, ""), y = b.replace(/^0+/, "")
    if (x.length !== y.length)
        return x.length < y.length
    return x < y
}

/// The approval screen's lines for a `lez_quote` value.
export function lezQuoteLines(quote) {
    if (!quote || typeof quote !== "object")
        return []
    var lines = []
    var n = Math.max(0, Math.floor(Number(quote.transactions || 0)))
    lines.push({ key: "Pays", value: clean(quote.account || "") })
    lines.push({ key: "Transactions", value: n + (n === 1 ? " transaction, sent one at a time" : " transactions, sent one at a time") })
    lines.push({ key: "Fee", value: clean(quote.fee_line || "") })
    if (quote.balance_line)
        lines.push({ key: "Balance", value: clean(quote.balance_line) })
    return lines
}

/// A warning for the approval screen when the balance may not cover the fee ("" when it does).
export function lezQuoteWarning(quote) {
    if (!quote || typeof quote !== "object")
        return ""
    if (quote.enough === false)
        return "This account may not have enough test LEZ for the whole upload. Press Get test LEZ first, then check the fee again."
    if (quote.balance === null || quote.balance === undefined)
        return "ChunkTech couldn't read this account's balance. If it is empty, the upload stops at the first transaction."
    return ""
}

/// Banner tone for a LEZ Wallet upload's state.
export function lezTone(state) {
    var s = String(state || "")
    if (s === "done")
        return "good"
    if (s === "failed" || s === "stuck" || s === "stopped")
        return "problem"
    return s === "" ? "plain" : "waiting"
}

/// Whether ChunkTech should keep stepping this upload (sends and polls go on).
export function lezStepping(upload) {
    if (!upload || typeof upload !== "object" || upload.payer !== "lez" || !upload.lez)
        return false
    var s = String(upload.state || "")
    return upload.lez.approved === true && (s === "running" || s === "paused")
}

/// The newest LEZ Wallet upload to pick up again after ChunkTech restarted ("" for none).
export function lezResumable(list) {
    if (!Array.isArray(list))
        return null
    for (var i = list.length - 1; i >= 0; i--) {
        var u = list[i]
        if (u && u.payer === "lez" && u.lez && (lezStepping(u) || u.state === "stuck"))
            return u
    }
    return null
}

/// The faucet's answer as one line (`lez_faucet` value).
export function lezFaucetLine(answer) {
    if (!answer || typeof answer !== "object")
        return ""
    if (answer.code === "pending")
        return clean(answer.reason || "Asking the faucet…")
    if (answer.ok === true) {
        var amount = /^\d+$/.test(String(answer.amount || "")) ? grouped(answer.amount) + " test LEZ" : "Test LEZ"
        return amount + " sent to " + shortAccount(answer.account || "") + ". The balance updates once it is in a block; press Try again to see it."
    }
    return clean(answer.reason || "The faucet didn't send anything.")
}

/// The line on the name step when only LEZ Wallet is here.
export const LEZ_NAME_NEEDS_NAMES = "Pointing an LNS name at your file needs Names Wallet: it registers names and signs their records. Your file's CID works without it; copy it and point a name later in Names Wallet."
