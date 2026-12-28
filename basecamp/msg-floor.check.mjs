// Does the Android app open what Names sends since 0.26.2 (short messages padded to 3 KB or more)?
// Uses the app's own decoders, so it needs its source beside it:
//   node basecamp/msg-floor.check.mjs <logos-node-android>/app
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
const dir = process.argv[2];
if (!dir) { console.error("give the Android repository's app folder"); process.exit(2); }
const v = JSON.parse(readFileSync(new URL("../basecamp-module/rust-lib/src/msg_floor_vectors.json", import.meta.url)));
const app = await import(pathToFileURL(resolve(dir, "messages/msg-crypto.js")));
const hex = h => Uint8Array.from(h.match(/../g), x => parseInt(x, 16));
let bad = 0;
const check = (what, ok) => { console.log((ok ? "ok   " : "FAIL ") + what); if (!ok) bad++; };
const right = m => !!m && m.text === v.text && m.from === v.from && m.fromKey === v.from_key && m.ts === v.ts && m.authentic === true;
const me = { secretKey: hex(v.to_secret), dk: app.mlkemKeysFromSeed ? app.mlkemKeysFromSeed(hex(v.to_seed)).dk : null };
for (const wire of ["v1", "v2"])
  check(`${wire}: ${v[wire].length / 2} bytes opens`, right(app.openMessage(me, hex(v[wire]))));
const remote = await import(pathToFileURL(resolve(dir, "remote/remote-crypto.js"))).catch(() => null);
if (remote) {
  const got = remote.openFrame({ secret: hex(v.to_secret), psk: hex(v.remote_psk), frame: hex(v.remote) });
  check(`Names Remote: a ${v.remote.length / 2} byte frame opens`, !!got && got.body.t === v.remote_body.t && got.body.v === v.remote_body.v && app.toHex(got.from) === v.from_key);
} else console.log("skip Names Remote: not in this version");
process.exit(bad ? 1 : 0);
