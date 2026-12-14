# ChunkTech

Store a file or publish a folder permanently on LEZ via `lez-chunk` (format v2) and point an LNS name at its CID.

## Components

- **`chunktech_core` v0.1.0** (`apps/chunktech/core/`, Basecamp `core` module): Rust library and `cdylib` plugin (`chunktech_core_plugin`, trait `ChunktechCoreModule`) owning file inspection, zstd auto-compression, `lez-chunk` v1/v2 Borsh instruction encoding, folder walking and `# lns-links/1` folder lists, CIDv1 encoding/decoding, `cid` text-record payload building, and the local pending-upload store (`pending.json`, mode `0600`).
- **`chunktech` v0.4.1** (`apps/chunktech/`, Basecamp `ui_qml` app, entry `qml/Main.qml`): QML UI calling `chunktech_core` for preparation and state tracking, and delegating all transaction signing to a wallet signer.

ChunkTech never touches wallet keys and can build and release independently of Names Wallet.

## What the app does

1. **Store a file on LEZ**:
   - Accepts any non-empty regular file up to **128 MiB** (`MAX_FILE_BYTES`), with automatic MIME detection by extension or an optional manual MIME override.
   - Compresses with zstd (level 19) automatically when compression saves at least **5%** (`AUTO_COMPRESS_MIN_GAIN`), splits into pieces up to **448 KiB** (`MAX_PIECE` in `lez_chunk_core`), and builds one ordered batch of `Instruction::Piece` calls followed by an `Instruction::Manifest` call with `tx_refs` patching each piece's confirmed transaction hash.
   - Default `lez-chunk` v2 program on LEZ testnet: `Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb` (legacy v1 program `G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE` is read-compatible).
2. **Publish a folder on LEZ**:
   - Walks a folder of up to **64 files** (`MAX_FOLDER_FILES`), **128 MiB** total (`MAX_FOLDER_BYTES`), **128 MiB** per file, and nesting depth **32** (`MAX_FOLDER_DEPTH`); skips dotfiles and symbolic links.
   - Uploads all file pieces and manifests in Phase 1, then builds and uploads `# lns-links/1` folder index files (`text/vnd.logos.lns-links`) deepest-first up to the root folder, marking a top-level `index.html` as `# index index.html`.
3. **Use an existing address**:
   - Accepts a `lez-chunk` CIDv1 (`z…`, multicodec `0x300c01`), `lezchunk:<64 hex>`, `0x<64 hex>`, or bare 64-character hex and normalizes it to a canonical CID.
4. **Point (or register and point) an LNS name**:
   - Optionally sets the `cid` text record on an LNS name (and clears any legacy `chunk` key) so the file or site opens at `lns://<name>` in the LNS Browser.
   - Supports binding a name before or during an upload (`pending:<upload_id>`) and passes `register_if_free: true` with `term: "1y"`.

## Requirements (module and signer)

ChunkTech requires only:

1. **`chunktech_core` (`>=0.1.0`)** — declared in `apps/chunktech/metadata.json` under `dependencies`.
2. **A Wallet API v1 signer — specifically Names Wallet** (`names` Basecamp module, declared under `optional_dependencies: ["names"]` with contract `apps/chunktech/lidl/names.lidl`, plus the `names_ui` app launched via `basecamp.apps.launch` to approve sheets):
   - Checked at runtime via `names.get_config` and `names.capabilities`: requires **LEZ testnet (`lez-0.4`)** and Wallet API v1 request kinds **`calls`** and **`set_text`** (`NEEDED_MODULE = "0.23.0"` in `qml/logic.mjs`; Names Wallet `0.23.6+` also requires prior account access for `propose_set_text`, which ChunkTech `0.4.1` establishes before proposing).
   - Methods called on `names` (`qml/Main.qml`): `get_config`, `capabilities`, `granted_accounts`, `request_access`, `propose_calls`, `propose_set_text`, `request_status`, and `cancel_request`.

## Tests

Run the JS logic and static QML/metadata checks:

```sh
node --test apps/chunktech/logic.test.mjs
```

Run the `chunktech_core` Rust unit tests (from the repository root):

```sh
cargo test -p chunktech_core
```

## Building both `.lgx` packages locally

Prerequisites: Nix with flakes enabled (optionally configured with `https://cache.nix.logos.co/public`, key `public:l4HrXgL4nw246+LBh2SOJyhz64BoGegOYLheT/iIAPU=`) and Python 3.11+ (for stdlib `tomllib` in `scripts/stage-chunktech-core.py`).

Because `logos-module-builder` copies only `apps/chunktech/core/rust-lib` into the Nix build, `chunktech_core` must first be staged in a copy outside the repository so `chunktech_core` and `lez_chunk_core` are vendored inside `rust-lib/vendor/` with workspace fields resolved:

```sh
STAGE=$(mktemp -d)
cp -R apps/chunktech/core "$STAGE/chunktech-core"
python3 scripts/stage-chunktech-core.py "$PWD" "$STAGE/chunktech-core"

# 1. Build chunktech_core as a portable .lgx
(cd "$STAGE/chunktech-core" && nix build '.#lgx-portable' --no-write-lock-file -o "$STAGE/core-portable" -L)

# 2. Build chunktech against the staged chunktech_core
(cd apps/chunktech && nix build '.#lgx-portable' --no-write-lock-file --override-input chunktech_core "path:$STAGE/chunktech-core" -o result-portable -L)
```

The built packages are emitted at `$STAGE/core-portable/*.lgx` (`chunktech_core`) and `apps/chunktech/result-portable/*.lgx` (`chunktech`).

## Installing in Basecamp

1. Make sure **Names Wallet** (`names` `>=0.23.0` and `names_ui`) is installed in Basecamp and set to **LEZ testnet (`lez-0.4`)** under **Settings → Network**.
2. Install the two `.lgx` packages for your platform (`darwin-arm64` on Apple silicon macOS, `linux-x86_64` on Linux), installing the core module before the UI app:
   - From Basecamp's **Package Manager** (local package install), install `chunktech_core-0.1.0-<platform>.lgx` first, then `chunktech-0.4.2-<platform>.lgx`; or
   - From the command line with `logosctl`:
     ```sh
     logosctl package install chunktech_core-0.1.0-<platform>.lgx -y
     logosctl package install chunktech-0.4.2-<platform>.lgx -y
     ```
3. Launch **ChunkTech** from Basecamp's Applications list. Without Names Wallet, ChunkTech shows **Names Wallet needed** with **Get Names Wallet** (opens the download page with the signed files), **Open App Manager** (with the steps to add the Names package repository, and **Copy repository address**), **Try again** and **Open Names Wallet**; Store and Point stay off until Names Wallet answers. On the first upload or name-point action, ChunkTech asks Names Wallet for account access (`request_access`) and opens `names_ui` for approval.

## CI workflow

[`.github/workflows/chunktech-packages.yml`](../../.github/workflows/chunktech-packages.yml) builds both `.lgx` packages for **macOS (`macos-15`, `darwin-arm64`)** and **Linux (`ubuntu-22.04`, `linux-x86_64`)**:

- **Triggers**: manual `workflow_dispatch`, or pushes to `chunktech-0.4.x` touching `apps/chunktech/**` or `.github/workflows/chunktech-packages.yml`.
- **Steps per platform**:
  1. Runs `node --test apps/chunktech/logic.test.mjs`.
  2. Copies `apps/chunktech/core` to `$RUNNER_TEMP/chunktech-core` and stages it with `scripts/stage-chunktech-core.py`.
  3. Installs Nix with the Logos binary cache (`https://cache.nix.logos.co/public`) and builds `chunktech_core` then `chunktech` (`nix build '.#lgx-portable'`, overriding `chunktech_core` to the staged copy).
  4. Verifies each `.lgx` contains `manifest.json` matching `name` and `version` in `metadata.json`, includes a `variants/` directory, and that `apps/chunktech/metadata.json`'s declared `chunktech_core` dependency version matches `apps/chunktech/core/metadata.json`.
  5. Names the packages `<name>-<version>-<platform>.lgx`, writes `SHA256SUMS`, and uploads one artifact per platform (`chunktech-darwin-arm64`, `chunktech-linux-x86_64`).
