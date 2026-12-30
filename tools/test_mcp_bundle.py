# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
import contextlib
import hashlib
import io
import json
import pathlib
import sys
import tempfile
import unittest
from unittest import mock
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "packaging" / "mcp"))
import build as b
import publish as p


class Bundles(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        root = pathlib.Path(cls.tmp.name)
        release = root / "rel"
        release.mkdir()
        for name in ["ddc", "ddc.exe", *b.LEGAL]:
            (release / name).write_bytes(b"x")
        cls.out, cls.again = root / "out", root / "again"
        for out in (cls.out, cls.again):
            argv = ["build.py", "--version", "1.2.3", "--out", str(out)]
            for target in b.PLATFORMS:
                argv += ["--dist", f"{target}={release}"]
            with mock.patch.object(sys, "argv", argv), contextlib.redirect_stdout(io.StringIO()):
                b.main()
        cls.server = json.loads((cls.out / "server.json").read_text(encoding="utf-8"))

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def asset(self, target):
        return self.out / f"OpenConstructionDesign-v1.2.3-{target}.mcpb"

    def test_one_server_json_lists_every_platform(self):
        packages = self.server["packages"]
        self.assertEqual(len(packages), len(b.PLATFORMS))
        for target, p in zip(b.PLATFORMS, packages):
            self.assertTrue(p["identifier"].endswith("/v1.2.3/" + self.asset(target).name), p["identifier"])
            self.assertEqual(p["fileSha256"], hashlib.sha256(self.asset(target).read_bytes()).hexdigest())

    def test_execute_bit_in_the_archive(self):
        for target, platform in b.PLATFORMS.items():
            binary = "server/ddc.exe" if platform == "win32" else "server/ddc"
            with zipfile.ZipFile(self.asset(target)) as z:
                info = z.getinfo(binary)
                # 3 = Unix: unzip reads the mode only then
                self.assertEqual(info.create_system, 3, target)
                self.assertEqual(info.external_attr >> 16, 0o100755, target)
                self.assertEqual(z.getinfo("LICENSE").external_attr >> 16, 0o100644, target)
                manifest = json.loads(z.read("manifest.json"))
                self.assertEqual(manifest["compatibility"]["platforms"], [platform])

    def test_a_rebuild_gives_the_same_bytes(self):
        for target in b.PLATFORMS:
            self.assertEqual(self.asset(target).read_bytes(), (self.again / self.asset(target).name).read_bytes())

    def test_nothing_is_sent_without_go_or_over_another_file(self):
        first = self.server["packages"][0]
        name = first["identifier"].rsplit("/", 1)[-1]
        same = {"name": name, "digest": "sha256:" + first["fileSha256"]}
        other = {"name": name, "digest": "sha256:" + "0" * 64}
        with mock.patch.object(p, "registered", return_value=None), mock.patch.object(p, "gh") as gh, \
                mock.patch.object(p.subprocess, "run") as run, contextlib.redirect_stdout(io.StringIO()):
            with mock.patch.object(p, "release", return_value={"assets": [same]}):
                p.send("v1.2.3", self.out, False)
            with mock.patch.object(p, "release", return_value={"assets": [other]}):
                self.assertRaises(SystemExit, p.send, "v1.2.3", self.out, True)
            gh.assert_not_called()
            run.assert_not_called()

    def test_only_a_release_tag(self):
        for tag in ("main", "v2.1", "v2.1.4-rc1"):
            self.assertRaises(SystemExit, p.release, tag)


if __name__ == "__main__":
    unittest.main()
