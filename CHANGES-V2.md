# Names writes (and reads) ChunkTech format v2

Branch `chunk-v2-write` (from Names 0.20.1, e2403433). Nothing pushed, no version bump, no lgx, nothing
installed, no chain writes. Read-only `getTransaction` calls saved the live v2 file as a fixture.

**Status: NOT BUILT YET when this was written.** The Rust code has not been compiled. The tests run on the
Mac mini in `screen -S chunkv2-names-tests`; results are in
`/Volumes/exos162/logos/neon-build-pc/chunkv2-names/tests.log` (ends `DONE exit=<code>`). JS tests passed
on the MacBook (below). Expect compile fixes before this is usable.

## Commits

1. `lez_chunk_core`: the reference v2 core (`zone-study/chunk-v2/core/src/lib.rs` @ 7d0dd45) plus Names'
   own CID code and tests. Manifest v2 (`encoding`, `original_size`), pieces up to 458,752 in v2, zstd
   compress/decompress (capped at `original_size`) behind a host-only `zstd` feature (zstd 0.14). Only
   `cli` turns it on. v2 `vectors.json` copied. All v1 behaviour unchanged.
2. Networks: `programs.lez_chunk` is a list in `networks/*.json`. Testnet: `Gh1q…CRVb` (v2) first,
   `G6P3…mCHE` (v1) second; `[]` elsewhere. `scripts/networks.mjs` validates the list. `write` regenerated
   `gateway/public/app/networks.json` and `basecamp-module/rust-lib/network.json`; `check` passes.
   - The CLI (`network.rs`) and the module (`profile.rs`) read a list, or one string from older user
     profiles.
   - `get_config` keeps `lez_chunk` (the write program) and adds `lez_chunk_programs`.
   - `LEZ_CHUNK_PROGRAM` replaces the list with one program.
3. `names chunk` (`cli/src/chunk.rs`):
   - `put --compress auto|on|off`: auto uses zstd when it saves at least 5%. Manifest v1 when raw with
     pieces of at most 64 KiB, v2 otherwise. Writes go to the first program.
   - Manifest pre-flight before any piece is sent.
   - `--dry-run` simulates piece 0 for both forms and gives the fee for each (stored bytes + 473 tx
     overhead at `base_fee_stor`, plus cycles at `base_fee_exec`).
   - The balance guard uses that estimate (×1.25), replacing the flat 3M per piece.
   - Pieces above 64 KiB send fewer at once, and their unchecked cycles scale with size.
   - The resume state records its program, and a mismatch is refused.
   - JSON events keep their fields. `total_size` and `sha256` stay the original file's. They add
     `stored_size`, `compressed`, `encoding`, `version` and `program`.
   - `get`/`verify` read v1 and v2 from any listed program; pieces must come from the manifest's program.
   - `fetch` takes a `TxSource`, so tests replay saved transactions.
4. Module: `propose_store_file` runs `names chunk put --dry-run --json` (at most 20 s).
   - The request carries the stored `pieces`, the simulated fee, `stored_size`, `compressed` and
     `compress_note`, and `app_view` passes them to the app.
   - Without a plan, the sheet shows the uncompressed pieces and "up to about N × 2.8M LEZ".
   - Approve compares `raw_pieces`.
   - Folders: the fee is labelled "up to about" (a known limit: no per-file plan).
5. ChunkTech: the pending line adds "compressed: X → Y", and the file line adds "compressed to Y", both
   from the module's reply. Nothing extra shows with an older module. `estimateForSize` is labelled as an
   upper bound. No BigInt. `Main.qml` changed in one line.
6. `AGENTS.md`: ChunkTech v2 section.

## Tests added

- core: the reference's v2 tests (vectors, zip bomb, v2 rules, 448 KiB cap, lean entry point), plus
  Names' CID tests.
- cli:
  - v2 put plan with compression (round trip, v2 layout, fee lower);
  - v1 still written for a small incompressible file (exact v1 byte length), and v2 for raw pieces over
    64 KiB;
  - the 5% rule;
  - in-flight and cycle scaling;
  - resume state program pin;
  - `--compress` parse;
  - **the live v2 file** (`cli/tests/fixtures/chunk-v2-live-site-text.json`, manifest `e72135d0…`, CID
    `zz3MgqSM5AzPQ…Dipc7`, 748,544 bytes, SHA-256 6ef034f7…d9da), read through `fetch`. It is refused
    when only the v1 program is listed.
- module: plan parsing, request with and without a plan (or a stale one), and the end-to-end
  `store_file` test with a fake dry run.
- JS: `compressNote`, `fileSummaryLine`, and the compressed pending line.

## Commands and results

MacBook (passed):
- `node apps/chunktech/logic.test.mjs`: ALL PASS (42)
- `node basecamp/logic.test.mjs`: ALL PASS
- `node --test gateway/public/app/lez-tx.test.mjs gateway/public/app/claims.test.mjs`: 55/55
- `node scripts/networks.mjs check`: ok

Mini (`/Volumes/exos162/logos/neon-build-pc/chunkv2-names/run-tests.sh`; **results pending, see
tests.log**):
- JS again
- ChunkTech QML render (`render-chunktech.py` there; 3 scenes, needs 0 problems)
- `cargo test --offline -p lez_chunk_core`
- `cargo test --offline --release -p names_cli --features local-prove`
- `cargo tree -e normal -i zstd --workspace` (no guest crate may appear)
- module `cargo test --offline --locked --lib`
- `cargo build --release -p names_cli --bin names` (binary: `target/release/names`)

The root `Cargo.lock` gains zstd 0.14.5, zstd-safe 8.4.0 and zstd-sys 2.2.0. The script saves the
resolved lock as `Cargo.lock.updated` next to the log: **copy it into the repo and commit it**.

## What's left

- Fix whatever the Mini build finds, then commit the updated `Cargo.lock`.
- Version bump, lgx, install on MacBook + Mini (same time), and the live upload test (owner).
- Readers outside this repo can't read v2 or the new program until they are updated: LNS Browser,
  gateway `lezchunk.mjs`, Android, and S3. Update `NAMES-STACK.md` Shared constants (lez-chunk program
  is now a list: Gh1q…CRVb, G6P3…mCHE). Change-log line: "Names chunk-v2-write: names CLI + module write
  ChunkTech v2 (zstd, manifest v2) to Gh1q…CRVb; read v1+v2 from both programs."
- Not exercised live: the pre-flight, the dry-run fee and v2 `put` (no chain writes allowed).
- Names Wallet's own approval sheet doesn't show `compress_note` yet (its fee and pieces are right).
  Folder progress counts uncompressed pieces overall.
- Linux: the module crate gains no dependency, and zstd is only in the CLI.
