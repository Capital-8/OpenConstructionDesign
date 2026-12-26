# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""python tools/test_repo_checks.py"""
import os
import posixpath
import re
import subprocess
import unittest

import repo_checks as r


def read(name):
    with open(os.path.join(r.ROOT, ".github", "workflows", name), encoding="utf-8") as f:
        return f.read()


class Checks(unittest.TestCase):
    def test_every_script_of_the_lint_job_is_found(self):
        ci = read("ci.yml")
        got = [c[0] for c in r.commands(ci)]
        for name in ("name_lint", "readme_paths", "test_release_notes", "test_repo_checks"):
            self.assertIn(f"tools/{name}.py", got)
        job = ci.split("\n  names:\n")[1].split("\n  build:\n")[0]
        self.assertEqual(len(got), job.count("python tools/"))

    def test_a_job_without_checks_is_an_error(self):
        with self.assertRaises(SystemExit):
            r.commands("jobs:\n  names:\n    steps: []\n")

    def test_every_push_to_main_is_checked(self):
        flow = read("readme-paths.yml")
        self.assertIn("python tools/repo_checks.py", flow)
        self.assertIn("  push:\n    branches: [main]\n", flow)
        self.assertNotIn("paths", flow.split("permissions:")[0].replace("name: readme paths", ""))


FONT = re.compile(r"\.(ttf|otf|ttc|woff2?)$", re.I)


def font_rows(text):
    """The rows of DATA_LICENSES.md that name font files: [pattern of the paths, licence file or None, row]."""
    rows = []
    for row in text.splitlines():
        m = re.match(r"\| `([^`]+)` \|", row)
        if m and FONT.search(m[1]):
            pat = re.escape(m[1]).replace(r"\*", "[^/]*")
            pat = re.sub(r"\\\{(.*?)\\\}", lambda g: "(?:" + g[1].replace(",", "|") + ")", pat)
            lic = re.search(r"Licence: `([^`]+)`", row)
            rows.append([re.compile(pat), lic and lic[1], row])
    return rows


def font_faults(text, files):
    """What is wrong with the licence rows of the font files among `files`, one line each."""
    rows, bad = font_rows(text), []
    for f in sorted(f for f in files if FONT.search(f)):
        mine = [r for r in rows if r[0].fullmatch(f)]
        if not mine:
            bad.append(f"{f}: no row in DATA_LICENSES.md")
        for _, lic, _ in mine:
            # a bare name is the file beside the font
            at = lic and (lic if "/" in lic else posixpath.join(posixpath.dirname(f), lic))
            if at not in files:
                bad.append(f"{f}: its row names no licence file" if not lic else f"{f}: the licence file {at} is missing")
    return bad


class Fonts(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        out = subprocess.run(["git", "ls-files", "-z"], cwd=r.ROOT, stdout=subprocess.PIPE, check=True).stdout
        cls.files = set(out.decode("utf-8").split("\0")) - {""}
        with open(os.path.join(r.ROOT, "DATA_LICENSES.md"), encoding="utf-8") as f:
            cls.text = f.read()

    def test_every_font_file_has_its_licence_row(self):
        self.assertTrue(any(FONT.search(f) for f in self.files), "no font file found")
        bad = font_faults(self.text, self.files)
        self.assertFalse(bad, "\n" + "\n".join(bad))

    def test_a_missing_row_or_licence_file_names_the_font(self):
        for pat, lic, row in font_rows(self.text):
            fonts = [f for f in self.files if pat.fullmatch(f)]
            self.assertTrue(fonts, f"a row for no file: {row[:120]}")
            bad = "\n".join(font_faults(self.text.replace(row, ""), self.files))
            for f in fonts:
                self.assertIn(f"{f}: no row", bad)
            gone = {f for f in self.files if posixpath.basename(f) != posixpath.basename(lic)}
            self.assertIn(fonts[0], "\n".join(font_faults(self.text, gone)))


if __name__ == "__main__":
    unittest.main()
