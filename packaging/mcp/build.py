# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Packs unpacked release folders into .mcpb bundles and writes one server.json that lists them all:
build.py <version> <out dir> --windows-x64 DIR --linux-x64 DIR --linux-arm64 DIR --macos-arm64 DIR --macos-x64 DIR"""
import argparse
import hashlib
import json
import pathlib
import zipfile

# release target -> platform name of the bundle manifest
TARGETS = {"windows-x64": "win32", "linux-x64": "linux", "linux-arm64": "linux",
           "macos-arm64": "darwin", "macos-x64": "darwin"}
NOTICES = ["LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt", "DATA_LICENSES.md"]
HERE = pathlib.Path(__file__).parent


def fill(name, **values):
    text = (HERE / name).read_text(encoding="utf-8")
    for key, value in values.items():
        text = text.replace("{{" + key + "}}", value)
    return text


def add(z, name, data, mode):
    info = zipfile.ZipInfo(name)
    # the mode counts only in an entry made on Unix; Windows would write its own system here
    info.create_system = 3
    info.external_attr = (0o100000 | mode) << 16
    info.compress_type = zipfile.ZIP_DEFLATED
    z.writestr(info, data)


def bundle(version, target, release, out):
    platform = TARGETS[target]
    binary = "ddc.exe" if platform == "win32" else "ddc"
    asset = f"OpenConstructionDesign-v{version}-{target}.mcpb"
    with zipfile.ZipFile(out / asset, "w") as z:
        add(z, "manifest.json", fill("manifest.json.tmpl", VERSION=version, BINARY=binary, PLATFORM=platform), 0o644)
        add(z, "server/" + binary, (release / binary).read_bytes(), 0o755)
        for name in NOTICES:
            add(z, name, (release / name).read_bytes(), 0o644)
    return asset


def build(version, releases, out):
    out.mkdir(parents=True, exist_ok=True)
    server = json.loads(fill("server.json.tmpl", VERSION=version))
    entry = server["packages"][0]
    server["packages"] = []
    for target, release in releases.items():
        asset = bundle(version, target, release, out)
        sha = hashlib.sha256((out / asset).read_bytes()).hexdigest()
        url = entry["identifier"].replace("{{ASSET}}", asset)
        server["packages"].append(dict(entry, identifier=url, fileSha256=sha))
        print(f"{asset} {sha}")
    text = json.dumps(server, indent=2, ensure_ascii=False) + "\n"
    (out / "server.json").write_text(text, encoding="utf-8", newline="\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("version")
    ap.add_argument("out", type=pathlib.Path)
    for target in TARGETS:
        ap.add_argument("--" + target, type=pathlib.Path, required=True, dest=target)
    a = vars(ap.parse_args())
    build(a["version"], {t: a[t] for t in TARGETS}, a["out"])


if __name__ == "__main__":
    main()
