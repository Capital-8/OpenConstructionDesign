#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Red when a sample of the demo would open with "quantities were not computed by this version".
usage: sample_check.py <app folder: index.html, editor/manifest.json, samples/*.ddc>"""
import json, re, sqlite3, sys
from pathlib import Path


def mark(db, version):
    # as ddc-model `regen::sealed_by`: FNV-1a over the version and the last journal row
    version = re.sub(r"-web\.\d+$", "", version)
    row = db.execute("SELECT seq||' '||coalesce(stamp,0)||' '||length(inv) FROM op ORDER BY seq DESC LIMIT 1").fetchone()
    h = 0xCBF29CE484222325
    for b in f"{version} {row[0] if row else ''}".encode():
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return max((h ^ (h >> 32)) & 0x7FFFFFFF, 1)


app = Path(sys.argv[1])
version = json.loads((app / "editor/manifest.json").read_text(encoding="utf-8"))["version"]
# a sample the page redirects to another one is never opened
skip = set(re.findall(r'!== "(samples/[\w-]+\.ddc)"', (app / "index.html").read_text(encoding="utf-8")))
bad, seen = [], 0
for f in sorted(app.glob("samples/*.ddc")):
    if f"samples/{f.name}" in skip:
        continue
    seen += 1
    db = sqlite3.connect(f"{f.resolve().as_uri()}?mode=ro&immutable=1", uri=True)
    if db.execute("PRAGMA user_version").fetchone()[0] != mark(db, version):
        bad.append(f.name)
    db.close()
if bad or not seen:
    sys.exit(f"sample check: {bad or 'no sample'} not computed by {version}: recompute and save with that version")
print(f"sample check ok: {seen} computed by {version}")
