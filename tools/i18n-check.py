"""Checks the English translation of the UI (crates/ui/i18n/en.tsv).

Reports texts without a translation: everything in t("…"), tf!("…"), st.notify("…") and st.fail("…") of the UI, the labels from the
model (fn label/hint) and fixed messages of the service (ApiError::…("…")) that appear as a notice.
With --all additionally text literals outside t() that look like visible text (menu items,
headings passed to helper functions) - that is a guess, not an error.

Also reports unused entries: German keys that appear as a string (or, split at " · ", in
parts) neither in the UI nor in the model nor in the service. With --remove they are deleted from
en.tsv. Placeholders `{…}` count as `{}`. When in doubt an entry stays.

Usage: python -I tools/i18n-check.py [--all] [--remove]
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI = ROOT / "crates" / "ui" / "src"
LIT = re.compile(r'"((?:[^"\\]|\\.)*)"')


def unescape(text):
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), text)


def dictionary():
    entries = {}
    for line in (ROOT / "crates" / "ui" / "i18n" / "en.tsv").read_text(encoding="utf-8").split("\n"):
        if line and not line.startswith("#") and "\t" in line:
            german, english = line.split("\t", 1)
            entries[german] = english
    return entries


def wanted():
    found = {}
    for path in sorted(UI.rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        for m in re.finditer(r'(?<![\w.])(?:t\(|tf!\()' + LIT.pattern, text):
            found.setdefault(unescape(m.group(1)), path.name)
        # Messages: st.notify("…") and st.fail("…") translate at runtime (tr), so they also need an entry.
        for m in re.finditer(r'\.(?:notify|fail)\(' + LIT.pattern + r'\)', text):
            found.setdefault(unescape(m.group(1)), path.name)
    # Help tables (page help, terms): only passed through t() when drawing.
    help_src = (UI / "help.rs").read_text(encoding="utf-8")
    for lit in LIT.findall(help_src):
        if " " in lit and not lit.startswith("pakt-") and "{" not in lit and re.search(r"[A-ZÄÖÜ]", lit):
            found.setdefault(unescape(lit), "help.rs")
    for path in sorted((ROOT / "crates" / "model" / "src").rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        for m in re.finditer(r"fn (?:label|hint)\(self\) -> &'static str \{(.*?)\n    \}", text, re.S):
            for lit in LIT.findall(m.group(1)):
                found.setdefault(unescape(lit), "model/" + path.name)
    for path in sorted((ROOT / "crates" / "server" / "src").rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        for m in re.finditer(r'ApiError::[a-z_]+\(' + LIT.pattern + r'\)', text):
            found.setdefault(unescape(m.group(1)), "server/" + path.name)
    return found


def loose():
    """Literals that look visible outside t(): capital letter or umlaut and a space."""
    found = {}
    for path in sorted(UI.rglob("*.rs")):
        if path.name in ("i18n.rs", "api.rs", "webauthn.rs"):
            continue
        text = path.read_text(encoding="utf-8")
        for m in LIT.finditer(text):
            lit = m.group(1)
            before = text[max(0, m.start() - 4):m.start()]
            if before.endswith(("t(", "tf!(")) or "{" in lit or "/" in lit:
                continue
            if " " in lit and re.search(r"[A-ZÄÖÜäöüß]", lit) and re.search(r"[a-zäöü]{3}", lit):
                found.setdefault(unescape(lit), path.name)
    return found


def placeholders_normalized(text):
    return re.sub(r"\{[^{}]*\}", "{}", text)


# Split Rust source cleanly: character literals like '"' and comments must not shift the count of quotation marks.
TOKEN = re.compile(r'''//[^\n]*|/\*.*?\*/|r(#*)"(.*?)"\1|'(?:\\.|[^\\'])'|"((?:[^"\\]|\\.)*)"''', re.S)


def string_literals(text):
    for m in TOKEN.finditer(text):
        if m.group(3) is not None:
            yield unescape(m.group(3))
        elif m.group(2) is not None:
            yield m.group(2)


def used_texts():
    """All string literals from UI, model and service, plus their parts split at " · "."""
    texts = set()
    for base in ("ui", "model", "server"):
        for path in (ROOT / "crates" / base / "src").rglob("*.rs"):
            for raw in string_literals(path.read_text(encoding="utf-8")):
                lit = placeholders_normalized(raw)
                texts.add(lit)
                texts.update(part for part in lit.split(" · "))
    # Stored texts from the migrations (seeds in SQL) count like multi-line literals.
    for path in (ROOT / "crates" / "server" / "migrations").rglob("*.sql"):
        texts.add("\n" + path.read_text(encoding="utf-8"))
    return texts


def unused(entries):
    texts = used_texts()
    templates = [text for text in texts if "{}" in text and "\n" not in text]
    result = []
    for german in entries:
        key = placeholders_normalized(german)
        parts = key.split(" · ")
        if key in texts or all(part in texts for part in parts):
            continue
        # Text in the middle of a multi-line literal (e.g. SQL that assembles display texts): keep when in doubt.
        if len(key.strip()) >= 12 and any(key.strip(" ·") in text for text in texts if "\n" in text):
            continue
        # The service inserts parts into a literal with {} (e.g. "seit {} Tagen ungenutzt ({})"): the key then matches it.
        if any(re.fullmatch(".*".join(re.escape(piece) for piece in text.split("{}")), key)
               for text in templates if len("".join(text.split("{}")).strip()) >= 6):
            continue
        # Pattern with {}: the service assembles texts from pieces (e.g. " auf Android" appended to a browser name);
        # they count as used if every fixed part is contained in some literal.
        fixed = [piece.strip(" ()·.,;:–-…") for piece in key.split("{}")]
        fixed = [piece for piece in fixed if piece]
        if "{}" in key and fixed and all(any(piece in text for text in texts) for piece in fixed):
            continue
        result.append(german)
    return result


def remove_unused(names):
    path = ROOT / "crates" / "ui" / "i18n" / "en.tsv"
    drop = set(names)
    lines = path.read_text(encoding="utf-8").split("\n")
    kept = [line for line in lines if not (line and not line.startswith("#") and "\t" in line and line.split("\t", 1)[0] in drop)]
    path.write_text("\n".join(kept), encoding="utf-8")


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    entries = dictionary()
    missing = {text: src for text, src in wanted().items() if text not in entries and re.search(r"[A-Za-zÄÖÜäöüß]{2}", text)}
    # Proper names and abbreviations stay the same
    keep = {"Pakt", "Esc", "Enter", "Active Directory", "Entra ID", "Exchange", "Exchange Online", "Microsoft", "Agent",
            "Administration", "1 min", "5 min", "Max", "Owner", "Import", "System", "Sponsor", "Status", "Ticket"}
    missing = {k: v for k, v in missing.items() if k not in keep}
    for text, src in sorted(missing.items(), key=lambda kv: kv[1]):
        print(f"missing {src:22} {text}")
    if "--all" in sys.argv:
        for text, src in sorted(loose().items(), key=lambda kv: kv[1]):
            if text not in entries and text not in keep:
                print(f"check   {src:22} {text}")
    placeholders = [(k, v) for k, v in entries.items() if k.count("{}") != v.count("{}")]
    for german, english in placeholders:
        print(f"Placeholders do not match: {german!r} -> {english!r}")
    dead = unused(entries)
    for german in dead:
        print(f"unused {german}")
    if "--remove" in sys.argv and dead:
        remove_unused(dead)
        print(f"{len(dead)} unused entries removed from en.tsv.")
    print(f"{len(entries)} translations, {len(missing)} missing, {len(dead)} unused.")
    return 1 if missing or placeholders else 0


if __name__ == "__main__":
    sys.exit(main())
