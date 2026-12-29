#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Nothing published warns that the project format or the interface can change."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PUBLISHED = ["README*.md", "CHANGELOG.md", "docs/**/*.md", "crates/ui/data/help/**/*.md", "python/README*.md",
             "python/pyproject.toml", ".github/workflows/release.yml"]
# within one sentence; a dot inside a number does not end it
S = r"(?:[^.]|\.(?=\d))"
WARNINGS = [re.compile(p, re.I) for p in (
    r"\bpre-1\.0\b|\b(?:until|before) (?:version )?1\.0\b(?!\s*(?:mm|cm|m)\b)",
    r"\bmay change at any time\b",
    rf"\b(?:format|interface|API)\b{S}{{0,80}}(?<!you )\b(?:can|may|might|will) (?:still )?(?:change|break)\b",
    rf"\b(?:format|interface|API)\b{S}{{0,40}}\b(?:subject to change|not (?:yet )?stable)\b",
    rf"\bkeep an? {S}{{0,30}}\b(?:export|copy|backup)\b{S}{{0,40}}\byou care about\b",
    r"Development Status ::",
    rf"(?:format|schnittstelle|oberfläche)\b{S}{{0,80}}\b(?:kann|können) sich\b{S}{{0,40}}\bändern\b",
    rf"\b(?:formato|interfaz)\b{S}{{0,80}}\b(?:puede|pueden|podría|podrían) (?:todavía |aún )?cambiar\b",
    rf"(?:формат|интерфейс){S}{{0,80}}(?:может|могут) (?:ещё )?(?:измениться|меняться|изменяться)",
)]


def warnings(text: str) -> list[str]:
    flat = " ".join(text.split())
    return [m.group(0) for p in WARNINGS for m in p.finditer(flat)]


class NoFormatWarning(unittest.TestCase):
    def test_the_removed_sentences_are_found(self):
        for old in (
            "Pre-1.0: the project file format and the interface can still change between releases. Keep an\n"
            "IFC export of every model you care about.",
            "Everything else, in this crate or any other, may change at\nany time.",
            "Until version 1.0 of the crate API, a release may change it.",
            '"Development Status :: 4 - Beta",',
            "Das Format der Projektdatei kann sich noch ändern.",
            "El formato del proyecto puede cambiar.",
            "Формат проекта может измениться.",
            "Das Dateiformat und die Oberfläche können sich noch ändern.",
            "The file format is not yet stable.",
            "The API is subject to change.",
        ):
            self.assertTrue(warnings(old), old)

    def test_plain_facts_pass(self):
        for ok in ("Walls are snapped until 1.0 m apart.", "Export format: you can change it in the dialog."):
            self.assertEqual(warnings(ok), [], ok)

    def test_published_texts(self):
        files = [f for pattern in PUBLISHED for f in ROOT.glob(pattern)]
        self.assertGreater(len(files), 100)
        found = [f"{f.relative_to(ROOT)}: {w}" for f in files for w in warnings(f.read_text(encoding="utf-8"))]
        self.assertEqual(found, [])


if __name__ == "__main__":
    unittest.main()
