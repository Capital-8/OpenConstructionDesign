# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""CITATION.cff must name the version in Cargo.toml and the date of its CHANGELOG.md section."""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent


def read(name):
    return (ROOT / name).read_text(encoding="utf-8")


def find(pattern, text):
    m = re.search(pattern, text, re.M)
    return m.group(1) if m else None


class Citation(unittest.TestCase):
    def setUp(self):
        self.version = find(r'\[workspace\.package\][^\[]*?\nversion\s*=\s*"([^"]+)"', read("Cargo.toml"))
        self.cff = read("CITATION.cff")

    def test_version(self):
        self.assertEqual(find(r'^version: "([^"]+)"', self.cff), self.version, "bump version in CITATION.cff")

    def test_date(self):
        date = find(rf"^## {re.escape(self.version)} \((\d{{4}}-\d\d-\d\d)\)", read("CHANGELOG.md"))
        self.assertIsNotNone(date, "CHANGELOG.md has no dated section for " + self.version)
        self.assertEqual(find(r'^date-released: "([^"]+)"', self.cff), date, "bump date-released in CITATION.cff")


if __name__ == "__main__":
    unittest.main()
