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
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "packaging" / "mcp"))
import build as b


class Bundles(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        root = pathlib.Path(cls.tmp.name)
        release = root / "rel"
        release.mkdir()
        for name in ["ddc", "ddc.exe", *b.NOTICES]:
            (release / name).write_bytes(b"x")
        cls.out = root / "out"
        with contextlib.redirect_stdout(io.StringIO()):
            b.build("1.2.3", {t: release for t in b.TARGETS}, cls.out)
        cls.server = json.loads((cls.out / "server.json").read_text(encoding="utf-8"))

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def asset(self, target):
        return self.out / f"OpenConstructionDesign-v1.2.3-{target}.mcpb"

    def test_one_server_json_lists_every_platform(self):
        packages = self.server["packages"]
        self.assertEqual(len(packages), len(b.TARGETS))
        for target, p in zip(b.TARGETS, packages):
            self.assertTrue(p["identifier"].endswith("/v1.2.3/" + self.asset(target).name), p["identifier"])
            self.assertEqual(p["fileSha256"], hashlib.sha256(self.asset(target).read_bytes()).hexdigest())

    def test_execute_bit_in_the_archive(self):
        for target, platform in b.TARGETS.items():
            binary = "server/ddc.exe" if platform == "win32" else "server/ddc"
            with zipfile.ZipFile(self.asset(target)) as z:
                info = z.getinfo(binary)
                # 3 = Unix: unzip reads the mode only then
                self.assertEqual(info.create_system, 3, target)
                self.assertEqual(info.external_attr >> 16, 0o100755, target)
                self.assertEqual(z.getinfo("LICENSE").external_attr >> 16, 0o100644, target)
                manifest = json.loads(z.read("manifest.json"))
                self.assertEqual(manifest["compatibility"]["platforms"], [platform])


if __name__ == "__main__":
    unittest.main()
