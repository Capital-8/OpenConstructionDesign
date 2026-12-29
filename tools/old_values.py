# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Writes a small project with the published `ddc` and notes what that release says of it.

old_values.py <ddc> <out folder>
"""
import json
import pathlib
import sqlite3
import subprocess
import sys
import zlib

ddc, out = sys.argv[1], pathlib.Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
step, project, failed, said = 0, None, [], {}


def run(*args):
    r = subprocess.run([ddc, *args], capture_output=True, text=True, encoding="utf-8")
    print(f"OLD-VALUES {' '.join(args)[:260]}\n  exit {r.returncode}: {(r.stdout + r.stderr).strip()[:2500]}", flush=True)
    return r


def write(tool, args):
    """The next file on success, the same one when the release refuses."""
    global step, project
    to = out / f"s{step + 1}.ddc"
    call = out / "call.json"
    call.write_text(json.dumps({"title": "Test", **args}), encoding="utf-8")
    r = run("tool", tool, f"@{call}", "--project", str(project), "--out", str(to))
    if r.returncode == 0 and to.exists():
        step, project = step + 1, to
        return True
    return False


def need(ok, what):
    if not ok:
        failed.append(what)


def rows(q):
    db = sqlite3.connect(project)
    try:
        c = db.execute(q)
        names = [d[0] for d in c.description]
        return [dict(zip(names, r)) for r in c.fetchall()]
    except sqlite3.Error as e:
        return [{"error": str(e)}]
    finally:
        db.close()


def mm(name, value, **more):
    return {"name": name, "type": "length", "unit": "mm", "default": value, **more}


DOOR = {
    "name": "Own Leaf Door", "category": "door", "host": "wall", "ifc": "IfcDoor DOOR",
    "params": [mm("Width", 900), mm("Height", 2100), mm("LeafT", 40, scope="instance", min=20, max=100),
               {"name": "LeafMat", "type": "material", "default": "Wood", "scope": "instance"}],
    "forms": [
        {"name": "Leaf", "extrude": {"rect": ["-Width / 2", "-LeafT / 2", "Width / 2", "LeafT / 2"]}, "z": [0, "Height"], "mat": "LeafMat"},
        {"name": "Hole", "extrude": {"rect": ["-Width / 2", "-1m", "Width / 2", "1m"]}, "z": [0, "Height"], "void": True},
    ],
    "types": [{"name": "Std", "values": {"Width": 900}}],
}
SHELF = {
    "name": "Marked Shelf", "category": "furniture",
    "params": [mm("Width", 800), mm("Depth", 300)],
    "forms": [{"name": "Board", "extrude": {"rect": [0, 0, "Width", "Depth"]}, "z": [0, "40mm"], "material": "Wood"}],
    "types": [{"name": "Std", "values": {"Width": 800}}],
}
VENT = {
    "name": "Roof Vent", "category": "generic",
    "params": [mm("Size", 300), mm("Rise", 500, scope="instance")],
    "forms": [{"name": "Body", "extrude": {"rect": ["-Size / 2", "-Size / 2", "Size / 2", "Size / 2"]}, "z": [0, "Rise"], "material": "Steel"}],
    "types": [{"name": "Std", "values": {"Size": 300}}],
}

project = out / "s0.ddc"
need(run("new", str(project), "--levels", "2").returncode == 0, "new")
need(write("create_elements", {"cat": "wall", "items": [{"a": [0, 0], "b": [8, 0], "type": "Masonry 200", "height": 3, "base_offset": 0.15}]}), "wall")
wall = rows("SELECT min(id) id FROM wall")[0].get("id")
need(write("create_elements", {"cat": "roof", "items": [{"ring": [[0, 0], [8, 0], [8, 6], [0, 6]], "slope": 30, "offset": 3.0, "overhang": 0.3}]}), "roof")
for f in (DOOR, SHELF, VENT):
    need(write("define_family", {"family": f}), f["name"])

need(write("create_elements", {"cat": "comp", "items": [
    {"family": "Own Leaf Door", "type": "Std", "host": f"wall:{wall}", "at": [2, 0, 0.1], "values": {"LeafT": 0.06, "LeafMat": "Steel"}},
    {"family": "Own Leaf Door", "type": "Std", "host": f"wall:{wall}", "at": [6, 0, 0]}]}), "door component")
need(write("create_elements", {"cat": "comp", "level": "Level 2", "items": [
    {"family": "Marked Shelf", "type": "Std", "at": [1, 2, 0.25], "rotation": 15}]}), "shelf")
need(write("create_elements", {"cat": "comp", "items": [
    {"family": "Roof Vent", "type": "Std", "at": [4, 2, 4.4], "rotation": 30, "values": {"Rise": 0.7}}]}), "vent")

by_family = {r.get("name"): r.get("id") for r in rows(
    "SELECT f.name name, max(c.id) id FROM comp c JOIN comp_type t ON t.id=c.ctype JOIN comp_family f ON f.id=t.family GROUP BY f.id")}
shelf = by_family.get("Marked Shelf")
run("tool", "elem_describe", json.dumps({"ref": f"comp:{shelf}"}), "--project", str(project))
# a component has no number of its own in this release: its mark is a project parameter
need(write("add_param", {"name": "mark", "ptype": "text", "cats": ["comp"]}), "parameter mark")
need(write("elem_set", {"ref": f"comp:{shelf}", "name": "mark", "value": "P7"}), "mark of the shelf")

# a drawn door whose leaf is made thicker for it alone
need(write("create_elements", {"cat": "door", "items": [{"wall": f"wall:{wall}", "along": 4, "width": 0.9, "height": 2.1}]}), "drawn door")
drawn = rows("SELECT max(id) id FROM opening")[0].get("id")
run("tool", "elem_describe", json.dumps({"ref": f"opening:{drawn}"}), "--project", str(project))
door = rows("SELECT min(id) id FROM comp")[0].get("id")
for ref in (f"comp:{door}", f"comp:{shelf}"):
    need(write("elem_set", {"ref": ref, "name": "mirror", "value": "yes"}), f"mirror of {ref}")
need(write("elem_set_type", {"ref": f"opening:{drawn}", "type": "Std"}), "type of the drawn door")
run("tool", "elem_describe", json.dumps({"ref": f"opening:{drawn}"}), "--project", str(project))
need(write("elem_set", {"ref": f"opening:{drawn}", "name": "LeafT", "value": "0.055"}), "leaf of the drawn door")
for name, value in (("LeafMat", "Steel"), ("swing_side", "yes"), ("swing_hinge", "yes"), ("sill", "0.05"), ("mark", "D9")):
    need(write("elem_set", {"ref": f"opening:{drawn}", "name": name, "value": value}), f"{name} of the drawn door")

for ref in [f"comp:{r['id']}" for r in rows("SELECT id FROM comp ORDER BY id") if "id" in r] + [f"opening:{drawn}", f"wall:{wall}"]:
    said[ref] = {t: run("tool", t, json.dumps({"ref": ref}), "--project", str(project)).stdout for t in ("elem_describe", "get_element")}
said["quantities"] = run("tool", "quantities", json.dumps({"group_by": "type"}), "--project", str(project)).stdout
for q in ("SELECT * FROM meta", "SELECT * FROM comp", "SELECT * FROM comp_type", "SELECT * FROM comp_qty", "SELECT * FROM prop",
          "SELECT * FROM opening", "SELECT * FROM opening_comp", "SELECT * FROM pparam", "SELECT * FROM pparam_val", "SELECT * FROM wall", "SELECT * FROM wall_qty", "SELECT * FROM roof_qty", "SELECT id, name, def FROM comp_family",
          "SELECT * FROM roof", "SELECT name FROM sqlite_master WHERE type='table'"):
    said[q] = rows(q)
    print("OLD-VALUES", q, json.dumps(said[q], default=str)[:3000])

db = sqlite3.connect(project)
db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
db.close()
data = project.read_bytes()
(out / "house_2.1.4_values.ddc.z").write_bytes(zlib.compress(data, 9))
(out / "said.json").write_text(json.dumps(said, indent=1, default=str), encoding="utf-8")
print("OLD-VALUES bytes", len(data), "packed", (out / "house_2.1.4_values.ddc.z").stat().st_size, "not made:", failed)
sys.exit(1 if failed else 0)
