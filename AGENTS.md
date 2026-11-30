# AGENTS.md: logos-names

Latest version: https://github.com/jefdiesel/logos-names

## Networks and LEZ versions: one place

Every chain and every LEZ version is named in `networks/` and nowhere else. A new chain or a
new LEZ release is a settings change there, not a code change.

| File | What it holds |
|---|---|
| `networks/lez-versions.json` | The LEZ version table. One entry per release: its git `tag` and `commit`, whether signatures cover the zone (`signs_zone`), the RPC method that names the zone (`zone_rpc`), and every domain prefix we write by hand. `build` is the version the Rust crates are built against. |
| `networks/index.json` | The profile names and the `default` one. |
| `networks/<name>.json` | A network profile: `name`, `lez_version` (empty = not published; asked of the sequencer), `rpc`, `channel_id`, `zone_id` (empty = not pinned), `programs` (`registry`, `nft`, `board`, `token`, `retired_registries`), and for the web app `web` (`rpc`, `label`, `note`, `faucet`). |

Committed `build`: **0.4.0** (the version the pinned image ids in
`deploy/expected-image-ids.txt` were built with). v0.4.1 is in the table and verified: `node
scripts/networks.mjs use 0.4.1` builds and passes the same tests. No chain runs v0.4.1 yet and
the official testnet's version is unannounced, so neither is "the target": pick at deploy time.

Profiles today: `lez-testnet` (default; the official chain: version, channel, zone and new
program ids stay empty until Logos publishes them), `names-test`, `local` (rehearsal chain,
127.0.0.1:3940).

### Who reads them

- **names CLI** (`cli/src/network.rs`): `--network <name|file.json>` or `LOGOS_NAMES_NETWORK`;
  a name is read from `~/.config/logos-names/networks/<name>.json` first (no rebuild), else
  the built-in copy. `--rpc`/`LOGOS_NAMES_RPC` and `--program`/`LOGOS_NAMES_PROGRAM` still win
  for one command; `LOGOS_NAMES_ZONE_ID` pins a zone for any sequencer, while a profile's
  `zone_id` holds only for the profile's own `rpc` (an added zone's sequencer, given with
  `--rpc`, may be another chain). Known limit: with `--program` and no `--rpc` the wallet's own
  config picks the sequencer and no pin is checked. A profile naming another LEZ version than
  the build is refused.
- **Basecamp module** (`basecamp-module/rust-lib/src/network.rs`): `rust-lib/network.json` is
  a copy of the default profile (the module build sees only its folder);
  `~/.config/logos-names/networks/<name>.json` replaces it. Saved settings still win.
- **Web app** (`gateway/public/app/networks.json`, generated): the chain choices, registry,
  board and faucet. Edit it on the server to change chains; no rebuild. The signer page takes
  `lezVersion`/`zoneId` in its request.
- **Deploy kit** (`deploy/params.toml` `[network]`: `rpc_url`, `expected_channel_id`,
  `lez_version`, `expected_zone_id`): `deploy.sh` checks the chain (`lib.py network-check`) and
  writes `deploy/state/network.json` (a profile of the deployed chain) after the deploy.

### The zone rule (LEZ v0.4.1 on, PR #1168)

Every signature covers the zone. The zone is the profile's `zone_id` if pinned, else the
sequencer's `getZoneId`. Pinned and served both present and different: refused with a plain
error, nothing signed or sent. Same rule in Rust (`network::choose_zone`), JavaScript
(`lez-tx.js` `chooseZone`/`signingNetwork`) and Python (`deploy/lib.py choose_zone`).
A profile with an empty `lez_version`: the web signer and the deploy kit ask the sequencer
(it answers `getZoneId` = the table's newest zone-signing version; "method not found" = the
newest without); the CLI uses its build version.

### Commands

```
node scripts/networks.mjs check
```
Fails on anything out of step: profile fields, every `logos-execution-zone.git` tag in a
Cargo.toml against the table's `build` (the wallet-e2e workflow pins its own sequencer tag), the generated
`networks.json`, the module's `network.json`, the two signer bundle copies. Also run by
`deploy/test-dry-run.sh`.

```
node scripts/networks.mjs write
```
Regenerates those copies from `networks/`.

```
node scripts/networks.mjs use 0.4.1
```
Builds against another LEZ version from now on: sets `build`, rewrites every tag. Then: `cargo
update -w` in the root, `wallet-tokens`, `tools/engine-test`, `gateway/app-src/vectors` (the
last two need `../lez-nft` on the same LEZ tag), rebuild the `lez-tx.js` bundle, and re-pin
`deploy/expected-image-ids.txt`.

### Adding a LEZ version

1. Diff the release's domain prefixes against the last one (grep `b"/LEE/` and `b"/LEZ/`) and
   the signing code (`transaction_message.rs`, `message.rs`, `witness_set.rs`).
2. Add one entry to `networks/lez-versions.json`.
3. If the signing rule itself changed (not only a prefix), teach `hashWithKeys` in
   `gateway/app-src/lez-tx.js` and add the `cfg` in the Rust crates (`build.rs` sets
   `cfg(lez_signs_zone)` from the table's `build`).
4. `node scripts/networks.mjs use <version>`, re-resolve the lockfiles, `cargo check`.
5. Generate `gateway/app-src/vectors/vectors-<version>.json` with that build
   (`cargo run --release -- gen`), rebuild the bundle, run the JS tests: they check every
   version of the table against its own vectors.
6. Rebuild the guests reproducibly and re-pin the image ids (RUNBOOK section 1): every LEZ tag
   changes them, even with our code unchanged.

## Building

Never on a small internal disk: a build machine with room, or Colab; Docker guest
builds on GitHub Actions (`.github/workflows/lns-repro-images.yml`, a `repro/**` branch).

## JS tests

```
node --test gateway/public/app/lez-tx.test.mjs gateway/public/app/claims.test.mjs resolver/names.test.js
```

The `lez-tx.js` bundle: see the header of `gateway/app-src/lez-tx.js` (rolldown 1.2.12,
`@noble/*` 2.4.0); copy it to `gateway/public/signer/lez-tx.js`.
