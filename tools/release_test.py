"""Tests for tools/release.py (standard library only): python3 -I tools/release_test.py"""
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import release  # noqa: E402

CHANGELOG = """# Änderungen an Pakt

## Unveröffentlicht

- Noch nicht freigegeben.

## 1.3.0-rc.1 – 2026-12-20 (Vorschau)

- Vorschau.

## 1.2.0 – 2026-12-09 (Sicherheitsupdate, unterstützt bis 2031-12-09)

- Stabil, erster Punkt.
  Fortsetzung.
- Stabil, zweiter Punkt.

## Hinweise

- Gehört zu keiner Version.

## 1.1.0 – 2026-12-07 (unterstützt bis 2031-12-07)

- Älter.
"""


ENGLISH = """# Version history

## Unreleased

- Not released yet.

## 1.0.1 – 2026-12-20 (security update, supported until 2031-12-15)

- Fix.

## 1.0.0 – 2026-12-15 (supported until 2031-12-15)

- First public release.
"""


class EnglishChangelogTest(unittest.TestCase):
    def test_release_metadata_matches_in_both_languages(self):
        def metadata(filename):
            entries = release.parse_changelog(TOOLS.parent / filename)
            self.assertTrue(entries, filename)
            return [{key: value for key, value in entry.items() if key != "notes"} for entry in entries]

        self.assertEqual(metadata("CHANGELOG.md"), metadata("CHANGELOG.de.md"))

    def test_english_markers(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "CHANGELOG.md"
            path.write_text(ENGLISH, encoding="utf-8")
            versions = {v["version"]: v for v in release.parse_changelog(path)}
        self.assertEqual(list(versions), ["1.0.1", "1.0.0"])
        self.assertTrue(versions["1.0.1"]["security"])
        self.assertEqual(versions["1.0.1"]["supported_until"], "2031-12-15")
        self.assertFalse(versions["1.0.0"]["security"])
        self.assertEqual(versions["1.0.0"]["channel"], "stable")


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.changelog = Path(self.dir.name) / "CHANGELOG.md"
        self.changelog.write_text(CHANGELOG, encoding="utf-8")

    def tearDown(self):
        self.dir.cleanup()

    def test_only_version_sections(self):
        versions = release.parse_changelog(self.changelog)
        self.assertEqual([v["version"] for v in versions], ["1.3.0-rc.1", "1.2.0", "1.1.0"])

    def test_other_heading_ends_section(self):
        by_version = {v["version"]: v for v in release.parse_changelog(self.changelog)}
        self.assertEqual(by_version["1.2.0"]["notes"], ["Stabil, erster Punkt. Fortsetzung.", "Stabil, zweiter Punkt."])
        self.assertTrue(by_version["1.2.0"]["security"])
        self.assertEqual(by_version["1.2.0"]["supported_until"], "2031-12-09")
        self.assertEqual(by_version["1.3.0-rc.1"]["channel"], "preview")

    def test_feed_with_unreleased(self):
        out = Path(self.dir.name) / "update.json"
        result = subprocess.run(
            [sys.executable, "-I", str(TOOLS / "release.py"), "feed", str(self.changelog), "1.2.0", str(out)],
            capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        feed = json.loads(out.read_text(encoding="utf-8"))
        self.assertEqual(feed["channels"]["stable"], "1.2.0")
        self.assertEqual(feed["channels"]["preview"], "1.3.0-rc.1")


if __name__ == "__main__":
    unittest.main()
