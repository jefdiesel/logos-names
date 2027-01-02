// open-names.mjs <picture.png>: opens the Names page in a Basecamp that has no wallet yet, says what it shows, and waits
// until the page has put its names tool in place. Needs QML_INSPECTOR_PORT and LOGOS_INSPECTOR_FRAMEWORK.
import { writeFileSync } from "node:fs";
const { Inspector, App } = await import(process.env.LOGOS_INSPECTOR_FRAMEWORK);
const insp = new Inspector(), app = new App(insp), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, s) => { for (const t = Date.now(); Date.now() - t < s * 1000; await sleep(500)) { const v = await f().catch(() => null); if (v) return v; } return null; };
const ev = async (o, x) => { const r = await insp.send("evaluate", { objectId: o, expression: `(function(){ try { return ${x} } catch (e) { return "THREW " + e } }).call(this)` }); if (r.error) throw new Error(r.error); return r.result; };
await until(async () => { await insp.send("evaluate", { expression: 'backend.loadUiModule("names_ui")' }); return 1; }, 60);
const id = await until(async () => { for (const m of (await app.findByProperty("visible", true)).matches || []) try { if ((await ev(m.id, `typeof root !== "undefined" && root.openSend !== undefined && root.walletRefresh !== undefined ? "here" : ""`)) === "here") return m.id; } catch {} return 0; }, 180);
if (!id) { console.log("BAD  the Names page never opened"); process.exit(1); }
console.log("ok   Names page open, version", await ev(id, "root.appVersion"));
const told = await until(async () => { const s = await ev(id, "root.cliStatus === null ? '' : JSON.stringify({ wallet: root.cliStatus.wallet, version: root.cliStatus.version })"); return s && !String(s).startsWith("THREW") ? s : null; }, 180);
console.log(told ? "ok   the page knows its tool: " + told : "BAD  the page never heard from its tool");
await sleep(8000);
const r = await app.screenshot().catch(() => ({})), img = r.image || (r.result && r.result.image);
if (img) writeFileSync(process.argv[2], Buffer.from(img, "base64"));
process.exit(told ? 0 : 1);
