# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Fills the winget and Scoop templates: render.py <version> <SHA256SUMS.txt or sha256> [out dir].
Without an out dir, writes packaging/winget/<version>/ and packaging/scoop/."""
import pathlib
import sys

ver, sums = sys.argv[1], pathlib.Path(sys.argv[2])
here = pathlib.Path(__file__).parent
scoop = here.parent / "scoop"
out = pathlib.Path(sys.argv[3]) if len(sys.argv) > 3 else None
winget_out, scoop_out = (out, out) if out else (here / ver, scoop)
setup = f"OpenConstructionDesign-{ver}-windows-x64-setup.exe"
archive = f"OpenConstructionDesign-v{ver}-windows-x64.zip"
if sums.is_file():
    sha = {name: digest for digest, name in (line.split() for line in sums.read_text().splitlines() if line.strip())}
else:  # a bare sha256 stands for both files (installer test)
    sha = {setup: str(sums), archive: str(sums)}
values = {"VERSION": ver, "SHA256": sha[setup].upper(), "SHA256_ZIP": sha[archive]}
for folder, templates, target in [(here, "*.yaml.tmpl", winget_out), (scoop, "*.json.tmpl", scoop_out)]:
    target.mkdir(parents=True, exist_ok=True)
    for t in folder.glob(templates):
        s = t.read_text(encoding="utf-8")
        for key, value in values.items():
            s = s.replace("{{" + key + "}}", value)
        (target / t.name.removesuffix(".tmpl")).write_text(s, encoding="utf-8", newline="\n")
