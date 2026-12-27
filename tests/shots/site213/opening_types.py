# SPDX-License-Identifier: AGPL-3.0-only
# Writes the family texts and the batch that gives every door and window of Level 1 a library type of its own size.
# usage: opening_types.py <library.ddcf> <project.ddc> <outdir>
import json, re, sqlite3, sys
from contextlib import closing
lib, prj, out = sys.argv[1:4]
with closing(sqlite3.connect(prj)) as c:
    rows = c.execute("select o.id,o.kind,o.width,o.height from opening o join wall w on w.id=o.wall where o.kind in ('door','window') and w.level=(select level from wall where id=4)").fetchall()
mm = lambda v: round(v * 1000)
text = open(lib, encoding="utf-8").read()
head = re.search(r"(?m)^ddcf .*$", text).group(0)
for fam, kind in (("Single Swing Door", "door"), ("Casement Window 2 Lights", "window")):
    s = re.search(r"(?ms)^family %s\n.*?(?=^---|\Z)" % fam, text).group(0)
    if kind == 'door':  # the plan already draws the leaf of the opening; both would show two arcs
        s, n = re.subn(r"(?m)^symbol (line|arc)\(Left \+ FrameW, 0mm.*\n", "", s)
        assert n == 2, n
    need = {(mm(w), mm(h)) for _, k, w, h in rows if k == kind}
    new = "".join(f'type "{w}x{h}" Width={w}mm, Height={h}mm\n' for w, h in sorted(need) if f'"{w}x{h}"' not in s)
    i = re.search(r"(?m)^type ", s).start()
    json.dump({"title": "Library family", "def": f"{head}\n{s[:i]}{new}{s[i:]}"}, open(f"{out}/{kind}.json", "w", encoding="utf-8"))
json.dump([{"tool": "elem_set_type", "args": {"title": "Types", "ref": f"{k}:{i}", "type": f"{mm(w)}x{mm(h)}"}} for i, k, w, h in rows], open(f"{out}/batch.json", "w"))
print(len(rows), "openings")
