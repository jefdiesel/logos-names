#!/usr/bin/env python3
"""Add or replace packages in the Basecamp package repository's index.json.

    python3 -I scripts/basecamp-repo-add.py <basecamp dir> <release tag> <file.lgx>...

<basecamp dir> holds index.json and logos-repo.json (the gateway's public/basecamp,
or a copy of it for a test). Each .lgx must be the exact file attached to the GitHub
release <release tag> of jefdiesel/logos-names and must be signed by the one key that
logos-repo.json trusts. Its entry carries manifest.json and manifest.sig verbatim, as
Basecamp requires. Other packages in index.json are kept as they are.
"""
import hashlib, json, os, sys, tarfile, time

REPO = "jefdiesel/logos-names"

if len(sys.argv) < 4:
    sys.exit(__doc__)
dest, tag, files = sys.argv[1], sys.argv[2], sys.argv[3:]
repo_file = json.load(open(os.path.join(dest, "logos-repo.json")))
signers = repo_file.get("trustedSigners") or []
if len(signers) != 1:
    sys.exit("logos-repo.json must trust exactly one signer")
did = signers[0]
index_path = os.path.join(dest, "index.json")
index = json.load(open(index_path))

added = []
for path in files:
    file = os.path.basename(path)
    data = open(path, "rb").read()
    with tarfile.open(path) as archive:
        manifest = json.load(archive.extractfile("manifest.json"))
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
    url = f"https://github.com/{REPO}/releases/download/{tag}/{file}"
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
    name = manifest["name"]
    index["packages"] = [p for p in index["packages"] if p["name"] != name]
    index["packages"].append({"name": name, "versions": [version]})
    added.append(f"{name} {manifest['version']}")

index["generatedAt"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
json.dump(index, open(index_path, "w"), indent=2)
print("index.json now has:", ", ".join(f"{p['name']} {p['versions'][0]['manifest']['version']}" for p in index["packages"]))
