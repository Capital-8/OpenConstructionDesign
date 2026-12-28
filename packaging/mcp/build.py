# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Packs an unpacked release folder into an .mcpb bundle and writes the matching server.json:
build.py <version> <release dir> <out dir> [--platform win32|darwin|linux]"""
import argparse
import hashlib
import pathlib
import zipfile

OS_NAMES = {"win32": "windows-x64", "linux": "linux-x64", "darwin": "macos-arm64"}

ap = argparse.ArgumentParser()
ap.add_argument("version")
ap.add_argument("release", type=pathlib.Path)
ap.add_argument("out", type=pathlib.Path)
ap.add_argument("--platform", choices=OS_NAMES, default="win32")
a = ap.parse_args()

here = pathlib.Path(__file__).parent
binary = "ddc.exe" if a.platform == "win32" else "ddc"
asset = f"OpenConstructionDesign-v{a.version}-{OS_NAMES[a.platform]}.mcpb"


def fill(name, **values):
    text = (here / name).read_text(encoding="utf-8")
    for key, value in values.items():
        text = text.replace("{{" + key + "}}", value)
    return text


a.out.mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(a.out / asset, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("manifest.json", fill("manifest.json.tmpl", VERSION=a.version, BINARY=binary, PLATFORM=a.platform))
    info = zipfile.ZipInfo("server/" + binary)
    info.external_attr = 0o100755 << 16
    info.compress_type = zipfile.ZIP_DEFLATED
    z.writestr(info, (a.release / binary).read_bytes())
    for name in ["LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt", "DATA_LICENSES.md"]:
        z.write(a.release / name, name)
sha = hashlib.sha256((a.out / asset).read_bytes()).hexdigest()
server = fill("server.json.tmpl", VERSION=a.version, ASSET=asset, SHA256=sha)
(a.out / "server.json").write_text(server, encoding="utf-8", newline="\n")
print(f"{asset} {sha}")
