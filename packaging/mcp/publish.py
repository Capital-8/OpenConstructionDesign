#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Add the built bundles to their release and publish server.json to the MCP registry.

    publish.py release <tag>            refuse unless vX.Y.Z is a published release
    publish.py send <tag> <dir> [--go]  without --go only says what would happen

Safe to repeat: an asset or a registry version that is already there with the same hashes is
left alone; with other hashes it stops. Nothing is ever replaced.
"""
import json
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from build import NAME, sha256

REGISTRY = "https://registry.modelcontextprotocol.io/v0.1/servers"


def gh(*args):
    return subprocess.run(["gh", *args], capture_output=True, check=True, encoding="utf-8").stdout


def release(tag):
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        raise SystemExit(f"{tag}: not a release tag vX.Y.Z")
    found = json.loads(gh("release", "view", tag, "--json", "isDraft,isPrerelease,assets"))
    if found["isDraft"] or found["isPrerelease"]:
        raise SystemExit(f"{tag}: not a published release")
    return found


def asset_hash(tag, asset):
    if str(asset.get("digest") or "").startswith("sha256:"):
        return asset["digest"][7:]
    with tempfile.TemporaryDirectory() as folder:
        gh("release", "download", tag, "-p", asset["name"], "-D", folder)
        return sha256(Path(folder) / asset["name"])


def registered(version):
    """The package hashes the registry holds for this version, or None."""
    url = f"{REGISTRY}/{urllib.parse.quote(NAME, safe='')}/versions/{version}"
    try:
        with urllib.request.urlopen(url, timeout=60) as answer:
            server = json.load(answer)["server"]
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise SystemExit(f"registry: HTTP {e.code}, nothing done")
    return sorted(p.get("fileSha256", "") for p in server.get("packages", []))


def send(tag, out, go):
    assets = {a["name"]: a for a in release(tag)["assets"]}
    server = json.loads((out / "server.json").read_text(encoding="utf-8"))
    if f"v{server['version']}" != tag:
        raise SystemExit(f"server.json is {server['version']}, the tag is {tag}")
    # every refusal comes before the first change
    upload = []
    for package in server["packages"]:
        name = package["identifier"].rsplit("/", 1)[-1]
        if name not in assets:
            upload.append(out / name)
        elif asset_hash(tag, assets[name]) != package["fileSha256"]:
            raise SystemExit(f"{name}: the release holds another file of this name, nothing done")
    held = registered(server["version"])
    if held is not None and held != sorted(p["fileSha256"] for p in server["packages"]):
        raise SystemExit(f"{server['version']} is in the registry with other files, nothing done")

    print("upload:", ", ".join(p.name for p in upload) or "nothing, all there")
    print("registry:", "already published" if held is not None else f"publish {NAME} {server['version']}")
    if not go:
        print("dry run: nothing uploaded, nothing published")
        return
    if upload:
        gh("release", "upload", tag, *map(str, upload))
    if held is None:
        publisher = str(Path("mcp-publisher").resolve())
        subprocess.run([publisher, "login", "github-oidc"], check=True)
        subprocess.run([publisher, "publish", str(out / "server.json")], check=True)


def main(argv):
    if len(argv) == 2 and argv[0] == "release":
        release(argv[1])
    elif argv[:1] == ["send"] and len(argv) in (3, 4) and argv[3:] in ([], ["--go"]):
        send(argv[1], Path(argv[2]), bool(argv[3:]))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
