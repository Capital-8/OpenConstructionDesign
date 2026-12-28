# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""What works on the desktop and fails only in the browser, found in the source: the tests of the
app play the page on a computer, where std::fs works. python tools/test_web_parity.py"""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "crates" / "app" / "src"

# functions that get a dialog's path from their caller
HANDED = {
    "ai/ui/norms.rs": ["write_json"],
    "site_ctx.rs": ["import_file"],
    "topo.rs": ["import_site"],
    "topo/window.rs": ["open_import"],
}


def functions(text):
    """(name, body) of every function before the file's test module."""
    text = re.split(r"#\[cfg\(test\)\]\s*(?:pub(?:\(crate\))? )?mod \w+ \{", text)[0]
    starts = [m for m in re.finditer(r"^( *)(?:pub(?:\([\w: ]+\))? )?(?:const |unsafe )*fn (\w+)", text, re.M)]
    for m in starts:
        end = re.compile(rf"^{m[1]}\}}", re.M).search(text, m.end())
        yield m[2], text[m.start():end.end() if end else len(text)]


class Files(unittest.TestCase):
    def test_a_file_from_a_dialog_goes_through_the_files_of_the_page(self):
        bad, seen = [], set()
        for p in sorted(APP.rglob("*.rs")):
            rel = p.relative_to(APP).as_posix()
            if rel == "file_pick.rs" or p.stem.endswith("tests"):
                continue
            for name, body in functions(p.read_text(encoding="utf-8")):
                handed = name in HANDED.get(rel, ())
                if handed:
                    seen.add((rel, name))
                if not (handed or "file_pick::Dlg::new()" in body):
                    continue
                if re.search(r"std::fs::(read|write|read_to_string|File|copy)\b", body):
                    bad.append(f"{rel}: {name}")
        self.assertEqual(bad, [], "std::fs has no files in a page: use ddc_model::fs or ddc_io::fsutil")
        self.assertEqual(seen, {(f, n) for f, ns in HANDED.items() for n in ns}, "a listed function is gone")


class Leaving(unittest.TestCase):
    def test_only_the_editor_asks_before_the_demo_is_left(self):
        """The page counted edits and still asked after they were saved to a file."""
        self.assertIn("ask_before_leaving(", (APP / "web.rs").read_text(encoding="utf-8"))
        demo = (ROOT / "tools" / "web" / "demo.html").read_text(encoding="utf-8")
        for own in ("beforeunload", "confirm(", "revision()"):
            self.assertNotIn(own, demo)


if __name__ == "__main__":
    unittest.main()
