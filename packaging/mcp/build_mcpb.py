#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Build the MCP bundles (.mcpb) and server.json from the release archives. Publishes nothing.

    python packaging/mcp/build_mcpb.py --out dist/mcp \
        --dist windows-x64=OpenConstructionDesign-vX.Y.Z-windows-x64.zip \
        --dist linux-x64=OpenConstructionDesign-vX.Y.Z-linux-x64.tar.gz

A --dist value is a release archive or an unpacked release folder. The version is the
workspace version of Cargo.toml unless --version is given.
"""
import argparse
import hashlib
import json
import re
import shutil
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REPO = "https://github.com/datadrivenconstruction/OpenConstructionDesign"
SITE = "https://openconstructiondesign.com"
NAME = "io.github.datadrivenconstruction/openconstructiondesign"
TITLE = "OpenConstructionDesign"
DESCRIPTION = "Free AGPL CAD-BIM for AI agents: walls, rooms, drawings, IFC. Windows, Linux, macOS (beta)."
ABOUT = (
    "For architects, engineers and builders who work with an AI agent. The server creates and edits a "
    "building model and makes drawings, schedules and IFC from it. It runs on your computer without "
    "the editor window; nothing else has to be installed.\n\n"
    "Files: it works on its own project file in the folder you choose (an existing file is never written "
    "over), saves changes by itself and writes exports to an `exports` folder beside it. It reads files "
    "that you or your agent name (drawings, IFC, tables, another project); on Windows these reading tools "
    "accept any path on your local drives."
)
SCHEMA = "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json"
PLATFORMS = {
    "windows-x64": "win32",
    "linux-x64": "linux",
    "linux-arm64": "linux",
    "macos-x64": "darwin",
    "macos-arm64": "darwin",
}
LEGAL = ("LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt", "DATA_LICENSES.md")
# Zip entries carry this date so that the same input gives the same sha256.
EPOCH = (1980, 1, 1, 0, 0, 0)


def members(dist, wanted):
    """Yield (file name, stream) for the wanted files of an archive or folder; nothing is extracted."""
    if dist.is_dir():
        for name in wanted:
            if (dist / name).is_file():
                with open(dist / name, "rb") as f:
                    yield name, f
    elif dist.name.endswith(".zip"):
        with zipfile.ZipFile(dist) as z:
            for info in z.infolist():
                name = info.filename.rsplit("/", 1)[-1]
                if name in wanted:
                    with z.open(info) as f:
                        yield name, f
    else:
        with tarfile.open(dist) as t:
            for info in t:
                name = info.name.rsplit("/", 1)[-1]
                if name in wanted and info.isfile():
                    yield name, t.extractfile(info)


def manifest(version, platform, exe):
    command = "${__dirname}/server/" + exe
    return {
        "manifest_version": "0.3",
        "name": "openconstructiondesign",
        "display_name": TITLE,
        "version": version,
        "description": DESCRIPTION,
        "long_description": ABOUT,
        "author": {"name": "DataDrivenConstruction", "url": SITE},
        "repository": {"type": "git", "url": REPO + ".git"},
        "homepage": SITE,
        "documentation": REPO + "/blob/main/docs/user/ai-assistant.md",
        "support": REPO + "/issues",
        "license": "AGPL-3.0-only",
        "server": {
            "type": "binary",
            "entry_point": "server/" + exe,
            "mcp_config": {
                "command": command,
                "args": ["mcp", "stdio", "--compact", "--out", "${user_config.folder}/${user_config.name}.ddc"],
            },
        },
        "compatibility": {"platforms": [PLATFORMS[platform]]},
        "user_config": {
            "folder": {
                "type": "directory",
                "title": "Project folder",
                "description": "Where the project file and the exports are saved.",
                "required": True,
                "default": "${DOCUMENTS}",
            },
            "name": {
                "type": "string",
                "title": "Project file name",
                "description": "Name of the new .ddc file; a taken name gets a free one.",
                "required": True,
                "default": "agent-project",
            },
        },
    }


def add(bundle, name, data=None, stream=None, mode=0o644):
    info = zipfile.ZipInfo(name, EPOCH)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3
    info.external_attr = (0o100000 | mode) << 16
    if stream is None:
        bundle.writestr(info, data)
    else:
        with bundle.open(info, "w", force_zip64=True) as out:
            shutil.copyfileobj(stream, out, 1 << 20)


def build(platform, dist, version, out):
    exe = "ddc.exe" if platform.startswith("windows") else "ddc"
    path = out / f"openconstructiondesign-mcp-{version}-{platform}.mcpb"
    found = set()
    with zipfile.ZipFile(path, "w") as bundle:
        add(bundle, "manifest.json", json.dumps(manifest(version, platform, exe), indent=2) + "\n")
        for name, stream in members(dist, {exe, *LEGAL}):
            if name in found:
                continue
            found.add(name)
            if name == exe:
                add(bundle, "server/" + exe, stream=stream, mode=0o755)
            else:
                add(bundle, name, stream=stream)
    missing = {exe, "LICENSE"} - found
    if missing:
        path.unlink()
        raise SystemExit(f"{dist}: missing {', '.join(sorted(missing))}")
    return path


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            digest.update(chunk)
    return digest.hexdigest()


def workspace_version():
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    found = re.search(r'\[workspace\.package\][^\[]*?\nversion\s*=\s*"([^"]+)"', text)
    if found is None:
        raise SystemExit("Cargo.toml: no workspace version; give --version")
    return found.group(1)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dist", action="append", required=True, metavar="PLATFORM=PATH")
    ap.add_argument("--out", type=Path, default=ROOT / "target" / "mcp")
    ap.add_argument("--version")
    args = ap.parse_args()
    version = args.version or workspace_version()
    args.out.mkdir(parents=True, exist_ok=True)

    packages = []
    for item in args.dist:
        platform, _, source = item.partition("=")
        if platform not in PLATFORMS or not Path(source).exists():
            ap.error(f"--dist {item}: want one of {', '.join(PLATFORMS)} and an existing path")
        path = build(platform, Path(source), version, args.out)
        digest = sha256(path)
        packages.append({
            "registryType": "mcpb",
            "identifier": f"{REPO}/releases/download/v{version}/{path.name}",
            "fileSha256": digest,
            "transport": {"type": "stdio"},
        })
        print(f"{path}  {path.stat().st_size} bytes  sha256 {digest}")

    server = {
        "$schema": SCHEMA,
        "name": NAME,
        "title": TITLE,
        "description": DESCRIPTION,
        "version": version,
        "websiteUrl": SITE,
        "repository": {"url": REPO, "source": "github"},
        "packages": packages,
    }
    (args.out / "server.json").write_text(json.dumps(server, indent=2) + "\n", encoding="utf-8")
    print(args.out / "server.json")


if __name__ == "__main__":
    main()
