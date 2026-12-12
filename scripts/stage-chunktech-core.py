#!/usr/bin/env python3
"""Make apps/chunktech/core/rust-lib self-contained for the Basecamp package build.

logos-module-builder copies only the module's `rust-lib` crate into the nix build, so the path
dependencies it has in the repo (`chunktech_core` at `..`, which uses `lez_chunk_core` at the repo
root, which inherits version, edition and dependencies from the root workspace) are not there.

Run on a COPY of apps/chunktech/core (never on the repo itself):

    scripts/stage-chunktech-core.py <repo root> <copy of apps/chunktech/core>

It puts `vendor/chunktech_core` and `vendor/lez_chunk_core` inside the copy's rust-lib, writes the
inherited workspace values into lez_chunk_core's manifest, and points rust-lib at the vendored
copies. The sources are copied unchanged; rust-lib/Cargo.lock already lists every dependency.
"""
import re
import shutil
import sys
import tomllib
from pathlib import Path


def toml_value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, str):
        return '"' + v.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{k} = {toml_value(x)}" for k, x in v.items()) + " }"
    return str(v)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    repo, core = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    if core == (repo / "apps/chunktech/core").resolve():
        sys.exit("refusing to stage the repo's own apps/chunktech/core: pass a copy")
    ws = tomllib.loads((repo / "Cargo.toml").read_text())["workspace"]
    pkg, deps = ws.get("package", {}), ws.get("dependencies", {})

    vendor = core / "rust-lib" / "vendor"
    shutil.rmtree(vendor, ignore_errors=True)
    vendor.mkdir(parents=True)

    # chunktech_core: the crate at core/ (manifest + src), pointed at the vendored lez_chunk_core.
    cc = vendor / "chunktech_core"
    cc.mkdir()
    shutil.copytree(core / "src", cc / "src")
    m = (core / "Cargo.toml").read_text()
    m, n = re.subn(r'(lez_chunk_core\s*=\s*\{\s*path\s*=\s*)"[^"]*"', r'\1"../lez_chunk_core"', m)
    if n != 1:
        sys.exit("chunktech_core/Cargo.toml: expected one lez_chunk_core path dependency")
    if "workspace" in m:
        sys.exit("chunktech_core/Cargo.toml inherits from a workspace: resolve it here first")
    (cc / "Cargo.toml").write_text(m)

    # lez_chunk_core: sources unchanged; `x.workspace = true` lines replaced by the root values.
    lc = vendor / "lez_chunk_core"
    lc.mkdir()
    shutil.copytree(repo / "lez_chunk_core" / "src", lc / "src")
    out, section = [], None
    for line in (repo / "lez_chunk_core" / "Cargo.toml").read_text().splitlines():
        s = re.match(r"^\[([^\]]+)\]", line)
        if s:
            section = s.group(1)
        if section == "dev-dependencies" or (s and section == "dev-dependencies"):
            continue  # tests only; the package build never needs them
        w = re.match(r"^([A-Za-z0-9_-]+)\.workspace\s*=\s*true\s*$", line)
        if w:
            key = w.group(1)
            table = pkg if section == "package" else deps
            if key not in table:
                sys.exit(f"lez_chunk_core: {section}.{key} not in the root workspace")
            line = f"{key} = {toml_value(table[key])}"
        if "workspace" in line:
            sys.exit(f"lez_chunk_core/Cargo.toml: unhandled workspace line: {line}")
        out.append(line)
    (lc / "Cargo.toml").write_text("\n".join(out) + "\n")

    # rust-lib: use the vendored chunktech_core.
    rl = core / "rust-lib" / "Cargo.toml"
    m = rl.read_text()
    m, n = re.subn(r'(chunktech_core\s*=\s*\{\s*path\s*=\s*)"\.\."', r'\1"vendor/chunktech_core"', m)
    if n != 1:
        sys.exit("rust-lib/Cargo.toml: expected chunktech_core = { path = \"..\" }")
    rl.write_text(m)
    print(f"staged {vendor} (chunktech_core + lez_chunk_core)")


if __name__ == "__main__":
    main()
