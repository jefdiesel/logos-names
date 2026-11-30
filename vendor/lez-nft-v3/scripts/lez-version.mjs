#!/usr/bin/env node
// The LEZ version this repo builds against is lez-versions.json's `build` (the same table as
// logos-names' networks/lez-versions.json). Every LEZ git tag in a Cargo.toml follows it.
//
//   node scripts/lez-version.mjs check      fails if a Cargo.toml tag is not the build's
//   node scripts/lez-version.mjs use 0.4.1  sets `build` and rewrites every tag; then run
//                                           `cargo update -w` and rebuild (the guest image
//                                           id changes with every LEZ tag)
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const TABLE_FILE = join(ROOT, "lez-versions.json");
const table = JSON.parse(readFileSync(TABLE_FILE, "utf8"));
const TAG_RE = /(logos-execution-zone\.git", tag = ")(v[^"]+)(")/g;
const manifests = () => execFileSync("git", ["ls-files", "*Cargo.toml"], { cwd: ROOT, encoding: "utf8" }).split("\n").filter(Boolean);
const tagOf = (version) => table.versions[version]?.tag;

const [command, version] = process.argv.slice(2);
if (command === "use") {
  if (!tagOf(version)) {
    console.error(`LEZ ${version} has no entry in lez-versions.json: add one first`);
    process.exit(1);
  }
  table.build = version;
  writeFileSync(TABLE_FILE, `${JSON.stringify(table, null, 2)}\n`);
  for (const file of manifests()) {
    const path = join(ROOT, file);
    const text = readFileSync(path, "utf8");
    const next = text.replace(TAG_RE, `$1${tagOf(version)}$3`);
    if (next !== text) { writeFileSync(path, next); console.log(`${file}: LEZ tag -> ${tagOf(version)}`); }
  }
  console.log(`build = ${version}: now cargo update -w, rebuild, and re-pin the guest image id.`);
} else if (command === "check") {
  const want = tagOf(table.build);
  const problems = want ? [] : [`lez-versions.json: build ${table.build} has no entry`];
  for (const file of manifests()) for (const match of readFileSync(join(ROOT, file), "utf8").matchAll(TAG_RE)) {
    if (match[2] !== want) problems.push(`${file}: LEZ tag ${match[2]}, the table's build is ${want}`);
  }
  for (const problem of problems) console.error(problem);
  if (problems.length) process.exit(1);
  console.log(`LEZ build ${table.build} (${want}) in every Cargo.toml`);
} else {
  console.error("usage: node scripts/lez-version.mjs check|use <version>");
  process.exit(2);
}
