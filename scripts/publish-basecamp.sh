#!/bin/sh
# Publishes the Names app and the names module for Basecamp.
#
#   scripts/publish-basecamp.sh
#
# Builds both .lgx packages on the Mac mini (darwin-arm64), fetches the Linux
# (linux-amd64) ones from the latest successful "Basecamp packages (Linux)" run
# of this commit, merges each pair into one package for both, signs them with the
# release key, attaches them to a GitHub release of this repository
# (basecamp-v<app version>), and writes a Basecamp package repository as static
# files in gateway/public/basecamp/: logos-repo.json (what people add in
# Basecamp's package manager) and index.json (the packages, in the same format
# as logos-co/logos-modules-release). Deploy the site afterwards (cf deploy, or
# scripts/publish-cli.sh, which deploys it too).
set -eu
cd "$(dirname "$0")/.."

MINI=${MINI:-minim4}
DEV=/Volumes/exos162/logos/dev
B=$DEV/names-v5-build
KEY=${NAMES_SIGNING_KEY:-$HOME/.config/logos-names/release-signing-key}
SITE=https://logos-names.wrapit.workers.dev
REPO=jefdiesel/logos-names
OUT=dist/basecamp
[ -f "$KEY" ] || { echo "signing key not found at $KEY" >&2; exit 1; }
rm -rf "$OUT" && mkdir -p "$OUT"

# Copies survive a dropped connection: rsync resumes, and each try gives up on a stall.
copy() {
  for try in 1 2 3 4 5 6 7 8; do
    rsync -a --partial --timeout=45 "$@" && return 0
    echo "copy interrupted, retrying ($try)" >&2
    sleep 5
  done
  return 1
}

echo "== build the module and the app (on $MINI)"
rsync -a --delete --exclude target --exclude result-portable --exclude build.log --exclude logos-rust-sdk-src basecamp-module/ "$MINI:$DEV/names-module-v5/"
rsync -a --delete --exclude target --exclude result-portable --exclude build.log --exclude logos-rust-sdk-src basecamp-module/ "$MINI:$B/basecamp-module/"
rsync -a --delete --exclude result-portable --exclude build.log basecamp/ "$MINI:$B/basecamp/"
ssh "$MINI" "export PATH=/nix/var/nix/profiles/default/bin:/opt/homebrew/bin:\$PATH;
  cd $DEV/names-module-v5 && nix build '.#lgx-portable' -o result-portable > build.log 2>&1 &&
  cd $B/basecamp && nix build '.#lgx-portable' --override-input names path:$B/basecamp-module -o result-portable > build.log 2>&1"
copy "$MINI:$DEV/names-module-v5/result-portable/logos-names-module-lib.lgx" "$OUT/module.lgx"
copy "$MINI:$B/basecamp/result-portable/logos-names_ui-module.lgx" "$OUT/app.lgx"

module_version=$(tar xzOf "$OUT/module.lgx" manifest.json | python3 -c 'import sys,json;print(json.load(sys.stdin)["version"])')
app_version=$(tar xzOf "$OUT/app.lgx" manifest.json | python3 -c 'import sys,json;print(json.load(sys.stdin)["version"])')
tag=basecamp-v$app_version

echo "== the Linux packages (CI, commit $(git rev-parse --short HEAD))"
run=$(gh run list --repo "$REPO" --workflow basecamp-linux.yml --commit "$(git rev-parse HEAD)" --status success --limit 1 --json databaseId -q '.[0].databaseId')
[ -n "$run" ] || { echo "no successful Linux build of this commit: gh workflow run basecamp-linux.yml --repo $REPO, then run this again" >&2; exit 1; }
gh run download "$run" --repo "$REPO" -n basecamp-linux-x86_64 -D "$OUT/linux"
[ -f "$OUT/linux/names-$module_version-linux-x86_64.lgx" ] && [ -f "$OUT/linux/names_ui-$app_version-linux-x86_64.lgx" ] ||
  { echo "the Linux build has other versions: $(ls "$OUT/linux")" >&2; exit 1; }

echo "== merge into one package per name and sign it the Basecamp way (on $MINI)"
# lgx sign puts an Ed25519 signature over the manifest (manifest.sig, did:jwk), which
# Basecamp checks against the repository's trustedSigners. The key lives only on the
# Mini (~/.config/logos/keys/logos-names.jwk); its DID is scripts/package-signing-key.did.
DID=$(cat scripts/package-signing-key.did)
M=$DEV/merge
ssh "$MINI" "rm -rf $M/in && mkdir -p $M/in"
copy "$OUT/module.lgx" "$MINI:$M/in/names-mac.lgx"
copy "$OUT/app.lgx" "$MINI:$M/in/names_ui-mac.lgx"
copy "$OUT/linux/"*.lgx "$MINI:$M/in/"
ssh "$MINI" "cd $M && L=$DEV/lgx-merge/lgxtool/bin/lgx &&
  \$L merge in/names-mac.lgx in/names-$module_version-linux-x86_64.lgx -o in/names-$module_version.lgx -y >/dev/null &&
  \$L merge in/names_ui-mac.lgx in/names_ui-$app_version-linux-x86_64.lgx -o in/names_ui-$app_version.lgx -y >/dev/null &&
  for p in in/names-$module_version.lgx in/names_ui-$app_version.lgx; do
    \$L sign \$p --key logos-names --name LNS --url https://github.com/$REPO >/dev/null &&
    \$L verify \$p | grep -q '^Signature is valid' || exit 1
  done"
copy "$MINI:$M/in/names-$module_version.lgx" "$MINI:$M/in/names_ui-$app_version.lgx" "$OUT/"
rm -rf "$OUT/linux" "$OUT/module.lgx" "$OUT/app.lgx"

echo "== sign"
for f in "$OUT"/*.lgx; do
  ssh-keygen -Y sign -q -f "$KEY" -n logos-names-release "$f"
  shasum -a 256 "$f" | awk '{print $1}' > "$f.sha256"
done

echo "== GitHub release $tag"
notes="The Names app for Basecamp (posts, messages, pay, profile) and the names module.

Names is two packages and needs both: names_ui (the app) and names (the module that does the work).

1. Settings > Package Repositories: add $SITE/basecamp/logos-repo.json
2. Applications (not Package Manager): search names, click Names, press Install. Both packages are listed under Required and install together.
3. Install the names command line: curl -fsSL $SITE/install.sh | sh

The app requires the module at the matching version, so installing or updating Names brings it along."
gh release view "$tag" --repo "$REPO" >/dev/null 2>&1 || gh release create "$tag" --repo "$REPO" --latest=false --title "Names for Basecamp $app_version" --notes "$notes"
gh release upload "$tag" --repo "$REPO" --clobber "$OUT"/*.lgx "$OUT"/*.sig "$OUT"/*.sha256

echo "== repository index"
mkdir -p gateway/public/basecamp
python3 - "$OUT" "$tag" "$SITE" "$REPO" "$DID" <<'PY'
import hashlib, json, os, sys, tarfile, time
out, tag, site, repo, did = sys.argv[1:6]
dest = "gateway/public/basecamp"
packages = []
for file in sorted(os.listdir(out)):
    if not file.endswith(".lgx"):
        continue
    path = os.path.join(out, file)
    data = open(path, "rb").read()
    with tarfile.open(path) as archive:
        manifest = json.load(archive.extractfile("manifest.json"))
        # Basecamp approves the signer the index advertises, then refuses a download signed by anyone
        # else ("not signed as you approved it"): the entry must carry manifest.sig verbatim.
        try:
            signature = json.load(archive.extractfile("manifest.sig"))
        except KeyError:
            sys.exit(f"{file} is not signed: sign it before publishing")
        icon = None
        for member in archive.getmembers():
            if member.name.endswith("icon.png") and member.isfile():
                icon = archive.extractfile(member).read()
                break
    url = f"https://github.com/{repo}/releases/download/{tag}/{file}"
    version = {
        "releasedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "publisherRef": tag,
        "url": url,
        "urls": [url],
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "rootHash": manifest.get("hashes", {}).get("root", ""),
        "manifest": manifest,
        "signature": signature,
    }
    if icon:
        digest = hashlib.sha256(icon).hexdigest()
        open(os.path.join(dest, digest + ".png"), "wb").write(icon)
        version["icon"] = {"path": digest + ".png", "sha256": digest, "size": len(icon)}
    packages.append({"name": manifest["name"], "versions": [version]})
# Keep the packages other projects publish here (Vest, the Program Registry: scripts/basecamp-repo-add.py).
ours = {p["name"] for p in packages}
try:
    packages += [p for p in json.load(open(os.path.join(dest, "index.json")))["packages"] if p["name"] not in ours]
except FileNotFoundError:
    pass
index = {"schemaVersion": 2, "repositoryName": "logos-names",
         "generatedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "packages": packages}
json.dump(index, open(os.path.join(dest, "index.json"), "w"), indent=1)
json.dump({"schemaVersion": 1, "name": "logos-names", "displayName": "LNS",
           "description": "Names Wallet (your LNS name, LEZ wallet, messages and profile) and ChunkTech (store files on LEZ and name them), signed by LNS. Also Vest (token vesting) and the Program Registry app.",
           "homepage": f"https://github.com/{repo}", "indexUrl": f"{site}/basecamp/index.json",
           "trustedSigners": [did]}, open(os.path.join(dest, "logos-repo.json"), "w"), indent=1)
print("wrote", dest, [p["name"] for p in packages])
PY
echo "done: deploy the site to publish $SITE/basecamp/logos-repo.json"
