# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The online demo offline and across updates: `bundle_manifest.py site` writes sw.js, which runs with
stand-ins (tools/web/sw_harness.mjs; python -m unittest tools/test_web_offline.py). Needs node."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

WEB = Path(__file__).resolve().parent / "web"
sys.path.insert(0, str(WEB))
import bundle_manifest as bm  # noqa: E402

FILES = ("ddc-editor.js", "ddc_web_editor.js", "ddc_web_editor_bg.wasm", "device.js", "snippets/a-1/x.js",
         "i18n/de.json", "i18n/fr.json")


def app(root, build):
    for rel in FILES:
        p = root / "editor" / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(f"{rel} {build}", encoding="utf-8")
    doc = bm.build(root / "editor", "1.0.0", "ddc-editor.js")  # one version, two builds
    (root / "editor/manifest.json").write_text(json.dumps(doc), encoding="utf-8")
    (root / "samples").mkdir()
    (root / "samples/housing.ddc").write_text(f"sample {build}", encoding="utf-8")
    (root / "index.html").write_bytes((WEB / "demo.html").read_bytes().replace(b"__VERSION__", b"1.0.0"))
    return bm.offline(root)


# in CI a missing node fails the run instead of passing it untested
@unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node not installed")
class WebOffline(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory() as tmp:
            old, new = Path(tmp) / "old", Path(tmp) / "new"
            cls.build = app(old, "old")
            app(new, "new")
            cls.again = bm.offline(old)
            r = subprocess.run(["node", str(WEB / "sw_harness.mjs"), str(old), str(new)],
                               capture_output=True, text=True, encoding="utf-8", timeout=120)
        if r.returncode:
            raise AssertionError(r.stderr)
        cls.out = json.loads(r.stdout)

    def test_the_build_names_itself(self):
        self.assertEqual(self.again, self.build)
        self.assertNotEqual(self.out["v1"], self.out["v2"])
        self.assertTrue(self.out["v1"].startswith("1.0.0-"))
        self.assertIn("editor/snippets/a-1/x.js", self.build["core"])
        self.assertNotIn("editor/i18n/de.json", self.build["core"])

    def test_opens_without_network_after_one_visit(self):
        self.assertEqual(self.out["offline"], {
            "page": True, "wasm": "ddc_web_editor_bg.wasm old", "snippet": "snippets/a-1/x.js old",
            "language": "i18n/de.json old", "sample": "sample old", "unused_language": "error"})

    def test_nothing_else_of_the_site_is_answered(self):
        self.assertEqual(self.out["outside"], ["passed"] * 5)

    def test_a_damaged_or_too_big_update_leaves_the_old_build(self):
        name = [f"ddc-app:/app/:{self.out['v1']}"]
        self.assertEqual(self.out["tampered"], {"installed": False, "skipped": False, "caches": name})
        self.assertEqual(self.out["full"], {"installed": False, "caches": name,
                                            "offline": "ddc_web_editor_bg.wasm old"})

    def test_update_never_mixes_builds(self):
        new = "ddc_web_editor_bg.wasm new"
        self.assertEqual(self.out["before_takeover"], {"page": True, "wasm": new, "snippet": "snippets/a-1/x.js new",
                                                      "no_referrer": "snippets/a-1/x.js new"})
        t = self.out["takeover"]
        self.assertEqual((t["old_tab"], t["new_tab"], t["says"]), ("ddc_web_editor_bg.wasm old", new, self.out["v2"]))
        self.assertEqual(t["caches"], [f"ddc-app:/app/:{self.out['v1']}", f"ddc-app:/app/:{self.out['v2']}"])
        self.assertEqual(self.out["after"], {"page": True, "wasm": new, "language_came_along": "i18n/de.json new"})

    def test_only_a_silent_or_failing_server_shows_the_kept_page(self):
        self.assertEqual(self.out["answers"], {"410": 410, "404": 404, "redirect": 0, "503": 200, "stalled": 200})

    def test_storage_is_left_for_unsaved_work(self):
        self.assertEqual(self.out["no_room"], {"installed": False, "caches": 1})
        self.assertEqual(self.out["two_tabs"], 2)
        self.assertEqual(self.out["one_tab"], [f"ddc-app:/app/:{self.out['v2']}"])

    def test_a_build_deployed_again_counts_as_the_newest(self):
        self.assertEqual(self.out["rolled_back"], [f"ddc-app:/app/:{self.out['v2']}", f"ddc-app:/app/:{self.out['v1']}"])

    def test_the_page_says_reload_and_waits_for_the_person(self):
        same, newer = self.out["same"], self.out["newer"]
        self.assertEqual(same["registered"], ["sw.js", "./", "none"])
        self.assertIn({"type": "keep", "paths": ["editor/i18n/de.json"], "v": self.out["v2"]}, same["posted"])
        self.assertEqual((same["notes"], same["after"]), (0, 0))
        self.assertEqual((newer["notes"], newer["before"], newer["after"]), (1, 0, 1))


if __name__ == "__main__":
    unittest.main()
