// Unit tests for ChunkTech's logic (qml/logic.mjs) and static QML checks.
// Run with: node names/apps/chunktech/logic.test.mjs

import { readFileSync } from "node:fs";
import {
  MAX_FILE_BYTES,
  PIECE_SIZE,
  FEE_PER_PIECE,
  NEEDED_MODULE,
  clean,
  grouped,
  formatBytes,
  estimateForSize,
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
check("constants", [MAX_FILE_BYTES, PIECE_SIZE, FEE_PER_PIECE, NEEDED_MODULE], [8 * 1024 * 1024, 65536, 2800000, "0.19.9"]);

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
check("estimateForSize", [estimateForSize(0), estimateForSize(65537), estimateForSize(1048576)], [
  { pieces: 0, fee: "0", feeNote: "" },
  { pieces: 2, fee: "5600000", feeNote: "about 5,600,000 LEZ" },
  { pieces: 16, fee: "44800000", feeNote: "about 44,800,000 LEZ" },
]);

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

// Chunk addresses
const HEX = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
check("parseChunkAddress valid forms", [
  parseChunkAddress("lezchunk:" + HEX),
  parseChunkAddress("LEZCHUNK:" + HEX.toUpperCase()),
  parseChunkAddress("0x" + HEX),
  parseChunkAddress(HEX),
].map((r) => [r.ok, r.address, r.hex]), [
  [true, "lezchunk:" + HEX, HEX],
  [true, "lezchunk:" + HEX, HEX],
  [true, "lezchunk:" + HEX, HEX],
  [true, "lezchunk:" + HEX, HEX],
]);
check("parseChunkAddress invalid forms", [
  parseChunkAddress("lezchunk:1234").ok,
  parseChunkAddress("not-hex").ok,
  parseChunkAddress("").ok,
], [false, false, false]);
check("chunkAddressShort", chunkAddressShort("lezchunk:" + HEX), "lezchunk:01234567…abcdef");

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
].map((r) => r.kind), ["ok", "ok", "error", "busy", "missing", "busy"]);

check("walletCapabilities ready on 0.4", walletCapabilities({
  module_version: "0.19.9",
  features: ["store_file", "point_name"],
  names_network: { id: "lez-0.4" },
  sequencer: "https://testnet.lez.logos.co",
  lez_chunk: "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE",
}), {
  ready: true,
  outdated: false,
  on04: true,
  host: "testnet.lez.logos.co",
  lezChunk: "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE",
  warning: "",
});
check("walletCapabilities outdated", walletCapabilities({ module_version: "0.19.8", features: [] }).outdated, true);
check("walletCapabilities on LEZ 0.3", walletCapabilities({
  module_version: "0.19.9",
  features: ["store_file", "point_name"],
  names_network: { id: "lez-0.3" },
}).on04, false);
check("hostOf", [hostOf("https://testnet.lez.logos.co/rpc"), hostOf("http://127.0.0.1:3040"), hostOf("")], [
  "testnet.lez.logos.co",
  "127.0.0.1:3040",
  "",
]);

// Progress lines
check("storeProgressLine", [
  storeProgressLine({ state: "pending", filename: "cat.png", pieces: 16, fee_note: "about 44,800,000 LEZ" }),
  storeProgressLine({ state: "running", progress: "Piece 3 of 16 stored…" }),
  storeProgressLine({ state: "running", piece: 4, total: 16 }),
  storeProgressLine({ state: "done" }),
  storeProgressLine({ state: "rejected" }),
  storeProgressLine({ state: "failed", error: "not enough LEZ" }),
], [
  "Approve in Names Wallet to store cat.png (16 pieces, about 44,800,000 LEZ).",
  "Piece 3 of 16 stored…",
  "Piece 4 of 16 stored…",
  "Stored on LEZ.",
  "Rejected in Names Wallet. Nothing was stored.",
  "not enough LEZ",
]);

check("pointProgressLine", [
  pointProgressLine({ state: "pending", display: "mycat.lez", action: "set_text" }),
  pointProgressLine({ state: "pending", display: "mycat.lez", action: "register_and_set" }),
  pointProgressLine({ state: "running", progress: "Step 1 of 2: Registering mycat.lez…" }),
  pointProgressLine({ state: "done", name: "mycat" }),
  pointProgressLine({ state: "rejected", display: "mycat.lez" }),
], [
  "Approve in Names Wallet to point mycat.lez at this file.",
  "Approve in Names Wallet to register mycat.lez (1 year) and point it at this file.",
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
], ["chunktech", "ChunkTech", "0.1.0", "ui_qml", "qml/Main.qml", "names", ">=0.19.9"]);

const reserved = /\.(public|private|protected|package|interface|implements|static|let|yield|enum|class|const|export|import|extends|super)\b/;
const stripStrings = (src) => src.replace(/\/\/[^\n]*/g, "").replace(/"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'/g, '""');

for (const rel of ["./qml/Main.qml", "./qml/logic.mjs", "./qml/kit/Look.qml", "./qml/kit/Action.qml", "./qml/kit/Field.qml", "./qml/kit/PageHeader.qml", "./qml/kit/TechDetails.qml"]) {
  const src = readFileSync(new URL(rel, import.meta.url), "utf8");
  const stripped = stripStrings(src);
  check(rel + " has no BigInt", /\bBigInt\b/.test(stripped), false);
  check(rel + " has no reserved word after dot", reserved.test(stripped), false);
}

const mainQml = readFileSync(new URL("./qml/Main.qml", import.meta.url), "utf8");
check("Main.qml required flows and strings", [
  mainQml.includes('"Store on LEZ"'),
  mainQml.includes('"Register a name for it?"'),
  mainQml.includes('"propose_store_file"'),
  mainQml.includes('"propose_point_name"'),
  mainQml.includes('"request_status"'),
  mainQml.includes('"Copy address"'),
  mainQml.includes("FileDialog"),
], [true, true, true, true, true, true, true]);

console.log(failures === 0 ? "ALL PASS" : failures + " FAILED");
process.exit(failures ? 1 : 0);
