#!/usr/bin/env node
// The network profiles (networks/*.json) and the LEZ version table (networks/lez-versions.json)
// are the one place a chain or a LEZ version is named. This keeps every other copy in step.
//
//   node scripts/networks.mjs check   fails (exit 1) on anything out of step, says what and where
//   node scripts/networks.mjs use V   builds against LEZ V from now on: sets the table's `build`
//                                     to V, then does `write` (then run `cargo update -w`)
//   node scripts/networks.mjs write   rewrites the copies: the web app's networks.json and every
//                                     LEZ git tag in the Cargo manifests (then run
//                                     `cargo update -w` in each workspace whose tag moved)
//
// What it checks: each profile's fields; that every `logos-execution-zone.git` tag in a tracked
// Cargo.toml is the table's build tag (the wallet-e2e workflow pins its own sequencer tag); that gateway/public/app/
// networks.json is the profiles; that the Basecamp module's network.json is the default profile;
// and that the signer bundle's two copies are the same bytes.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(ROOT, path), "utf8");
const readJson = (path) => JSON.parse(read(path));

export const VERSIONS = readJson("networks/lez-versions.json");
export const INDEX = readJson("networks/index.json");
const BUILD_TAG = () => VERSIONS.versions[VERSIONS.build]?.tag;

const HEX32 = /^[0-9a-f]{64}$/;
const BASE58_ID = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/;

/** The problems with one profile (empty: none). */
export function profileProblems(profile, file) {
  const problems = [];
  const where = (what) => problems.push(`${file}: ${what}`);
  if (file !== `${profile.name}.json`) where(`name "${profile.name}" is not the file's name`);
  // Empty: not published yet; clients then ask the sequencer which version it runs.
  if ((profile.lez_version ?? "") !== "" && !VERSIONS.versions[profile.lez_version]) where(`lez_version "${profile.lez_version}" is not in networks/lez-versions.json`);
  if (!/^https?:\/\/\S+$/.test(profile.rpc ?? "")) where(`rpc "${profile.rpc}" is not an http(s) URL`);
  for (const key of ["channel_id", "zone_id"]) {
    const value = profile[key] ?? "";
    if (value !== "" && !HEX32.test(value)) where(`${key} must be empty or 64 lowercase hex characters`);
  }
  const programs = profile.programs ?? {};
  for (const key of ["registry", "nft", "board", "token"]) {
    const value = programs[key] ?? "";
    if (value !== "" && !BASE58_ID.test(value)) where(`programs.${key} "${value}" is not a base58 account id`);
  }
  // lez_chunk is a list: reads accept any id in it, writes go to the first (ChunkTech format v2).
  const chunk = programs.lez_chunk ?? [];
  if (!Array.isArray(chunk)) where("programs.lez_chunk must be a list of base58 account ids (the first is the one written to)");
  else for (const value of chunk) if (!BASE58_ID.test(value)) where(`programs.lez_chunk "${value}" is not a base58 account id`);
  if (Array.isArray(chunk) && new Set(chunk).size !== chunk.length) where("programs.lez_chunk lists an id twice");
  // nft_collections: the NFT programs Names lists from the start on this network (Collectibles).
  const nfts = programs.nft_collections ?? [];
  if (!Array.isArray(nfts)) where("programs.nft_collections must be a list of base58 account ids");
  else {
    for (const value of nfts) if (!BASE58_ID.test(value)) where(`programs.nft_collections "${value}" is not a base58 account id`);
    if (new Set(nfts).size !== nfts.length) where("programs.nft_collections lists an id twice");
  }
  for (const value of programs.retired_registries ?? []) if (!BASE58_ID.test(value)) where(`retired registry "${value}" is not a base58 account id`);
  if (profile.wrapped_native !== undefined && profile.wrapped_native !== null) {
    const wn = profile.wrapped_native;
    if (typeof wn !== "object" || Array.isArray(wn)) where("wrapped_native must be an object");
    else {
      for (const key of ["program", "definition"]) {
        const value = wn[key] ?? "";
        if (value !== "" && !BASE58_ID.test(value)) where(`wrapped_native.${key} "${value}" is not a base58 account id`);
      }
      if ((wn.program ?? "") !== "" && (wn.definition ?? "") === "") where("wrapped_native.definition is required when wrapped_native.program is set");
      if ((wn.definition ?? "") !== "" && (wn.program ?? "") === "") where("wrapped_native.program is required when wrapped_native.definition is set");
      if (wn.symbol !== undefined && typeof wn.symbol !== "string") where("wrapped_native.symbol must be a string");
    }
  }
  if (profile.web?.rpc !== undefined && !/^https?:\/\/\S+$/.test(profile.web.rpc)) where("web.rpc is not an http(s) URL");
  return problems;
}

export const profiles = () => INDEX.networks.map((name) => ({ file: `${name}.json`, profile: readJson(`networks/${name}.json`) }));

/** What gateway/public/app/networks.json holds: the profiles, the default and the build version. */
export function webNetworks() {
  return `${JSON.stringify({ lez_build: VERSIONS.build, default: INDEX.default, networks: profiles().map(({ profile }) => profile) }, null, 2)}\n`;
}

const tracked = (pattern) => execFileSync("git", ["ls-files", pattern], { cwd: ROOT, encoding: "utf8" }).split("\n").filter(Boolean);
const LEZ_TAG_RE = /(logos-execution-zone\.git", tag = ")(v[^"]+)(")/g;

function tagProblems() {
  const want = BUILD_TAG();
  const problems = [];
  if (!want) return [`networks/lez-versions.json: build "${VERSIONS.build}" has no entry`];
  for (const file of tracked("*Cargo.toml")) {
    for (const match of read(file).matchAll(LEZ_TAG_RE)) if (match[2] !== want) problems.push(`${file}: LEZ tag ${match[2]}, the table's build is ${want}`);
  }
  return problems;
}

/** The Basecamp module's built-in profile: the default one (its build sees only its folder). */
const MODULE_PROFILE = "basecamp-module/rust-lib/network.json";
const defaultProfileText = () => read(`networks/${INDEX.default}.json`);

function check() {
  const problems = profiles().flatMap(({ profile, file }) => profileProblems(profile, file));
  if (!INDEX.networks.includes(INDEX.default)) problems.push(`networks/index.json: default "${INDEX.default}" is not listed`);
  problems.push(...tagProblems());
  if (read("gateway/public/app/networks.json") !== webNetworks()) problems.push("gateway/public/app/networks.json is not the profiles: run `node scripts/networks.mjs write`");
  if (read(MODULE_PROFILE) !== defaultProfileText()) problems.push(`${MODULE_PROFILE} is not networks/${INDEX.default}.json: run \`node scripts/networks.mjs write\``);
  if (read("gateway/public/app/lez-tx.js") !== read("gateway/public/signer/lez-tx.js")) problems.push("gateway/public/signer/lez-tx.js differs from gateway/public/app/lez-tx.js: copy the bundle");
  return problems;
}

function write() {
  writeFileSync(join(ROOT, "gateway/public/app/networks.json"), webNetworks());
  writeFileSync(join(ROOT, MODULE_PROFILE), defaultProfileText());
  const want = BUILD_TAG();
  for (const file of tracked("*Cargo.toml")) {
    const text = read(file);
    const next = text.replace(LEZ_TAG_RE, `$1${want}$3`);
    if (next !== text) { writeFileSync(join(ROOT, file), next); console.log(`${file}: LEZ tag -> ${want} (run cargo update -w there)`); }
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const command = process.argv[2];
  if (command === "use") {
    const version = process.argv[3];
    if (!VERSIONS.versions[version]) {
      console.error(`LEZ ${version} has no entry in networks/lez-versions.json: add one first`);
      process.exit(1);
    }
    VERSIONS.build = version;
    writeFileSync(join(ROOT, "networks/lez-versions.json"), `${JSON.stringify(VERSIONS, null, 2)}\n`);
    write();
    console.log(`build = ${version}. Now re-resolve the lockfiles: cargo update -w in the repo root, wallet-tokens, tools/engine-test and gateway/app-src/vectors (the last two need lez-nft next to the repo on the same LEZ tag), rebuild the lez-tx.js bundle (gateway/app-src/lez-tx.js header), and re-pin deploy/expected-image-ids.txt for the new version.`);
  } else if (command === "write") {
    write();
  } else if (command === "check") {
    const problems = check();
    for (const problem of problems) console.error(problem);
    if (problems.length) process.exit(1);
    console.log(`networks: ${INDEX.networks.length} profiles, LEZ build ${VERSIONS.build} (${BUILD_TAG()}) everywhere`);
  } else {
    console.error("usage: node scripts/networks.mjs check|write|use <version>");
    process.exit(2);
  }
}
