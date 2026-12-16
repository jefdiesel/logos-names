# Publishing a release

How a Names Wallet release goes from a tested commit to people's Basecamps. The same steps apply to
ChunkTech, Vest and every other Basecamp package we ship; only the names and the release tag change
(see "Other apps" at the end).

## The rules

1. **The bytes you test are the bytes you publish.** Test the signed, merged files, installed the
   way users install them (through the package repository). Never test unsigned per-platform files
   and then publish something else.
2. **One signed file per package per version.** One `.lgx` covers macOS and Linux (merged). It goes on
   one GitHub release, the site and the package repository: the same bytes, the same sha256. Never
   upload unsigned or per-platform `.lgx` files anywhere.
3. **Once a file is public, its bytes never change.** A fix gets a new version number.
4. **Stable never rebuilds.** Promotion changes two fields in `releases.json`, nothing else.
5. **The real Basecamps (MacBook and Mini) get it only on Jef's go**, both at the same time.

## 1. Freeze the commit

- Bump the version everywhere it lives (app `metadata.json`, module manifest, the names tool) and
  write `CHANGES-<version>.md`: what changed, as features, plus **Known limits**.
- Unit tests pass (tool, module, app) and `CI` is green on the commit.
- Run both package workflows on that exact commit:

```sh
gh workflow run basecamp-mac.yml -R jefdiesel/logos-names --ref <branch>
```

```sh
gh workflow run basecamp-linux.yml -R jefdiesel/logos-names --ref <branch>
```

- Write down the build commit. Later commits may only touch scripts or docs; check with
  `git diff --stat <build-commit>..HEAD` before you publish from a later HEAD.

## 2. Merge and sign (on the Mini)

`scripts/publish-basecamp.sh sign <build-commit>` does all of step 2 and stops.
If GitHub gives the macOS run no runner, build the Mac packages from the same commit on our own Apple-silicon Mac with the workflow's steps (0.24.2: `~/logos-build/mac-0242/build.sh` on the mbp, without `pipefail`), put them with their `SHA256SUMS.txt` in a folder and run `MAC_LGX_DIR=<folder> scripts/publish-basecamp.sh sign <build-commit>`; the Linux packages still come from CI. By hand:

The package signing key lives only on the Mini. For each package (`names`, `names_ui`):

- Download both CI artifacts (`basecamp-darwin-arm64`, `basecamp-linux-x86_64`) with
  `gh run download <run> -R jefdiesel/logos-names -n <artifact>`.
- Check that each manifest says the version you are releasing.
- Merge the Mac and Linux files into one file, sign it, verify it
  (`L=/Volumes/exos162/logos/dev/lgx-merge/lgxtool/bin/lgx`):

```sh
$L merge names-mac.lgx names-<v>-linux-x86_64.lgx -o names-<v>.lgx -y
```

```sh
$L sign names-<v>.lgx --key logos-names --name LNS --url https://github.com/jefdiesel/logos-names
```

```sh
$L verify names-<v>.lgx
```

- `lgx verify` must say `Signature is valid` and the signer DID must equal the one in
  `scripts/package-signing-key.did` (the repository's only `trustedSigners` entry).
- Make the release signature and hash with the SSH release key
  (`~/.config/logos-names/release-signing-key`):

```sh
ssh-keygen -Y sign -q -f ~/.config/logos-names/release-signing-key -n logos-names-release names-<v>.lgx
```

```sh
shasum -a 256 names-<v>.lgx | awk '{print $1}' > names-<v>.lgx.sha256
```

- Check `.sig` with `ssh-keygen -Y verify` against `scripts/release-signing-key.pub`, and write
  `SHA256SUMS.txt` for the two `.lgx` files.

## 3. Test the signed files

Run the test round on a **test copy** (never a real Basecamp) with the files from step 2.

- On-chain steps first, every result to `results.jsonl`; a stuck step never blocks the rest.
- Guard before and after: the real Basecamp's pid and the real names tool's sha are unchanged.
- Update the coverage board afterwards: `~/logos/nameswallet-site/tools/coverage/`
  (`coverage.json`, then `build.py`).
- A failure means fix, new build, new version number if anything was already public, start again
  at step 1.

## 4. Publish on GitHub

`scripts/publish-basecamp.sh publish <build-commit>` does step 4 and writes step 5's `index.json`
into the gateway (keeping the previous one in `gateway/index-backups/`); then deploy.

- Key scan before any push (no keys, passwords or personal data in the diff).
- One pre-release, tag `names-<v>` at the build commit, holding **only**:
  `names-<v>.lgx`, `names_ui-<v>.lgx`, their `.sig` and `.sha256`, and `SHA256SUMS.txt`.
- No second `basecamp-v<v>` release.
- Release notes, in this order: what's new (features), install order (module, then app; both
  signed by LNS), Known limits.

## 4b. The names command line

The CLI ships with every Names release (Jef, 2026-12-13), built from the same commit, so `names
--version` and the tool inside the module say the same version.

- `scripts/publish-cli.sh <build-commit>` (after `publish-basecamp.sh sign`): both binaries are the
  tool the signed app package bundles (`qml/bundled/names-lez04`, macOS from the darwin-arm64
  variant, Linux from the linux-amd64 variant, built by CI on Ubuntu 22.04), so the CLI and the app
  are the same bytes. Man pages come from the macOS binary. It deploys nothing.
- Each binary and `names-man.tar.gz` gets a `.sha256` and an SSH `.sig` (release key).
- `install.sh` installs the release marked **Latest**, which is the stable CLI. So an RC is a
  **pre-release** `cli-<v>`, not Latest. Test it the way RC users install it:

```sh
curl -fsSL https://logos-names.wrapit.workers.dev/install.sh | NAMES_DOWNLOAD_BASE=https://github.com/jefdiesel/logos-names/releases/download/cli-<v> sh
```

- Promotion to stable: `gh release edit cli-<v> --prerelease=false --latest` (same files).
- `releases.json`: a new `rc` entry for the `names-cli` component.

## 5. Publish the package repository

Basecamp approves the signer the index advertises, then refuses a download signed by anyone else
("… is not signed as you approved it"). So every `versions[]` entry must carry the package's
`manifest.sig` **verbatim** as `signature` (format: logos-co/logos-modules-release-tool
`docs/catalog-format.md` §5).

- Write `gateway/public/basecamp/index.json`: each package's url (the `names-<v>` release),
  `size`, `sha256`, `manifest` and `signature`. `scripts/publish-basecamp.sh` writes this part and
  refuses unsigned files.
- Keep a copy of the previous `index.json`. **Rollback = deploy that copy again.**
- Deploy **only** from `~/logos/worktrees/names-release-0221/gateway` (it holds `mcp.js`, which is
  not in git):

```sh
cd ~/logos/worktrees/names-release-0221/gateway && ~/.nvm/versions/node/v24.11.1/bin/cf deploy
```

- Copy the deployed `index.json` (and any new icon `.png`) into `gateway/public/basecamp/` on the
  release branch and commit it, so every checkout holds the live, signed index. A deploy from a
  checkout with an old index would bring back "not signed as you approved it".
- Check live: `https://logos-names.wrapit.workers.dev/basecamp/index.json` has the new version,
  each entry has a `signature` whose `did` is the trusted signer, and the sha256 values equal the
  release files.

## 6. Test from the outside

What a user gets, not what we have on disk:

- Download each file fresh from the GitHub release and from the site link: `shasum -c
  SHA256SUMS.txt` passes, `ssh-keygen -Y verify` passes, sha equals the index.
- On a fresh test copy that has the **previous** version and our repository added: upgrade through
  Package Manager. No "not signed as you approved it"; the installed plugin's sha equals the one in
  the signed file.
- On a fresh test copy **without** Names: install through App Manager / Package Manager from our
  repository. Same checks.
- Scripts (on the Mini, `/Volumes/exos162/logos/basecamp-041-upgrade/`, test copies on port 3871):
  `repoinstall.sh <tag>` (fresh install), `repotest.sh <tag>` (upgrade from Names 0.20.4),
  `repoup.sh <tag> <module.lgx> <app.lgx>` (install the given files, then upgrade from the
  repository; use it with the previous release's files). They drive Package Manager with
  `pm-install.mjs` (`--local`, `--install`, `--upgrade`).

## 7. Git

- Tag at the build commit (step 4 did this).
- Move `main` to the release, **fast-forward only, never force**. If `main` has moved on, merge it
  into the release branch first.
- The repository shows the new features: `CHANGES-<v>.md`, a `## Release <v>` section in AGENTS.md
  (build commit, packages, what was tested), README if a feature list changed.

## 8. nameswallet.app

In `~/logos/nameswallet-site`:

- `releases/releases.json`: a new `rc` entry at the top of the component, `notes` written as the
  features it adds (they become the version log on the product page), `files` = the signed files
  and their sha256. How-to and checks: `releases/README.md`.

```sh
node tools/releases/build.mjs
```

```sh
node --test tools/releases/build.test.mjs
```

- `/basecamp/` download section: the two signed files and their hashes; mark new features with
  `<span class="rel-badge rel-badge-new">New in x.y.z</span>` (remove the previous version's badges).
- **Front page** (`site/index.html`): it is not generated. It names versions by hand (the download
  card, "What runs where" table, the status paragraph). Find every mention:

```sh
grep -rn "<old-version>" site --include=*.html
```

- Coverage board updated (step 3).
- Then:

```sh
node tools/version-assets.mjs --check
```

```sh
~/.nvm/versions/node/v24.11.1/bin/cf deploy
```

- Check live: the download links return 200 with the right size, the front page and `/basecamp/`
  show the new version, `/releases/` lists it. Commit and push the site.

## 9. Install and tell people

- Real Basecamps: only on Jef's go, MacBook and Mini at the same time, through the package
  repository. Never quit a real Basecamp without his go.
- Add a change-log line to `~/logos/NAMES-STACK.md`.
- Tell testers: in App Manager press **Reload** so Basecamp fetches the new index, then install or
  upgrade.

## Stable

After at least 48 hours on both Basecamps, the NAMES-STACK.md check passed and no open blocker, the release
owner proposes it and Jef approves. Change `"channel": "rc"` to `"stable"` and set `"promoted"` in
`releases.json`, rebuild the page, deploy. Never rebuild, re-sign or re-upload the files.

## Other apps

Same steps. Tags: `chunktech-<v>` (ChunkTech app and `chunktech_core`), `vest-<v>`, and so on, each
with only its signed files. An app that should install from our repository needs its own entries in
`index.json` with their `signature`.

## Known gaps

- The Linux halves of the packages and the Linux CLI are built and checked by CI, but our test
  rounds run only on macOS test copies; nothing here runs them on Linux.
- The two Mac test copy kits (`basecamp-kit-mac`, its `chunkv2` copy) live only on the Mini.
