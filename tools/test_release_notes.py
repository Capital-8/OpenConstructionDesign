# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Tests of tools/release_notes.py and of the README download part: python tools/test_release_notes.py"""
import re
import tempfile
import unittest
from pathlib import Path

import name_lint
import release_notes as r
import release_ready
from test_no_format_warning import warnings

ROOT = Path(__file__).resolve().parent.parent
LOG = "# Changelog\n\n## 1.7.0 (2027-01-01)\n\n### New\n- Roofs.\n\n## 1.6.1 (2026-12-03)\n\n- Walls.\n"


class ReleaseNotes(unittest.TestCase):
    def test_changes_of_the_tagged_version_only(self):
        text = r.notes("v1.7.0", LOG)
        self.assertIn("- Roofs.", text)
        self.assertNotIn("- Walls.", text)

    def test_every_packaged_file_is_named(self):
        self.assertEqual(sorted(end for end, _ in r.ROWS), sorted(release_ready.REQUIRED_FILES))
        flow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        for end in ["windows-x64.zip", "linux-x64.tar.gz", "linux-arm64-beta.tar.gz"]:
            self.assertIn(f"$name-{end}", flow)
        text = r.notes("v2.1.3", LOG)
        for end, _ in r.ROWS:
            self.assertIn(f"`{r.asset_name('v2.1.3', end)}`", text)

    def test_names_are_those_of_a_real_release(self):
        assets = [r.asset_name("v2.1.3", end) for end, _ in r.ROWS]
        self.assertIn("OpenConstructionDesign-2.1.3-windows-x64-setup.exe", assets)
        self.assertIn("OpenConstructionDesign-v2.1.3-windows-x64.zip", assets)
        r.notes("v2.1.3", LOG, assets)

    def test_the_appimage_and_the_start_without_fuse_are_named(self):
        # the page is written before the builds, so the line stands whether or not the file arrives
        text = r.files_table("v2.1.5")
        for part in (".AppImage", "--appimage-extract-and-run", "-appimage-runtime-sources.tar.gz"):
            self.assertIn(part, text)

    def test_a_missing_file_is_an_error(self):
        assets = [r.asset_name("v2.1.3", end) for end, _ in r.ROWS if end != "-setup.exe"]
        with self.assertRaisesRegex(SystemExit, "setup.exe"):
            r.notes("v2.1.3", LOG, assets)

    def test_the_installer_and_the_disk_images_come_first(self):
        table = r.files_table("v2.1.3")
        order = [table.index(x) for x in ("-setup.exe`", "-windows-x64.zip`", "-arm64-beta.dmg`", "-arm64-beta.tar.gz`")]
        self.assertEqual(order, sorted(order))
        self.assertNotIn("No installation and", table)

    def test_warning_help_is_there(self):
        text = r.notes("v1.6.1", LOG)
        for part in ["Run anyway", "com.apple.quarantine", "SHA-256", "glibc 2.35", "leave the protection"]:
            self.assertIn(part, text)

    def test_preview_tag_says_test_build_and_takes_its_version(self):
        text = r.notes("v1.7.0-preview.3", LOG)
        self.assertTrue(text.startswith("Test build"))
        self.assertIn("- Roofs.", text)

    def test_unknown_version_has_no_empty_heading(self):
        self.assertNotIn("What is new", r.notes("v9.9.9", LOG))

    def test_the_release_workflow_uses_it(self):
        flow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertIn('python3 tools/release_notes.py "$TAG" > notes.md', flow)

    SAMPLE = {
        "en": ["Roofs: Faster roofs.", "Walls: Better walls."],
        "de": ["Dächer: Schnellere Dächer.", "Wände: Bessere Wände."],
        "es": ["Cubiertas: Cubiertas más rápidas.", "Muros: Mejores muros."],
    }

    def texts(self, by_lang):
        """A folder of news as the start screen has them."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        for lang, rows in by_lang.items():
            d = Path(tmp.name) / lang
            d.mkdir()
            text = "# News\n\n## 9.0.0\n" + "".join(f"- {x}\n" for x in rows) + "\n## 8.0.0\n- Old\n"
            (d / "whats_new.md").write_text(text, encoding="utf-8")
        return Path(tmp.name)

    def test_the_sample_the_program_is_tested_with_is_what_this_script_writes(self):
        log = "## 9.0.0\n\n- Roofs: Faster roofs.\n- Walls: Better walls.\n"
        kept = ROOT / "crates/app/testdata/release_notes_local.md"
        self.assertEqual(r.notes("v9.0.0", log, texts=self.texts(self.SAMPLE)), kept.read_text(encoding="utf-8"))

    def test_the_translated_news_are_hidden_and_stand_before_the_list(self):
        text = r.notes("v2.1.5", (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"))
        a, b = text.index("<!-- ocd-news 1\n"), text.index("\n-->\n")
        self.assertLess(b, text.index("\n## What is new\n"))
        block = text[a:b]
        self.assertEqual(re.findall(r"^\[(.+)\]$", block, re.M), ["ar", "de", "es", "ja", "ru"])
        self.assertNotIn("--", block[4:])
        self.assertNotRegex(block[4:], "[<>]")
        self.assertEqual(text.count("<!--"), 1)
        for part in re.split(r"^\[.+\]\n", block, flags=re.M)[1:]:
            rows = part.strip().splitlines()
            self.assertTrue(1 <= len(rows) <= r.LINES)
            self.assertLessEqual(len("\n".join(rows)), r.LIST_MAX)
            for x in rows:
                self.assertTrue(x.startswith("- ") and len(x) <= r.LINE_MAX + 2, x)

    def test_no_news_no_block(self):
        self.assertEqual(r.local_block("9.0.0", self.texts({"en": ["Roofs."]})), "")
        self.assertEqual(r.local_block("7.7.7", self.texts(self.SAMPLE)), "")

    def test_a_line_cannot_end_the_comment_or_carry_markup(self):
        block = r.local_block("9.0.0", self.texts({"de": ["Dach --> <b>neu</b>"]}))
        self.assertEqual(block, "<!-- ocd-news 1\n[de]\n- Dach – bneu/b\n-->")

    def test_a_long_line_loses_whole_sentences_then_words(self):
        self.assertEqual(r.news_line("A: " + "wort " * 20 + "eins. " + "wort " * 20 + "zwei."), "A: " + "wort " * 20 + "eins.")
        cut = r.news_line("wort " * 60)
        self.assertTrue(cut.endswith("wort…") and len(cut) <= r.LINE_MAX, cut)

    def test_a_text_too_long_for_github_or_the_program_is_an_error(self):
        self.assertEqual(r.fits("ä" * 1000), "ä" * 1000)
        with self.assertRaisesRegex(SystemExit, "125000"):
            r.fits("a" * 125_001)
        with self.assertRaisesRegex(SystemExit, "answer"):
            r.fits("ж" * 40_000)
        source = (ROOT / "crates/app/src/update.rs").read_text(encoding="utf-8")
        self.assertIn("const MAX_BODY: u64 = 256 * 1024;", source)
        self.assertLessEqual(r.REPLY_MAX * 2, 256 * 1024)

    def test_the_whole_text_names_nothing_forbidden(self):
        text = r.notes("v2.1.5", (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"))
        exact, prefix = name_lint.load_terms()
        self.assertEqual([x for x in text.splitlines() if name_lint.hits_in_line(x, exact, prefix)], [])
        self.assertEqual(warnings(text), [])

    def test_the_readme_offers_every_package(self):
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        for platform, files in (
            ("**Windows** x64", ("-windows-x64-setup.exe", "-windows-x64.zip")),
            ("**macOS** ", (".dmg", ".tar.gz")),
            ("**Linux** x64", (".tar.gz",)),
            ("**Linux** ARM64", (".tar.gz",)),
        ):
            rows = [x for x in readme.splitlines() if x.startswith("| " + platform)]
            self.assertEqual(len(rows), 1, platform)
            for name in files:
                self.assertIn(name, rows[0])
        self.assertIn("(https://github.com/datadrivenconstruction/OpenConstructionDesign/releases/latest)", readme)

    def test_the_readme_names_no_file_size(self):
        """A size goes stale with every release; the release page shows the real one."""
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        lines = [x for x in readme.splitlines() if re.search(r"releases/latest|images/download-|setup\.exe|\.dmg|\.tar\.gz", x)]
        for x in lines:
            self.assertIsNone(re.search(r"\d+\s*MB", x), x)


if __name__ == "__main__":
    unittest.main()
