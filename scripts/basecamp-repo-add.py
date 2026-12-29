#!/usr/bin/env python3
"""Add or replace packages from another project in the Names Basecamp repository.

    scripts/basecamp-repo-add.py --repo jefdiesel/vest --tag vest-module-0.10.2 \
        vesting_ui-0.11.1.lgx vesting-0.10.2.lgx

Each file must be a merged, signed .lgx (lgx merge, then lgx sign with the LNS key), already
uploaded to the GitHub release <repo>@<tag> under the same file name. It writes the entries into
gateway/public/basecamp/index.json the way publish-basecamp.sh does (manifest, rootHash, sha256,
manifest.sig verbatim, icon), replacing a package of the same name and keeping every other one.
The previous index is copied to gateway/index-backups/ first. Deploy the site afterwards.
"""
import argparse, hashlib, json, os, shutil, sys, tarfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEST = os.path.join(ROOT, "gateway", "public", "basecamp")
BACKUPS = os.path.join(ROOT, "gateway", "index-backups")


def entry(path, repo, tag, one_platform=False):
    data = open(path, "rb").read()
    with tarfile.open(path) as archive:
        manifest = json.load(archive.extractfile("manifest.json"))
        try:
            signature = json.load(archive.extractfile("manifest.sig"))
        except KeyError:
            sys.exit(f"{path} is not signed: sign it before publishing")
        icon = None
        for member in archive.getmembers():
            if member.name.endswith("icon.png") and member.isfile():
                icon = archive.extractfile(member).read()
                break
    variants = sorted(k for k in manifest.get("hashes", {}) if k.startswith("variants/"))
    if len(variants) < 2 and not one_platform:
        sys.exit(f"{path} holds {variants}: merge the platform packages first (lgx merge)")
    url = f"https://github.com/{repo}/releases/download/{tag}/{os.path.basename(path)}"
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
        open(os.path.join(DEST, digest + ".png"), "wb").write(icon)
        version["icon"] = {"path": digest + ".png", "sha256": digest, "size": len(icon)}
    return manifest["name"], version


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", required=True, help="GitHub owner/repo holding the release")
    ap.add_argument("--tag", required=True, help="the release tag the files are on")
    ap.add_argument("--one-platform", action="store_true", help="the package is made for one platform only, on purpose")
    ap.add_argument("files", nargs="+")
    a = ap.parse_args()
    index_path = os.path.join(DEST, "index.json")
    index = json.load(open(index_path))
    trusted = json.load(open(os.path.join(DEST, "logos-repo.json"))).get("trustedSigners", [])
    os.makedirs(BACKUPS, exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    shutil.copy(index_path, os.path.join(BACKUPS, f"index.json.prev-{stamp}"))
    for path in a.files:
        name, version = entry(path, a.repo, a.tag, a.one_platform)
        if version["signature"].get("did") not in trusted:
            sys.exit(f"{path} is signed by a key this repository doesn't trust")
        index["packages"] = [p for p in index["packages"] if p["name"] != name] + [{"name": name, "versions": [version]}]
        print(f"{name} {version['manifest']['version']} sha256 {version['sha256'][:16]} root {version['rootHash'][:16]}")
    index["generatedAt"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    json.dump(index, open(index_path, "w"), indent=1)
    print("index:", [p["name"] for p in index["packages"]], f"(previous copy: index-backups/index.json.prev-{stamp})")


if __name__ == "__main__":
    main()
