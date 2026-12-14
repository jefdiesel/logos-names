// Unit tests for ChunkTech's logic (qml/logic.mjs) and static QML checks.
// Run with: node names/apps/chunktech/logic.test.mjs

import { readFileSync } from "node:fs";
import {
  MAX_FILE_BYTES,
  PIECE_SIZE,
  FEE_PER_PIECE,
  NEEDED_MODULE,
  LEZ_CHUNK_CODEC,
  lezChunkCidFromHash,
  lezChunkHashFromCid,
  clean,
  grouped,
  formatBytes,
  formatDuration,
  sheetPiecesNote,
  estimateRemainingSeconds,
  estimateForSize,
  compressNote,
  fileSummaryLine,
  dialogPath,
  fileNameOf,
  filePathProblem,
  parseChunkAddress,
  chunkAddressShort,
  normalizeName,
  nameProblem,
  lnsUrl,
  doneNameLine,
  replyKind,
  namesNeededLine,
  intentAnswer,
  installAnswerLine,
  NAMES_PAGE,
  NAMES_REPO,
  APP_MANAGER_LINE,
  walletCapabilities,
  hostOf,
  storeProgressLine,
  pointProgressLine,
  LEZ_WALLET_APP, LEZ_NAME_NEEDS_NAMES, shortAccount, lezAccountLine, lezStatusLine, lezUsable,
  lezPickAccount, lezQuoteLines, lezQuoteWarning, lezTone, lezStepping, lezResumable, lezFaucetLine,
} from "./qml/logic.mjs";

let failures = 0;
const check = (label, got, want) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) failures++;
  console.log((ok ? "ok   " : "FAIL ") + label + (ok ? "" : `\n   got  ${JSON.stringify(got)}\n   want ${JSON.stringify(want)}`));
};

// Constants
check("constants", [MAX_FILE_BYTES, PIECE_SIZE, FEE_PER_PIECE, NEEDED_MODULE, LEZ_CHUNK_CODEC], [
  128 * 1024 * 1024,
  65536,
  2800000,
  "0.23.0",
  0x300c01,
]);

// Formatting & cleaning
check("clean strips control/bidi/markup", clean("cat\u202E<b>.png\n"), "catb.png");
check("grouped", [grouped("44800000"), grouped(512), grouped("")], ["44,800,000", "512", ""]);
check("formatBytes", [formatBytes(0), formatBytes(512), formatBytes(1536), formatBytes(65536), formatBytes(1048576), formatBytes(1572864)], [
  "0 B",
  "512 B",
  "1.5 KiB",
  "64 KiB",
  "1.00 MiB",
  "1.50 MiB",
]);
check("formatDuration & sheetPiecesNote", [
  formatDuration(0),
  formatDuration(40),
  formatDuration(125),
  sheetPiecesNote(1),
  sheetPiecesNote(16),
  estimateRemainingSeconds(0, 3, 15),
  estimateRemainingSeconds(1, 3, 40),
  estimateRemainingSeconds(3, 3, 120),
  estimateRemainingSeconds(0, 8, 13),
], ["0:00", "0:40", "2:05", "1 piece, about 2 min", "16 pieces, about 3 min", 105, 80, 0, 107]);

check("estimateForSize", [estimateForSize(0), estimateForSize(65537), estimateForSize(1048576)], [
  { pieces: 0, fee: "0", feeNote: "", timeNote: "" },
  { pieces: 2, fee: "5600000", feeNote: "up to about 5,600,000 LEZ", timeNote: "2 pieces, about 2 min" },
  { pieces: 16, fee: "44800000", feeNote: "up to about 44,800,000 LEZ", timeNote: "16 pieces, about 3 min" },
]);

// ChunkTech format v2: the module's reply says when the file is stored compressed.
check("compressNote", [
  compressNote({ compressed: true, size: 748544, stored_size: 86832 }),
  compressNote({ compressed: true, compress_note: "compressed: 731.0 KiB → 84.8 KiB" }),
  compressNote({ compressed: false, size: 70000, stored_size: 70000 }),
  compressNote({ size: 70000, pieces: 2 }),
  compressNote(null),
], ["compressed: 731 KiB → 85 KiB", "compressed: 731.0 KiB → 84.8 KiB", "", "", ""]);
check("fileSummaryLine", [
  fileSummaryLine("site.tar", 748544, 2, { compressed: true, stored_size: 86832 }),
  fileSummaryLine("cat.png", 70000, 2, { compressed: false, stored_size: 70000 }),
  fileSummaryLine("cat.png", 70000, 1, null),
  fileSummaryLine("cat.png", 0, 0, null),
], ["site.tar (731 KiB, 2 pieces, compressed to 85 KiB)", "cat.png (68 KiB, 2 pieces)", "cat.png (68 KiB, 1 piece)", "cat.png"]);

// Paths & file names
check("dialogPath", [
  dialogPath("file:///Users/alice/My%20Photo.png"),
  dialogPath("file://localhost/tmp/hello.txt"),
  dialogPath("/tmp/plain.bin"),
], [
  "/Users/alice/My Photo.png",
  "/tmp/hello.txt",
  "/tmp/plain.bin",
]);
check("fileNameOf", [fileNameOf("file:///Users/alice/My%20Photo.png"), fileNameOf("/a/b/cat.png"), fileNameOf("cat.png")], [
  "My Photo.png",
  "cat.png",
  "cat.png",
]);
check("filePathProblem", [
  filePathProblem("/tmp/cat.png"),
  filePathProblem("file:///tmp/cat.png"),
  filePathProblem(""),
  filePathProblem("relative/cat.png"),
].map((p) => p === ""), [true, true, false, false]);

// lez-chunk CID pinned test vector & all three accepted address forms
const VECTOR_HEX = "582c077edf5fa6cef0ae8fcb53d6784d45f26560fff9a1d2003dfb6b802509e5";
const VECTOR_CID = "zz3MgqSM51NLftJAXR78DJxXHjVKvugoDyb1fcqPqWemgNZVEAxNp";
check("lez-chunk CID test vector", [
  lezChunkCidFromHash(VECTOR_HEX),
  lezChunkHashFromCid(VECTOR_CID),
  lezChunkHashFromCid("bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi"),
  lezChunkHashFromCid("z1234"),
], [VECTOR_CID, VECTOR_HEX, null, null]);

check("parseChunkAddress accepts CID, lezchunk:<hex>, 0x<hex>, and bare hex", [
  parseChunkAddress(VECTOR_CID),
  parseChunkAddress("lezchunk:" + VECTOR_HEX),
  parseChunkAddress("LEZCHUNK:" + VECTOR_HEX.toUpperCase()),
  parseChunkAddress("0x" + VECTOR_HEX),
  parseChunkAddress(VECTOR_HEX),
].map((r) => [r.ok, r.cid, r.address, r.hex]), [
  [true, VECTOR_CID, VECTOR_CID, VECTOR_HEX],
  [true, VECTOR_CID, VECTOR_CID, VECTOR_HEX],
  [true, VECTOR_CID, VECTOR_CID, VECTOR_HEX],
  [true, VECTOR_CID, VECTOR_CID, VECTOR_HEX],
  [true, VECTOR_CID, VECTOR_CID, VECTOR_HEX],
]);
check("parseChunkAddress invalid forms", [
  parseChunkAddress("lezchunk:1234").ok,
  parseChunkAddress("z0OIl").ok,
  parseChunkAddress("not-hex").ok,
  parseChunkAddress("").ok,
], [false, false, false, false]);
check("chunkAddressShort", chunkAddressShort(VECTOR_CID), "zz3MgqSM51…VEAxNp");

// LNS names
check("normalizeName", [
  normalizeName("MyCat.LEZ"),
  normalizeName("@mycat"),
  normalizeName("lns://MyCat.lez"),
  normalizeName("  blog.mycat  "),
], ["mycat", "mycat", "mycat", "blog.mycat"]);
check("nameProblem valid", [nameProblem("mycat"), nameProblem("cat-1.lez"), nameProblem("blog.mycat")], ["", "", ""]);
check("nameProblem invalid", [
  nameProblem(""),
  nameProblem("ab"),
  nameProblem("-bad"),
  nameProblem("a--b"),
  nameProblem("a.b.c"),
].map((p) => p !== ""), [true, true, true, true, true]);
check("lnsUrl and doneNameLine", [lnsUrl("MyCat.lez"), doneNameLine("mycat")], [
  "lns://mycat",
  "Done: lns://mycat shows your file in the LNS Browser",
]);

// Module reply & capabilities
check("replyKind", [
  replyKind(JSON.stringify({ success: true, value: { a: 1 }, error: null })),
  replyKind(JSON.stringify(JSON.stringify({ success: true, value: { b: 2 }, error: null }))),
  replyKind(JSON.stringify({ success: false, value: null, error: "bad file" })),
  replyKind(JSON.stringify({ success: false, busy: true, value: null, error: "busy" })),
  replyKind("Module not connected"),
  replyKind(""),
  replyKind(JSON.stringify({ error: "timeout", method: "get_config", module: "names" })),
].map((r) => r.kind), ["ok", "ok", "error", "busy", "missing", "busy", "timeout"]);
check("replyKind timeout names the module", [
  replyKind(JSON.stringify({ error: "timeout", method: "get_config", module: "names" })).error,
  replyKind(JSON.stringify({ error: "timeout", method: "version", module: "chunktech_core" })).error,
], ["Names Wallet didn't answer.", "chunktech_core didn't answer in time."]);

check("Names Wallet needed lines", [
  namesNeededLine("missing").startsWith("ChunkTech needs Names Wallet " + NEEDED_MODULE + " or later"),
  namesNeededLine("timeout").includes("If Names Wallet isn't installed, install it."),
  NAMES_PAGE,
  NAMES_REPO,
  APP_MANAGER_LINE.includes("Manage Repositories"),
], [true, true, "https://nameswallet.app/basecamp/#download", "https://logos-names.wrapit.workers.dev/basecamp/logos-repo.json", true]);
check("intentAnswer", [
  intentAnswer({ ok: true }),
  intentAnswer({ ok: false, error: "cancelled" }),
  intentAnswer({ ok: false, error: "not_declared" }),
  intentAnswer({ ok: false, error: "unavailable" }),
  intentAnswer({ ok: false, error: "weird" }),
  intentAnswer(null),
], ["ok", "cancelled", "not_declared", "unavailable", "other", "other"]);
check("installAnswerLine keeps the App Manager steps for ok and the 0.4.1 timeout", [
  installAnswerLine("ok"),
  installAnswerLine("other"),
  installAnswerLine("cancelled").includes("Get Names Wallet"),
  installAnswerLine("unavailable").includes("Get Names Wallet"),
  installAnswerLine("not_declared").includes("next start"),
], ["", "", true, true, true]);

check("walletCapabilities ready on 0.4 via capabilities()", walletCapabilities({
  module_version: "0.23.0",
  features: [],
  names_network: { id: "lez-0.4" },
  sequencer: "https://testnet.lez.logos.co",
  lez_chunk: "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb",
}, { api: 1, kinds: ["connect", "call", "calls", "set_text"] }), {
  ready: true,
  outdated: false,
  on04: true,
  host: "testnet.lez.logos.co",
  lezChunk: "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb",
  warning: "",
});
check("walletCapabilities outdated", walletCapabilities({ module_version: "0.19.8", features: [] }, null).outdated, true);
check("walletCapabilities on LEZ 0.3", walletCapabilities({
  module_version: "0.23.0",
  features: ["calls", "set_text"],
  names_network: { id: "lez-0.3" },
}, { api: 1, kinds: ["calls", "set_text"] }).on04, false);
check("hostOf", [hostOf("https://testnet.lez.logos.co/rpc"), hostOf("http://127.0.0.1:3040"), hostOf("")], [
  "testnet.lez.logos.co",
  "127.0.0.1:3040",
  "",
]);

// Progress lines (with elapsed time, ETA, in-flight & in-block counts)
const T0 = 1792000000000;
check("storeProgressLine", [
  storeProgressLine({ state: "pending", filename: "cat.png", pieces: 16, time_note: "16 pieces, about 3 min", fee_note: "about 44,800,000 LEZ" }, T0),
  storeProgressLine({ state: "pending", filename: "site.tar", size: 748544, pieces: 2, stored_size: 86832, compressed: true, time_note: "2 pieces, about 2 min", fee_note: "about 1,919,000 LEZ" }, T0),
  storeProgressLine({ state: "running", total: 2, sent: 0, in_block: 0, started: T0 }, T0 + 10000),
  storeProgressLine({ state: "running", total: 2, sent: 2, in_block: 1, started: T0 }, T0 + 40000),
  storeProgressLine({ state: "running", total: 2, sent: 2, in_block: 2, phase: "manifest", started: T0 }, T0 + 55000),
  storeProgressLine({ state: "done", total: 2, started: T0, finished: T0 + 75000 }, T0 + 80000),
  storeProgressLine({ state: "rejected" }, T0),
  storeProgressLine({ state: "failed", error: "not enough LEZ" }, T0),
], [
  "Approve in Names Wallet to store cat.png (16 pieces, about 3 min, about 44,800,000 LEZ).",
  "Approve in Names Wallet to store site.tar (2 pieces, about 2 min, about 1,919,000 LEZ, compressed: 731 KiB → 85 KiB).",
  "Piece 1 of 2 · 0:10 so far · about 1:50 left",
  "2 of 2 sent · 1 in a block · 0:40 so far · about 1:20 left",
  "2 of 2 sent · 2 in a block · writing manifest · 0:55 so far",
  "Stored in 2 pieces · 1:15",
  "Rejected in Names Wallet. Nothing was stored.",
  "not enough LEZ",
]);

check("pointProgressLine", [
  pointProgressLine({ state: "pending", display: "mycat.lez", action: "set_text" }),
  pointProgressLine({ state: "pending", display: "mycat.lez", action: "register_and_set" }),
  pointProgressLine({ state: "running", phase: "waiting_upload", display: "mycat.lez" }),
  pointProgressLine({ state: "running", progress: "Step 1 of 2: Registering mycat.lez…" }),
  pointProgressLine({ state: "done", name: "mycat" }),
  pointProgressLine({ state: "rejected", display: "mycat.lez" }),
], [
  "Approve in Names Wallet to point mycat.lez at this file.",
  "Approve in Names Wallet to register mycat.lez (1 year) and point it at this file.",
  "Waiting for file upload to finish before pointing mycat.lez…",
  "Step 1 of 2: Registering mycat.lez…",
  "Done: lns://mycat shows your file in the LNS Browser",
  "Rejected in Names Wallet. Nothing was changed.",
]);

// Metadata & static QML/JS hygiene checks
const meta = JSON.parse(readFileSync(new URL("./metadata.json", import.meta.url), "utf8"));
check("metadata.json shape", [
  meta.name,
  meta.display_name,
  meta.version,
  meta.type,
  meta.view,
  meta.dependencies[0].name,
  meta.dependencies[0].version,
  meta.optional_dependencies,
  meta.uses.map((u) => u.intent),
], ["chunktech", "ChunkTech", "0.5.0", "ui_qml", "qml/Main.qml", "chunktech_core", ">=0.2.0", ["names"], ["basecamp.apps.launch", "apps.install"]]);

const reserved = /\.(public|private|protected|package|interface|implements|static|let|yield|enum|class|const|export|import|extends|super)\b/;
const stripStrings = (src) => src.replace(/\/\/[^\n]*/g, "").replace(/"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'/g, '""');

for (const rel of ["./qml/Main.qml", "./qml/logic.mjs", "./qml/kit/Look.qml", "./qml/kit/Action.qml", "./qml/kit/Field.qml", "./qml/kit/PageHeader.qml", "./qml/kit/TechDetails.qml"]) {
  const src = readFileSync(new URL(rel, import.meta.url), "utf8");
  const stripped = stripStrings(src);
  check(rel + " has no BigInt", /\bBigInt\b/.test(stripped), false);
  check(rel + " has no reserved word after dot", reserved.test(stripped), false);
}

const mainQml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
check("Main.qml required flows and strings (decoupled via chunktech_core + Names v1)", [
  mainQml.includes('"Store on LEZ"'),
  mainQml.includes('"Register a name for it?"'),
  mainQml.includes('"chunktech_core"'),
  mainQml.includes('"prepare_file"'),
  mainQml.includes('"prepare_folder"'),
  mainQml.includes('"propose_calls"'),
  mainQml.includes('"propose_set_text"'),
  mainQml.includes('"capabilities"'),
  mainQml.includes('"pending:"'),
  mainQml.includes('"request_status"'),
  mainQml.includes('"Copy CID"'),
  mainQml.includes('"Have an address already?"'),
  mainQml.includes('value: "cid"'),
  mainQml.includes("FileDialog"),
  mainQml.includes("FolderDialog"),
  !mainQml.includes("propose_store_file"),
  !mainQml.includes("propose_store_folder"),
  !mainQml.includes("propose_point_name"),
  mainQml.includes('"Get Names Wallet"'),
  mainQml.includes('"apps.install"'),
  mainQml.includes('name: "names_ui"'),
  mainQml.includes("Qt.openUrlExternally(Logic.NAMES_PAGE)") && mainQml.includes("root.copyText(Logic.NAMES_REPO"),
  mainQml.includes("enabledNow: !root.namesMissing && !root.storeWaiting"),
  mainQml.includes("enabledNow: !root.namesMissing && !root.pointWaiting"),
], [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true]);

// ── LEZ Wallet path ──────────────────────────────────────────────────────────────
check("LEZ Wallet app id", LEZ_WALLET_APP, "lez_wallet_ui");
check("shortAccount", [shortAccount("FZMnBJ6aoMZnaJaoncSjxDeCU3HpK9ybDADmocthhj2V"), shortAccount("abc"), shortAccount(null)], ["FZMnBJ…hj2V", "abc", ""]);
check("lezAccountLine", [
  lezAccountLine({ account: "FZMnBJ6aoMZnaJaoncSjxDeCU3HpK9ybDADmocthhj2V", balance: "20000000" }),
  lezAccountLine({ account: "FZMnBJ6aoMZnaJaoncSjxDeCU3HpK9ybDADmocthhj2V", balance: null }),
  lezAccountLine(null),
], ["FZMnBJ…hj2V · 20,000,000 LEZ", "FZMnBJ…hj2V · balance unknown", ""]);
check("lezStatusLine", [
  lezStatusLine(null),
  lezStatusLine({ state: "locked", line: "Open LEZ Wallet and unlock it, then press Try again." }),
  lezStatusLine({ state: "ready", line: "", accounts: [{}, {}] }),
], ["Checking LEZ Wallet…", "Open LEZ Wallet and unlock it, then press Try again.", "LEZ Wallet is unlocked (2 public accounts). Choose the account that pays."]);
const ready = { state: "ready", accounts: [{ account: "A", balance: "5" }, { account: "B", balance: "40" }, { account: "C", balance: null }] };
check("lezUsable only when Names is missing and LEZ Wallet is ready", [
  lezUsable(true, ready), lezUsable(false, ready), lezUsable(true, { state: "locked", accounts: [] }), lezUsable(true, { state: "ready", accounts: [] }), lezUsable(true, null),
], [true, false, false, false, false]);
check("lezPickAccount keeps the chosen one, else the richest", [
  lezPickAccount(ready.accounts, "A"), lezPickAccount(ready.accounts, "gone"), lezPickAccount([], "A"),
  lezPickAccount([{ account: "X", balance: "99999999999999999999" }, { account: "Y", balance: "100000000000000000000" }], ""),
], ["A", "B", "", "Y"]);
check("lezQuoteLines", lezQuoteLines({ account: "FZMn", transactions: 2, fee_line: "about 1 LEZ, at most 2 LEZ", balance_line: "20,000,000 LEZ" }).map((l) => l.key + "=" + l.value),
  ["Pays=FZMn", "Transactions=2 transactions, sent one at a time", "Fee=about 1 LEZ, at most 2 LEZ", "Balance=20,000,000 LEZ"]);
check("lezQuoteWarning", [lezQuoteWarning({ enough: false, balance: "1" }) !== "", lezQuoteWarning({ enough: true, balance: "9" }), lezQuoteWarning({ balance: null }) !== "", lezQuoteWarning(null)], [true, "", true, ""]);
check("lezTone", [lezTone("done"), lezTone("stuck"), lezTone("stopped"), lezTone("running"), lezTone("")], ["good", "problem", "problem", "waiting", "plain"]);
check("lezStepping only after approval", [
  lezStepping({ payer: "lez", state: "running", lez: { approved: true } }),
  lezStepping({ payer: "lez", state: "paused", lez: { approved: true } }),
  lezStepping({ payer: "lez", state: "running", lez: { approved: false } }),
  lezStepping({ payer: "lez", state: "stuck", lez: { approved: true } }),
  lezStepping({ payer: "names", state: "running", lez: { approved: true } }),
], [true, true, false, false, false]);
check("lezResumable picks the newest LEZ Wallet upload still going", [
  (lezResumable([{ upload_id: "a", payer: "lez", state: "running", lez: { approved: true } }, { upload_id: "b", payer: "names", state: "running" }]) || {}).upload_id,
  (lezResumable([{ upload_id: "a", payer: "lez", state: "stuck", lez: { approved: true } }]) || {}).upload_id,
  lezResumable([{ upload_id: "a", payer: "lez", state: "prepared", lez: { approved: false } }]),
  lezResumable("x"),
], ["a", "a", null, null]);
check("lezFaucetLine", [
  lezFaucetLine({ code: "pending", reason: "Asking the faucet…" }),
  lezFaucetLine({ ok: true, amount: "20000000", account: "FZMnBJ6aoMZnaJaoncSjxDeCU3HpK9ybDADmocthhj2V" }),
  lezFaucetLine({ ok: false, code: "busy", reason: "The faucet couldn't send just now; try again in a minute." }),
], ["Asking the faucet…", "20,000,000 test LEZ sent to FZMnBJ…hj2V. The balance updates once it is in a block; press Try again to see it.", "The faucet couldn't send just now; try again in a minute."]);
check("Main.qml LEZ Wallet path", [
  mainQml.includes('"lez_status"'), mainQml.includes('"lez_quote"'), mainQml.includes('"lez_start"'), mainQml.includes('"lez_step"'),
  mainQml.includes('"lez_faucet"'), mainQml.includes('"Get test LEZ"'), mainQml.includes('"Approve and send"'), mainQml.includes('"Send it again"'),
  mainQml.includes("Logic.LEZ_NAME_NEEDS_NAMES"), mainQml.includes("app: Logic.LEZ_WALLET_APP"),
  // Names stays the default: the LEZ path is offered only when Names Wallet is missing.
  mainQml.includes("readonly property bool lezPath: Logic.lezUsable(namesMissing, lezStatus)"),
], [true, true, true, true, true, true, true, true, true, true, true]);

console.log(failures === 0 ? "ALL PASS" : failures + " FAILED");
process.exit(failures ? 1 : 0);
