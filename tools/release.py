"""Helpers for tools/supply-chain.sh; runs in the container (python:3.13-alpine), needs only the standard library.

  release.py feed <CHANGELOG.md> <version> <output update.json> [--feed <old update.json>] [--registry <name>]
      Update feed from CHANGELOG.md: sections '## <version> – <date> (security update)' with items '- ...'.
      Pre-releases (e.g. 1.0.0-rc.1) or 'preview' go into the channel 'preview', everything else into 'stable'.
  release.py bundle <project folder> <output .zip>
      Everything the server needs without source code: deploy/ and the backup files.
  release.py installer <project folder> <output> --base-url URL [--cosign-pub FILE]
      Loader pakt-installer.sh: template deploy/pakt-installer.sh with download address, public key
      (default deploy/cosign.pub, another file for tests only) and embedded deploy/installer-lib.sh.
"""
import argparse
import json
import re
import sys
import zipfile
from pathlib import Path

# Only version headings start a section. Other headings such as '## Unreleased' end the section.
HEADING = re.compile(r"^## (\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)(?: – (\S+))?(.*)$")
# Accept both English and legacy German release markers.
UNTIL = re.compile(r"(?:supported until|unterstützt bis) (\d{4}-\d{2}-\d{2})", re.I)


def parse_changelog(path):
    versions, current = [], None
    for line in Path(path).read_text(encoding="utf-8-sig").splitlines():
        match = HEADING.match(line)
        if match:
            name, date, rest = match.group(1), match.group(2) or "", match.group(3) or ""
            until = UNTIL.search(rest)
            preview = "-" in name or re.search("preview|vorschau", rest, re.I) is not None
            current = {"version": name, "date": date, "security": re.search("security|sicherheit", rest, re.I) is not None,
                       "channel": "preview" if preview else "stable", "supported_until": until.group(1) if until else "",
                       "notes": []}
            versions.append(current)
        elif line.startswith("## "):
            current = None
        elif current and line.startswith("- ") and line[2:].strip():
            current["notes"].append(line[2:].strip())
        elif current and re.match(r"^  \S", line) and current["notes"]:
            current["notes"][-1] += " " + line.strip()
    return versions


def version_key(version):
    """Sort version numbers numerically and place previews before the final release."""
    core, _, pre = str(version).partition("-")
    numbers = ".".join(f"{int(part):06d}" for part in (core + ".0.0.0").split(".")[:3])
    if pre:
        return numbers + "-" + re.sub(r"\d+", lambda m: m.group(0).rjust(6, "0"), pre)
    return numbers + "~"


def newest(entries):
    return max(entries, key=lambda v: version_key(v["version"]), default=None)


def feed(args):
    versions = parse_changelog(args.changelog)
    latest = next((v for v in versions if v["version"] == args.version), None)
    if not latest:
        sys.exit(f"CHANGELOG.md has no section for {args.version}.")
    if not latest["supported_until"] and latest["channel"] == "stable":
        sys.exit(f"CHANGELOG.md needs 'supported until YYYY-MM-DD' for {args.version}.")
    if args.feed:
        # Versions from the previous feed that are not in the CHANGELOG here (security updates of older series).
        known = {v["version"] for v in versions}
        old = json.loads(Path(args.feed).read_text(encoding="utf-8-sig"))
        versions += [v for v in old.get("versions", []) if v.get("version") not in known]
    stable = newest([v for v in versions if v.get("channel") != "preview"])
    preview = newest([v for v in versions if v.get("channel") == "preview"])
    channels = {}
    if stable:
        channels["stable"] = stable["version"]
    if preview:
        channels["preview"] = preview["version"]
    # 'latest' stays the newest stable version: installations before 0.3 know no channels.
    top = stable or latest
    result = {"latest": top["version"], "channels": channels, "url": f"{args.registry}:{top['version']}" if args.registry else "",
              "security": bool(top.get("security")), "versions": versions}
    Path(args.output).write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    # For supply-chain.sh: channel of this version and newest stable version (moving tags in the registry).
    print(latest["channel"], top["version"])


def bundle(args):
    root = Path(args.root)
    files = [f"deploy/{name}" for name in ("compose.yaml", "Caddyfile", ".env.example", "update.sh", "server-setup.sh", "installer-lib.sh", "cosign.pub")]
    files += ["deploy/tls/.keep"]
    files += ["tools/postgres-init.sh", "tools/Dockerfile.backup", "tools/backup.sh", "tools/restore-db.sh"]
    # Licence text, licences of the third-party components and the guides.
    files += [name for name in ("LICENSE", "THIRD-PARTY-LICENSES.txt") if (root / name).exists()]
    docs = ("operations.md", "releases.md", "agent.md", "security.md", "retention.md")
    files += [f"docs/{name}" for name in docs] + [f"docs/de/{name}" for name in docs]
    with zipfile.ZipFile(args.output, "w", zipfile.ZIP_DEFLATED) as archive:
        for name in files:
            info = zipfile.ZipInfo.from_file(root / name, name)
            # Scripts stay executable on Linux after unpacking.
            info.external_attr = (0o755 if name.endswith(".sh") else 0o644) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            data = (root / name).read_bytes()
            # Preset the address of the update feed: then Pakt shows by itself at the operator when there is an update.
            if name == "deploy/.env.example" and args.feed_url:
                data = data.replace(b"\nPAKT_UPDATE_FEED=\n", f"\nPAKT_UPDATE_FEED={args.feed_url}\n".encode())
            archive.writestr(info, data)


def installer(args):
    root = Path(args.root)
    base = args.base_url.rstrip("/")
    if not re.fullmatch(r"https?://[A-Za-z0-9._:\[\]-]+(/[A-Za-z0-9._~/-]*)?", base):
        sys.exit("--base-url: expected http(s)://host[:port][/path] without special characters.")
    for path in (args.feed_path, args.dl_path):
        if not re.fullmatch(r"/[A-Za-z0-9._~/-]*", path):
            sys.exit("Path: expected /... without special characters.")
    pub = Path(args.cosign_pub or root / "deploy" / "cosign.pub").read_text(encoding="utf-8").strip()
    if "BEGIN PUBLIC KEY" not in pub or "@@" in pub:
        sys.exit("No public key in PEM format.")
    lib = (root / "deploy" / "installer-lib.sh").read_text(encoding="utf-8").splitlines()
    # The directive on line 1 only applies to the file itself; the template carries its own.
    if lib and lib[0].startswith("# shellcheck shell="):
        lib = lib[1:]
    text = (root / "deploy" / "pakt-installer.sh").read_text(encoding="utf-8")
    text = text.replace("# @@LIB@@", "\n".join(lib)).replace("@@BASE_URL@@", base).replace("@@FEED_PATH@@", args.feed_path).replace("@@DL_PATH@@", args.dl_path).replace("@@COSIGN_PUB@@", pub)
    out = Path(args.output)
    out.write_text(text, encoding="utf-8")
    out.chmod(0o755)


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    f = sub.add_parser("feed")
    f.add_argument("changelog")
    f.add_argument("version")
    f.add_argument("output")
    f.add_argument("--feed")
    f.add_argument("--registry")
    b = sub.add_parser("bundle")
    b.add_argument("root")
    b.add_argument("output")
    b.add_argument("--feed-url", default="", help="Address of update.json, preset in deploy/.env.example")
    i = sub.add_parser("installer")
    i.add_argument("root")
    i.add_argument("output")
    i.add_argument("--base-url", required=True, help="Base address of the downloads (without path to files)")
    i.add_argument("--feed-path", default="/updates/pakt/update.json", help="Path of update.json under the base address")
    i.add_argument("--dl-path", default="/download/", help="Path of the release files under the base address (with / at the end)")
    i.add_argument("--cosign-pub", default="", help="for tests only; default deploy/cosign.pub")
    args = parser.parse_args()
    {"feed": feed, "bundle": bundle, "installer": installer}[args.command](args)


if __name__ == "__main__":
    main()
