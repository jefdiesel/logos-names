#!/bin/sh
# Publishes the `names` command line as a release candidate, as PUBLISHING.md (step 4b) describes.
#
#   scripts/publish-cli.sh <build-commit>
#
# Run it after `scripts/publish-basecamp.sh sign <build-commit>`: the binaries are the names tool the
# signed app package bundles (qml/bundled/names-lez04, built by CI from <build-commit>), the macOS one
# from the darwin-arm64 variant and the Linux one from the linux-amd64 variant, so the CLI and the app
# are the same bytes. The man pages come from the macOS binary. Each file gets a .sha256 and a .sig
# (release key at $NAMES_SIGNING_KEY, default ~/.config/logos-names/release-signing-key; public half
# scripts/release-signing-key.pub, embedded in install.sh).
#
# The release is a pre-release `cli-<version>`, not Latest: install.sh installs Latest, which is the
# stable CLI. Promote with `gh release edit cli-<version> --prerelease=false --latest` (same files).
# This script deploys nothing: the gateway is deployed only from ~/logos/worktrees/names-release-0221/gateway.
set -eu
cd "$(dirname "$0")/.."

commit=${1:-}
[ -n "$commit" ] || { echo "usage: $0 <build-commit>" >&2; exit 2; }
commit=$(git rev-parse --verify "$commit^{commit}")
KEY=${NAMES_SIGNING_KEY:-$HOME/.config/logos-names/release-signing-key}
[ -f "$KEY" ] || { echo "signing key not found at $KEY" >&2; exit 1; }
REPO=jefdiesel/logos-names
set -- dist/basecamp/names_ui-*.lgx
[ $# -eq 1 ] && [ -f "$1" ] || { echo "no signed app package in dist/basecamp: run scripts/publish-basecamp.sh sign $commit first" >&2; exit 1; }
app=$1
DL=dist/cli
rm -rf "$DL" && mkdir -p "$DL/x"

tar xzf "$app" -C "$DL/x" variants/darwin-arm64/qml/bundled/names-lez04 variants/linux-amd64/qml/bundled/names-lez04
install -m 755 "$DL/x/variants/darwin-arm64/qml/bundled/names-lez04" "$DL/names-macos-arm64"
install -m 755 "$DL/x/variants/linux-amd64/qml/bundled/names-lez04" "$DL/names-linux-x86_64"
rm -rf "$DL/x"
case "$(uname -s)-$(uname -m)" in Darwin-arm64) ;; *) echo "run this on an Apple-silicon Mac (it runs the macOS binary)" >&2; exit 1 ;; esac
version=$("$DL/names-macos-arm64" --version | awk '{print $2}')
grep -aq "$version (LEZ" "$DL/names-linux-x86_64" || { echo "the Linux binary is not $version" >&2; exit 1; }
tag=cli-$version

echo "== man pages"
"$DL/names-macos-arm64" man "$DL/man/man1" >/dev/null
tar -C "$DL/man" -czf "$DL/names-man.tar.gz" man1
rm -rf "$DL/man"

echo "== sign"
for f in "$DL/names-macos-arm64" "$DL/names-linux-x86_64" "$DL/names-man.tar.gz"; do
  (cd "$DL" && shasum -a 256 "$(basename "$f")" > "$(basename "$f").sha256")
  ssh-keygen -Y sign -q -f "$KEY" -n logos-names-release "$f"
  echo "logos-names-release $(cat scripts/release-signing-key.pub)" > "$DL/allowed"
  ssh-keygen -Y verify -f "$DL/allowed" -I logos-names-release -n logos-names-release -s "$f.sig" < "$f" >/dev/null ||
    { echo "$f: signature does not verify" >&2; exit 1; }
done
rm -f "$DL/allowed"
cat "$DL"/*.sha256

echo "== GitHub pre-release $tag at $(git rev-parse --short "$commit")"
gh release view "$tag" --repo "$REPO" >/dev/null 2>&1 && { echo "$tag exists: a public file never changes, a fix gets a new version" >&2; exit 1; }
gh release create "$tag" --repo "$REPO" --target "$commit" --prerelease --latest=false \
  --title "names CLI $version (release candidate)" \
  --notes "The names command line $version for macOS (Apple silicon) and Linux (x86_64), with man pages; the same tool Names Wallet $version bundles. A release candidate: the plain installer still installs the stable CLI.

Install this release candidate:
curl -fsSL https://logos-names.wrapit.workers.dev/install.sh | NAMES_DOWNLOAD_BASE=https://github.com/$REPO/releases/download/$tag sh

What changed: CHANGES-$version.md." \
  "$DL"/names-macos-arm64 "$DL"/names-macos-arm64.sha256 "$DL"/names-macos-arm64.sig \
  "$DL"/names-linux-x86_64 "$DL"/names-linux-x86_64.sha256 "$DL"/names-linux-x86_64.sig \
  "$DL"/names-man.tar.gz "$DL"/names-man.tar.gz.sha256 "$DL"/names-man.tar.gz.sig
echo "done. Test: curl -fsSL https://logos-names.wrapit.workers.dev/install.sh | NAMES_DOWNLOAD_BASE=https://github.com/$REPO/releases/download/$tag NAMES_INSTALL_DIR=<empty dir> NAMES_SKIP_PROVER=1 sh"
