// pm-install.mjs --local a.lgx,b.lgx (QML_INSPECTOR_PORT, LOGOS_INSPECTOR_FRAMEWORK from the environment)
import { execFileSync } from "node:child_process";
const { Inspector, App } = await import(process.env.LOGOS_INSPECTOR_FRAMEWORK);
const insp = new Inspector(); const app = new App(insp);
const arg = (k) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1].split(",").filter(Boolean) : []; };
const LOCAL = arg("--local");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);
const ev = async (id, js) => { const r = await insp.send("evaluate", id ? { objectId: id, expression: js } : { expression: js }); if (r.error) throw new Error(r.error); return r.result; };
const byName = async (n) => ((await app.findByProperty("objectName", n)).matches || []).map((m) => m.id);
const ON = "(function(){ return this.visible === true && !(this.Window && this.Window.window && this.Window.window.visibility === 0) }).call(this)";
const storeId = async () => (await byName("pmui.installLocalDialog"))[0];
const S = async (js) => ev(await storeId(), js);
const visibleIn = async (n) => { for (const id of await byName(n)) { try { if ((await ev(id, ON)) === true) return id; } catch {} } return null; };
const text = async (n) => { const id = (await visibleIn(n)) || (await byName(n))[0]; if (!id) return ""; try { return String(await ev(id, "String(text)")).replace(/\s+/g, " ").slice(0, 240); } catch { return ""; } };
async function openDialog() {
  for (const mode of ["installError", "upgradeCascade", "installGate", "missingDeps", "unloadCascade"]) {
    const id = await visibleIn(`confirmationDialog.${mode}.confirm`); if (id) return { mode, id };
  }
  return null;
}
async function clearDialogs() {
  for (let k = 0; k < 5; k++) {
    const d = await openDialog(); if (!d) return;
    log("   leftover dialog", d.mode, "|", await text("confirmationDialog.body"), "|", await text(`confirmationDialog.${d.mode}.message`));
    await ev(d.id, "(this.clicked(), true)"); await sleep(1500);
  }
}
async function rows() {
  return JSON.parse(await S("(function(){ store.setInstallStateFilter(0); store.setPageSize(100); var m=store.packagesModel, ids=store.packageRoleIds, out=[]; for (var i=0;i<m.rowCount();i++){ out.push({i:i, name:m.data(m.index(i,0),ids.name), inst:m.data(m.index(i,0),ids.isInstalled), v:m.data(m.index(i,0),ids.installedVersion)}) } return JSON.stringify(out) })()"));
}
const lgxInfo = (f) => { const m = JSON.parse(execFileSync("tar", ["-xzOf", f, "manifest.json"]).toString()); return { name: m.name, version: m.version }; };
async function step(label, ask, name, version) {
  await clearDialogs();
  await ask();
  let pressed = false; const t0 = Date.now();
  while (Date.now() - t0 < 15 * 60000) {
    const d = await openDialog();
    if (d && d.mode === "installError") {
      const why = `${await text("confirmationDialog.body")} | ${await text("confirmationDialog.installError.message")}`;
      await ev(d.id, "(this.clicked(), true)"); return "ERROR: " + why;
    }
    if (d && !pressed) {
      // Press it as a person would: only once it is enabled. Basecamp holds the button while it checks who signed
      // the package (a signed package takes a moment; clicked() itself would go through and be refused).
      const t1 = Date.now(); let en = false;
      while (Date.now() - t1 < 180000) { try { en = (await ev(d.id, "this.enabled === true")) === true; } catch {} if (en) break; await sleep(1000); }
      log(`   ${label}: ${d.mode}${en ? "" : " (confirm still disabled after 180 s)"} | ${await text("confirmationDialog.body")}`);
      await ev(d.id, "(this.clicked(), true)"); pressed = true;
    }
    const r = (await rows()).find((x) => x.name === name);
    if (r && r.inst && r.v === version) return "ok";
    await sleep(3000);
  }
  return pressed ? "TIMEOUT after 15 min" : "TIMEOUT: no dialog appeared";
}
let failed = 0;
try {
  // The package manager is there once its page has been opened.
  for (let i = 0; i < 30; i++) { const id = await visibleIn("sidebar.section.2").catch(() => null); if (id) { await insp.send("click", { objectId: id }); break; } await sleep(1000); }
  for (let i = 0; i < 60 && !(await storeId()); i++) await sleep(2000);
  if (!(await storeId())) throw new Error("Package Manager not loaded");
  for (let i = 0; i < 90 && (await S("store.isLoading")) !== false; i++) await sleep(2000);
  await sleep(15000); // let the signature check settle
  for (const f of LOCAL) {
    const { name, version } = lgxInfo(f);
    let res = "";
    for (let attempt = 1; attempt <= 4; attempt++) {
      res = await step(`local ${name} ${version}`, () => S(`(store.installLocalPackage("file://${f}"), "asked")`), name, version);
      log("local", name, version, "attempt", attempt, "->", res);
      if (res === "ok") break;
      await sleep(15000 * attempt);
    }
    if (res !== "ok") failed++;
  }
  await clearDialogs();
  log("FINAL");
  for (const r of await rows()) if (r.inst) log(` ${r.name} ${r.v}`);
} catch (e) { log("ERROR", e.message); failed++; }
insp.disconnect();
process.exitCode = failed ? 1 : 0;
