#!/usr/bin/env python3
"""Collect the licences of Pakt's third-party components: writes THIRD-PARTY-LICENSES.txt in the project folder.

MIT, Apache-2.0, BSD and the like only allow redistribution with the licence text and copyright notice. The file goes
into the installation package and the image (/app/THIRD-PARTY-LICENSES.txt). Regenerate before every release:

  tools/third-party-licenses.py            writes THIRD-PARTY-LICENSES.txt
  tools/third-party-licenses.py --check    exit 1 if the file does not match Cargo.lock (for CI)

Needs cargo (dependencies from `cargo metadata`, licence texts from the sources in the cargo cache) and only the
Python standard library. The crates of server and UI are covered (x86_64, aarch64, wasm32),
without crates that only serve for testing or building.
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGETS = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "wasm32-unknown-unknown"]
LICENSE_NAMES = ("license", "licence", "copying", "notice", "copyright", "unlicense")
FONTS = ROOT / "crates" / "ui" / "fonts" / "LICENSES.md"
# Standard text of the MIT licence for crates that do not ship their licence file (copyright holder from Cargo.toml).
MIT_TEXT = """Copyright (c) {holders}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of
the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO
THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def runtime_packages():
    """Map package IDs to crates included in the server or UI."""
    packages, wanted = {}, set()
    for target in TARGETS:
        meta = json.loads(subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=ROOT, check=True, capture_output=True, text=True).stdout)
        workspace = set(meta["workspace_members"])
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        for p in meta["packages"]:
            packages[p["id"]] = p
        # Follow runtime dependencies from each workspace crate. Skip build and test dependencies.
        todo = list(workspace)
        seen = set()
        while todo:
            current = todo.pop()
            if current in seen:
                continue
            seen.add(current)
            for dep in nodes[current]["deps"]:
                if any(k["kind"] is None for k in dep["dep_kinds"]):
                    todo.append(dep["pkg"])
        wanted |= seen - workspace
    return [packages[i] for i in wanted]


def license_texts(package):
    folder = Path(package["manifest_path"]).parent
    files = []
    for path in sorted(folder.iterdir()):
        if path.is_file() and path.name.lower().startswith(LICENSE_NAMES):
            files.append(path)
    if package.get("license_file"):
        extra = folder / package["license_file"]
        if extra.is_file() and extra not in files:
            files.append(extra)
    return [(f.name, f.read_text(encoding="utf-8", errors="replace").strip()) for f in files]


def render():
    packages = sorted(runtime_packages(), key=lambda p: (p["name"], p["version"]))
    out = [
        "Pakt – licences of third-party components",
        "==========================================",
        "",
        "Pakt itself is licensed under the GNU Affero General Public License, version 3 (AGPL-3.0, see LICENSE).",
        "Pakt contains the following third-party components,",
        "each under its own licence. Generated from Cargo.lock by tools/third-party-licenses.py.",
        "The container images also contain Debian packages (licences in the image under /usr/share/doc);",
        "PostgreSQL and Caddy run in their vendors' unmodified images.",
        "",
        "Overview",
        "--------",
    ]
    missing = []
    for p in packages:
        out.append(f"{p['name']} {p['version']}  –  {p.get('license') or 'see licence file'}")
    out += ["", "Fonts", "-----", FONTS.read_text(encoding="utf-8").strip() if FONTS.exists() else "(missing)", ""]
    out += ["Licence texts", "-------------"]
    for p in packages:
        texts = license_texts(p)
        out += ["", "=" * 100, f"{p['name']} {p['version']}  ({p.get('license') or 'see below'})",
                p.get("repository") or "", "=" * 100]
        if not texts:
            licence = p.get("license") or ""
            holders = ", ".join(a.split("<")[0].strip() for a in p.get("authors") or []) or f"the {p['name']} authors"
            if "MIT" in licence.replace("(", " ").split():
                texts = [("MIT (standard text, no licence file in the package)", MIT_TEXT.format(holders=holders))]
            else:
                missing.append(f"{p['name']} {p['version']}")
                out.append(f"No licence file in the package; licence according to Cargo.toml: {licence}. "
                           "The standard text of this licence applies (https://spdx.org/licenses/).")
        for name, text in texts:
            out += ["", f"--- {name} ---", text]
    return "\n".join(out) + "\n", missing


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", dest="check", action="store_true")
    args = parser.parse_args()
    text, missing = render()
    target = ROOT / "THIRD-PARTY-LICENSES.txt"
    if args.check:
        if not target.exists() or target.read_text(encoding="utf-8") != text:
            sys.exit("THIRD-PARTY-LICENSES.txt does not match Cargo.lock: run tools/third-party-licenses.py.")
        print("THIRD-PARTY-LICENSES.txt is up to date.")
        return
    target.write_text(text, encoding="utf-8")
    print(f"{target.relative_to(ROOT)}: {text.count(chr(10))} lines")
    if missing:
        print("Without a licence file in the package (the standard SPDX text applies): " + ", ".join(missing))


if __name__ == "__main__":
    main()
