#!/bin/sh
# Publishes the Names app (names_ui) and the names module for Basecamp, as PUBLISHING.md describes.
#
#   scripts/publish-basecamp.sh sign <build-commit>
#   scripts/publish-basecamp.sh publish <build-commit>
#
# sign: downloads the macOS and Linux packages that GitHub CI built from <build-commit>
# ("Basecamp packages (macOS)" and "(Linux)"), merges each pair into one package for both
# platforms on the Mac mini, signs it the Basecamp way (lgx sign, manifest.sig) and checks the
# signer, then makes the release signature (.sig, SSH key), .sha256 and SHA256SUMS.txt in
# dist/basecamp/. It stops there: test exactly these files on a test copy before publishing.
#
# publish: checks the files in dist/basecamp/ again, puts them (and nothing else) on the GitHub
# pre-release names-<version> tagged at <build-commit>, and writes the package repository
# (index.json with each package's manifest.sig; logos-repo.json is only checked) into the gateway that is
# deployed, keeping the previous index.json beside it for a rollback. Deploy afterwards.
set -eu
cd "$(dirname "$0")/.."

step=${1:-}
commit=${2:-}
case "$step" in sign|publish) ;; *) echo "usage: $0 sign|publish <build-commit>" >&2; exit 2 ;; esac
[ -n "$commit" ] || { echo "usage: $0 $step <build-commit>" >&2; exit 2; }
commit=$(git rev-parse --verify "$commit^{commit}")

MINI=${MINI:-minim4}
DEV=/Volumes/exos162/logos/dev
KEY=${NAMES_SIGNING_KEY:-$HOME/.config/logos-names/release-signing-key}
PUB=scripts/release-signing-key.pub
DID=$(cat scripts/package-signing-key.did)
SITE=https://logos-names.wrapit.workers.dev
REPO=jefdiesel/logos-names
# The only place the package repository is deployed from (it holds mcp.js, which is not in git).
GATEWAY=${NAMES_GATEWAY:-$HOME/logos/worktrees/names-release-0221/gateway}
OUT=dist/basecamp

# The packages must be what CI built from the build commit: later commits may touch only
# scripts and docs.
changed=$(git diff --name-only "$commit" HEAD -- . ':!scripts' ':!*.md' ':!docs')
[ -z "$changed" ] || { printf 'files other than scripts and docs changed since %s:\n%s\n' "$commit" "$changed" >&2; exit 1; }

# Copies survive a dropped connection: rsync resumes, and each try gives up on a stall.
copy() {
  for try in 1 2 3 4 5 6 7 8; do
    rsync -a --partial --timeout=45 "$@" && return 0
    echo "copy interrupted, retrying ($try)" >&2
    sleep 5
  done
  return 1
}

version_of() { tar xzOf "$1" manifest.json | python3 -c 'import sys,json;print(json.load(sys.stdin)["version"])'; }

# Checks one signed file: Basecamp signature by our DID, release signature, sha256.
check() {
  f=$1
  tar xzOf "$f" manifest.sig | python3 -c 'import sys,json
s=json.load(sys.stdin)
sys.exit(0 if s.get("did")==sys.argv[1] else "manifest.sig is not by our package signing key")' "$DID" ||
    { echo "$f: not signed by $DID" >&2; exit 1; }
  allowed=$(mktemp)
  echo "logos-names-release $(cat "$PUB")" > "$allowed"
  ssh-keygen -Y verify -f "$allowed" -I logos-names-release -n logos-names-release -s "$f.sig" < "$f" >/dev/null ||
    { rm -f "$allowed"; echo "$f: release signature does not verify" >&2; exit 1; }
  rm -f "$allowed"
  [ "$(shasum -a 256 "$f" | awk '{print $1}')" = "$(cat "$f.sha256")" ] || { echo "$f: sha256 differs" >&2; exit 1; }
}

if [ "$step" = sign ]; then
  [ -f "$KEY" ] || { echo "signing key not found at $KEY" >&2; exit 1; }
  rm -rf "$OUT" && mkdir -p "$OUT/in"

  echo "== CI packages of $(git rev-parse --short "$commit")"
  for wf in basecamp-mac.yml:basecamp-darwin-arm64 basecamp-linux.yml:basecamp-linux-x86_64; do
    # MAC_LGX_DIR: Mac packages built from the build commit by the same steps on our own Mac
    # (when GitHub gives the Mac run no runner), with their SHA256SUMS.txt.
    if [ "${wf#*:}" = basecamp-darwin-arm64 ] && [ -n "${MAC_LGX_DIR:-}" ]; then
      (cd "$MAC_LGX_DIR" && shasum -a 256 -c SHA256SUMS.txt >/dev/null) || { echo "$MAC_LGX_DIR: SHA256SUMS.txt does not match" >&2; exit 1; }
      cp "$MAC_LGX_DIR"/*-darwin-arm64.lgx "$OUT/in/"
      echo "macOS packages from $MAC_LGX_DIR"
      continue
    fi
    run=$(gh run list --repo "$REPO" --workflow "${wf%%:*}" --commit "$commit" --status success --limit 1 --json databaseId -q '.[0].databaseId')
    [ -n "$run" ] || { echo "no successful ${wf%%:*} run of $commit: gh workflow run ${wf%%:*} --repo $REPO --ref <branch>" >&2; exit 1; }
    gh run download "$run" --repo "$REPO" -n "${wf#*:}" -D "$OUT/dl/${wf#*:}"
    (cd "$OUT/dl/${wf#*:}" && shasum -a 256 -c SHA256SUMS.txt >/dev/null) || { echo "${wf#*:}: SHA256SUMS.txt does not match" >&2; exit 1; }
    mv "$OUT/dl/${wf#*:}"/*.lgx "$OUT/in/"
  done
  rm -rf "$OUT/dl"
  mac_module=$(ls "$OUT"/in/names-*-darwin-arm64.lgx) mac_app=$(ls "$OUT"/in/names_ui-*-darwin-arm64.lgx)
  module_version=$(version_of "$mac_module") app_version=$(version_of "$mac_app")
  [ "$module_version" = "$app_version" ] || { echo "module $module_version and app $app_version differ" >&2; exit 1; }
  v=$module_version
  for f in "$OUT/in/names-$v-linux-x86_64.lgx" "$OUT/in/names_ui-$v-linux-x86_64.lgx"; do
    [ -f "$f" ] && [ "$(version_of "$f")" = "$v" ] || { echo "the Linux build is not $v: $(ls "$OUT/in")" >&2; exit 1; }
  done

  echo "== merge into one package per name and sign it the Basecamp way (on $MINI)"
  # lgx sign puts an Ed25519 signature over the manifest (manifest.sig, did:jwk), which Basecamp
  # checks against the repository's trustedSigners. The key lives only on the Mini
  # (~/.config/logos/keys/logos-names.jwk); its DID is scripts/package-signing-key.did.
  M=$DEV/merge
  ssh "$MINI" "rm -rf $M/in && mkdir -p $M/in"
  copy "$OUT"/in/*.lgx "$MINI:$M/in/"
  ssh "$MINI" "cd $M/in && L=$DEV/lgx-merge/lgxtool/bin/lgx &&
    for n in names names_ui; do
      \$L merge \$n-$v-darwin-arm64.lgx \$n-$v-linux-x86_64.lgx -o \$n-$v.lgx -y >/dev/null &&
      \$L sign \$n-$v.lgx --key logos-names --name LNS --url https://github.com/$REPO >/dev/null &&
      \$L verify \$n-$v.lgx | grep -q '^Signature is valid' || exit 1
    done"
  copy "$MINI:$M/in/names-$v.lgx" "$MINI:$M/in/names_ui-$v.lgx" "$OUT/"
  rm -rf "$OUT/in"

  echo "== release signature and hashes"
  for f in "$OUT/names-$v.lgx" "$OUT/names_ui-$v.lgx"; do
    ssh-keygen -Y sign -q -f "$KEY" -n logos-names-release "$f"
    shasum -a 256 "$f" | awk '{print $1}' > "$f.sha256"
    check "$f"
  done
  (cd "$OUT" && shasum -a 256 "names-$v.lgx" "names_ui-$v.lgx" > SHA256SUMS.txt && cat SHA256SUMS.txt)
  echo "signed $v in $OUT. Test these files on a test copy, then: $0 publish $commit"
  exit 0
fi

# publish
set -- "$OUT"/names-*.lgx
[ $# -eq 1 ] && [ -f "$1" ] || { echo "run $0 sign $commit first" >&2; exit 1; }
v=$(version_of "$1")
for f in "$OUT/names-$v.lgx" "$OUT/names_ui-$v.lgx"; do check "$f"; done
(cd "$OUT" && shasum -c SHA256SUMS.txt >/dev/null) || { echo "SHA256SUMS.txt does not match" >&2; exit 1; }
tag=names-$v
[ -f "CHANGES-$v.md" ] || { echo "CHANGES-$v.md is missing (it is the release notes)" >&2; exit 1; }
[ -d "$GATEWAY/public/basecamp" ] || { echo "no gateway at $GATEWAY" >&2; exit 1; }

echo "== GitHub pre-release $tag at $(git rev-parse --short "$commit")"
files="$OUT/names-$v.lgx $OUT/names-$v.lgx.sig $OUT/names-$v.lgx.sha256 $OUT/names_ui-$v.lgx $OUT/names_ui-$v.lgx.sig $OUT/names_ui-$v.lgx.sha256 $OUT/SHA256SUMS.txt"
if gh release view "$tag" --repo "$REPO" >/dev/null 2>&1; then
  # A public file never changes: refuse to overwrite one with other bytes.
  for f in $files; do
    b=$(basename "$f")
    if gh release view "$tag" --repo "$REPO" --json assets -q '.assets[].name' | grep -qx "$b"; then
      echo "$tag already has $b: a fix gets a new version number" >&2; exit 1
    fi
  done
  gh release upload "$tag" --repo "$REPO" $files
else
  notes=$(mktemp)
  { echo "Install names-$v.lgx (the module), then names_ui-$v.lgx (the app): one file each for Apple-silicon Macs and Linux, both signed by LNS. Or add the package repository $SITE/basecamp/logos-repo.json in Basecamp and install Names Wallet from there."
    echo; sed 1d "CHANGES-$v.md"; } > "$notes"
  gh release create "$tag" --repo "$REPO" --target "$commit" --prerelease --latest=false \
    --title "Names Wallet $v (Basecamp)" --notes-file "$notes" $files
  rm -f "$notes"
fi

echo "== package repository in $GATEWAY/public/basecamp"
dest=$GATEWAY/public/basecamp
mkdir -p "$GATEWAY/index-backups"   # outside public/, so it is not served
cp "$dest/index.json" "$GATEWAY/index-backups/index.json.prev-$(date -u +%Y%m%d-%H%M%S)"
python3 - "$OUT" "$tag" "$SITE" "$REPO" "$DID" "$dest" "$v" <<'PY'
import hashlib, json, os, sys, tarfile, time
out, tag, site, repo, did, dest, v = sys.argv[1:8]
packages = []
for file in (f"names-{v}.lgx", f"names_ui-{v}.lgx"):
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
        if signature.get("did") != did:
            sys.exit(f"{file} is signed by {signature.get('did')}, not the trusted signer")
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
# Keep the other packages this repository serves (ChunkTech, added by scripts/basecamp-repo-add.py).
ours = {p["name"] for p in packages}
others = [p for p in json.load(open(os.path.join(dest, "index.json"))).get("packages", []) if p["name"] not in ours]
index = {"schemaVersion": 2, "repositoryName": "logos-names",
         "generatedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "packages": packages + others}
json.dump(index, open(os.path.join(dest, "index.json"), "w"), indent=2)
# logos-repo.json (what people add in Basecamp) is left alone: its trusted signer must stay ours.
repo_file = json.load(open(os.path.join(dest, "logos-repo.json")))
if repo_file.get("trustedSigners") != [did]:
    sys.exit("logos-repo.json does not trust exactly our package signing key")
print("wrote", dest, [p["name"] for p in packages])
PY
echo "done. Deploy: cd $GATEWAY && ~/.nvm/versions/node/v24.11.1/bin/cf deploy"
echo "rollback: copy the newest $GATEWAY/index-backups/index.json.prev-* to public/basecamp/index.json and deploy again"
