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
  namesNeededLine("missing").startsWith("Names Wallet " + NEEDED_MODULE + " or later isn't installed. It publishes folders and points LNS names."),
  namesNeededLine("timeout").includes("If it isn't installed, install it;"),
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
  followUps: false,
  intentStatus: false,
  txLanded: false,
});
{
  const caps = walletCapabilities({ module_version: "0.24.1", features: [], names_network: { id: "lez-0.4" }, sequencer: "https://testnet.lez.logos.co" },
    { api: 1, kinds: ["calls", "set_text"], follow_ups: ["set_text"], intent_status: true, tx_landed: true });
  check("walletCapabilities: Names 0.24.1 takes the name with the store and says where a send stands", [caps.followUps, caps.intentStatus, caps.txLanded], [true, true, true]);
}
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
], ["chunktech", "ChunkTech", "0.5.1", "ui_qml", "qml/Main.qml", "chunktech_core", ">=0.1.0", ["names"], ["basecamp.apps.launch", "apps.install", "lez.transactions.send"]]);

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
  mainQml.includes("enabledNow: !root.storeWaiting && !(root.namesMissing && root.folderMode)"),
  mainQml.includes("enabledNow: !root.namesMissing && !root.pointWaiting"),
], [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true]);

// ── 0.5.0: paying through any LEZ wallet (lez.transactions.send) ──
{
  const L = await import("./qml/logic.mjs");
  const PROG = "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb";
  // Calls as chunktech_core's build_file_calls makes them: pieces, then the manifest whose
  // tx_refs point at each piece's hash slot (zeros until filled).
  function fileCalls(pieces, pieceBytes) {
    const calls = [];
    for (let i = 0; i < pieces; i++)
      calls.push({ program_id: PROG, accounts: [], instruction_hex: "ab".repeat(pieceBytes), label: "photo.png · piece " + (i + 1) + " of " + pieces });
    const base = 10;
    calls.push({ program_id: PROG, accounts: [], instruction_hex: "01".repeat(base) + "00".repeat(32 * pieces) + "02", label: "photo.png · manifest",
      tx_refs: Array.from({ length: pieces }, (_, i) => ({ offset: base + 32 * i, from_item: i })) });
    return JSON.stringify(calls);
  }
  const hashOf = (i) => (i + 1).toString(16).padStart(2, "0").repeat(32);

  const one = L.intentPlan(fileCalls(3, 100), 4);
  check("3 pieces and a manifest fit one request", [one.ok, one.fits, one.requests], [true, true, [[0, 1, 2, 3]]]);
  const p1 = L.intentParams(one, 0, {}, "chunktech-" + "a".repeat(32), "Store photo.png", L.TESTNET_ZONE);
  check("one request: the spec's shape, signer first, refs to earlier calls", [p1.version, p1.network.zone_id, p1.calls.length, p1.calls[0].accounts, p1.calls[0].data, p1.calls[3].refs],
    [1, L.TESTNET_ZONE, 4, [{ account: "signer", authorizes: true }], ["ab".repeat(100)], [{ offset: 10, from: 0 }, { offset: 42, from: 1 }, { offset: 74, from: 2 }]]);
  const big = L.intentParams(L.intentPlan(fileCalls(1, 100000), 4), 0, {}, "r".repeat(40), "Store", L.TESTNET_ZONE);
  check("a piece over 64 KiB of hex is split into segments", [big.calls[0].data.length, big.calls[0].data.every(x => x.length <= 65536), big.calls[0].data.join("").length], [4, true, 200000]);

  const ten = L.intentPlan(fileCalls(10, 50), 4);
  check("10 pieces: pieces in fours, the last request has the rest and the manifest", [ten.fits, ten.requests], [false, [[0, 1, 2, 3], [4, 5, 6, 7], [8, 9, 10]]]);
  check("4 pieces: one request of pieces, then the manifest alone", L.intentPlan(fileCalls(4, 50), 4).requests, [[0, 1, 2, 3], [4]]);
  const txs = {}; for (let i = 0; i < 8; i++) txs[i] = hashOf(i);
  const last = L.intentParams(ten, 2, txs, "r".repeat(40), "Store", L.TESTNET_ZONE);
  const manifestHex = last.calls[2].data.join("");
  check("the last request: earlier hashes written into the manifest, this request's as refs", [
    manifestHex.slice(20, 20 + 64 * 8) === Array.from({ length: 8 }, (_, i) => hashOf(i)).join(""),
    manifestHex.slice(20 + 64 * 8, 20 + 64 * 10) === "00".repeat(64),
    last.calls[2].refs, manifestHex.length === 2 * (10 + 320 + 1)
  ], [true, true, [{ offset: 10 + 256, from: 0 }, { offset: 10 + 288, from: 1 }], true]);
  let threw = "";
  try { L.intentParams(ten, 2, { 0: hashOf(0) }, "r".repeat(40), "Store", L.TESTNET_ZONE) } catch (e) { threw = e.message }
  check("no manifest without every earlier hash", threw, "piece 2 has no transaction hash yet");
  check("a manifest before a piece is refused", L.intentPlan(JSON.stringify([{ program_id: PROG, accounts: [], instruction_hex: "00", tx_refs: [{ offset: 0, from_item: 1 }] }, { program_id: PROG, accounts: [], instruction_hex: "00" }]), 4).ok, false);
  check("a long label is cut to 80 characters", L.intentParams(L.intentPlan(JSON.stringify([{ program_id: PROG, accounts: [], instruction_hex: "00", label: "x".repeat(200) }]), 4), 0, {}, "r".repeat(40), "d", L.TESTNET_ZONE).calls[0].label.length, 80);

  const answer = { version: 1, account: "Public/x", complete: true, calls: [0, 1, 2, 3].map(i => ({ index: i, status: "confirmed", tx: hashOf(i).toUpperCase() })), fee_spent: "1200" };
  const got = L.answeredTxs(one, 0, answer);
  check("an answer's hashes by call index", [got.complete, got.txs[3], got.fee], [true, hashOf(3), "1200"]);
  const part = L.answeredTxs(ten, 1, { complete: false, calls: [{ index: 0, status: "confirmed", tx: hashOf(4) }, { index: 1, status: "submitted" }, { index: 2, status: "not_sent" }, { index: 3, status: "not_sent" }] });
  check("a partial answer: not complete, only confirmed hashes", [part.complete, Object.keys(part.txs)], [false, ["4"]]);
  const arrayLike = { length: 4 };
  for (let i = 0; i < 4; i++) arrayLike[i] = { index: i, status: "confirmed", tx: hashOf(i) };
  check("calls handed over as an array-like (Qt list): still complete", L.answeredTxs(one, 0, { complete: true, calls: arrayLike }).complete, true);
  check("complete claimed but a hash missing: not complete", L.answeredTxs(one, 0, { complete: true, calls: [{ index: 0, status: "confirmed", tx: hashOf(0) }] }).complete, false);
  check("the status for chunktech_core: done with every hash", L.namesStatus(one, got.txs, "1200"), { state: "done", completed: 4, items: [0, 1, 2, 3].map(i => ({ index: i, state: "done", tx: hashOf(i) })), fee_spent: "1200" });
  check("fees add up without BigInt", [L.addDecimal("0", "1200"), L.addDecimal("999999999999999999999", "1"), L.addDecimal("", "")], ["1200", "1000000000000000000000", "0"]);
  check("the description names the file, and the part", [L.intentDescription("photo.png", 1536, 0, 1), L.intentDescription("photo.png", 1536, 1, 3)], ["Store photo.png (1.5 KiB) on LEZ with ChunkTech", "Store photo.png (1.5 KiB) on LEZ with ChunkTech, part 2 of 3"]);
  check("no wallet: says to install one", L.intentProblemLine("unavailable").indexOf("Install a LEZ wallet") === 0, true);
  check("cancelled (Basecamp's prompt or the wallet): not sent", L.intentProblemLine("cancelled", false), "Not sent: it was cancelled, in Basecamp or in your wallet. Nothing was stored.");
  // ── One approval for the store and its name; slow blocks (2026-12-15) ──
  check("the name rides with the store: followUpOf and intentParams' then", [
    L.followUpOf("Internet-Anonymity-Over.lez"), L.followUpOf(""),
    L.intentParams(one, 0, {}, "r".repeat(40), "Store", L.TESTNET_ZONE, L.followUpOf("cat")).then,
    "then" in L.intentParams(one, 0, {}, "r".repeat(40), "Store", L.TESTNET_ZONE)],
    [{ kind: "set_text", action: "register_and_set", name: "internet-anonymity-over", key: "cid" }, null,
     { kind: "set_text", action: "register_and_set", name: "cat", key: "cid" }, false]);
  const rows = L.intentRows(ten, 1, [
    { index: 0, status: "confirmed", tx: hashOf(4) }, { index: 1, status: "submitted", tx: hashOf(5).toUpperCase() },
    { index: 2, status: "submitted" }, { index: 3, status: "not_sent" }]);
  check("answer rows: in a block, sent (never asked again), left (asked once the sent ones land)", rows,
    { txs: { 4: hashOf(4) }, sent: { 5: hashOf(5) }, left: [6, 7], failed: [] });
  check("a call that failed on chain is the only failure", L.intentRows(one, 0, [{ index: 0, status: "failed", reason: "reverted", tx: hashOf(0) }]).failed,
    [{ index: 0, reason: "reverted" }]);
  const items = L.intentRows(one, 0, [
    { index: 0, state: "done", tx: hashOf(0) },
    { index: 1, state: "failed", error: hashOf(1) + " was sent but not confirmed in a block yet; check Activity before retrying" },
    { index: 2, state: "skipped" }], true);
  check("Names Wallet's items: a call sent but not confirmed is sent, not failed; one never named is left", items,
    { txs: { 0: hashOf(0) }, sent: { 1: hashOf(1) }, left: [2, 3], failed: [] });
  check("the request is over only once the wallet ended it", ["pending", "running", "done", "failed", "cancelled"].map(state => L.intentEnded({ state })), [false, false, true, true, true]);
  const rest = L.planWithLeft(ten, 2, [10, 9]);
  const allTxs = {}; for (let i = 0; i < 9; i++) allTxs[i] = hashOf(i);
  const again = L.intentParams(rest, 2, allTxs, "r".repeat(40), "Store", L.TESTNET_ZONE);
  check("asking only for the rest: piece 10 and the manifest, the sent piece's hash written in", [rest.requests[2], again.calls.length, again.calls[1].refs,
    again.calls[1].data.join("").slice(20 + 64 * 8, 20 + 64 * 9) === hashOf(8), ten.requests[2]],
    [[9, 10], 2, [{ offset: 10 + 288, from: 0 }], true, [8, 9, 10]]);
  check("wording: approve before, approved after (never 'Approve it there' once approved)", [
    L.intentStatusLine({ state: "pending" }, 0, 1, 2).includes("Approve it there"),
    L.intentStatusLine({ state: "running", items: [{ state: "pending" }, { state: "pending" }] }, 0, 1, 2),
    L.intentStatusLine({ state: "running", items: [{ state: "done", tx: hashOf(0) }, { state: "sending" }] }, 0, 1, 2),
    L.waitBlockLine(1, 2, 0), L.waitBlockLine(1, 2, 7).includes("not sent again"), L.askRestLine(2)],
    [true, "Approved. Sending 2 transactions…",
     "Approved. 1 of 2 in a block. Waiting for a block… The testnet makes about one a minute; nothing to do here.",
     "Sent. 1 of 2 in a block. Waiting for a block… The testnet makes about one a minute; nothing to do here.", true,
     "The calls sent are in. Asking your wallet for the 2 calls it didn't send. Approve them there."]);
  check("held (can't tell, or very slow) is its own state, never the red one", [
    L.storeProgressLine({ kind: "store_file", state: "held", error: L.heldLine(false) }).includes("Nothing was sent twice"),
    L.heldLine(true).includes("press Store on LEZ to send the rest")], [true, true]);
  check("QML: one approval and slow blocks", [
    mainQml.includes("Logic.followUpOf(cleanName)"),
    mainQml.includes('code === "bad_request" && run.then'),
    mainQml.includes('callNames("intent_status", [run.ref]'),
    mainQml.includes('callNames("tx_landed", [hash]'),
    mainQml.includes("intentLookBeforeEnd(run, code)"),
    /if \(!got\.complete\) \{\s*var rows = Logic\.intentRows/.test(mainQml),
    mainQml.includes('"Point name at file", "point")'),
    mainQml.includes("Approve account access in Names Wallet first, then press Store on LEZ again."),
    mainQml.includes('root.storeRequest.state === "held"') || !/state === "held"[^\n]*"problem"/.test(mainQml)],
    [true, true, true, true, true, true, true, false, true]);
  check("QML asks through Basecamp, with the testnet zone, and Names Wallet stays the fallback", [
    mainQml.includes("logos.request(Logic.SEND_INTENT, params"),
    mainQml.includes('code === "unavailable" && run.step === 0 && !namesMissing'),
    mainQml.includes('storeRequestId.indexOf("intent:") !== 0'),
    /\d+n\b/.test(readFileSync(new URL("./qml/logic.mjs", import.meta.url), "utf8").replace(/\/\/.*$/gm, "")),
  ], [true, true, true, false]);
}

console.log(failures === 0 ? "ALL PASS" : failures + " FAILED");
process.exit(failures ? 1 : 0);
