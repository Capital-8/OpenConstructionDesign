#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""One small project written by each public release, for the old-file tests.

Runs on a clean runner only: it downloads and executes release binaries.
`old_formats.py OUT TAG...`, newest tag first (its IFC export feeds the older ones).
`old_formats.py --back OUT TAG NEW_DDC`: the other direction, a file of this build edited
by the released TAG and opened here again.
"""
import json
import sqlite3
import subprocess
import sys
import tarfile
import zlib
from pathlib import Path

REPO = "datadrivenconstruction/OpenConstructionDesign"
TABLES = ["wall", "opening", "slab", "room", "sheet"]

HOUSE_LUA = """
local function w(x0, y0, x1, y1)
  return wall{a = vec3(x0, y0, 0), b = vec3(x1, y1, 0), height = 3}
end
local south = w(0, 0, 10, 0)
w(10, 0, 10, 6)
local north = w(10, 6, 0, 6)
w(0, 6, 0, 0)
door{wall = south, at = 2}
window{wall = north, at = 3}
room{at = vec3(5, 3, 0), name = "Living", number = "101"}
"""
# up to 1.5.0-preview.1 a wall takes from/to
HOUSE_LUA_OLD = HOUSE_LUA.replace("wall{a = ", "wall{from = ").replace(", b = vec3(x1", ", to = vec3(x1")
# a release opens an IFC only to run a script on it: one small solid aside
MARKER_LUA = """
part("marker", extrude({{0, 0}, {1, 0}, {1, 1}, {0, 1}}, vec3(20, 0, 0), vec3(20, 0, 1)), "concrete #cccccc")
"""
STEPS = [
    ("create_room", {"title": "Room", "rect": [0, 0, 10, 6],
                     "doors": [{"wall_side": "south"}], "windows": [{"wall_side": "north"}]}),
    ("create_elements", {"title": "Floor", "cat": "floor",
                         "items": [{"outer": [[0, 0], [10, 0], [10, 6], [0, 6]]}]}),
    ("create_drawing_set", {"title": "Sheets"}),
]


def run(cmd, log):
    p = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=600)
    log.write(f"$ {' '.join(str(c) for c in cmd)}\n{p.stdout[-2000:]}{p.stderr[-2000:]}exit {p.returncode}\n")
    return p.returncode == 0, p.stdout + p.stderr


def program(tag, work, log):
    d = work / tag
    d.mkdir(parents=True)
    ok, _ = run(["gh", "release", "download", tag, "-R", REPO, "-p", "*linux-x64.tar.gz", "-D", d], log)
    if not ok:
        return None
    for a in d.glob("*.tar.gz"):
        with tarfile.open(a) as t:
            t.extractall(d / "x", filter="data")
    return next((p for p in (d / "x").rglob("ddc") if p.is_file()), None)


def figures(path):
    db = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    have = {r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    version = db.execute("SELECT value FROM meta WHERE key='schema_version'").fetchone()[0]
    counts = [db.execute(f"SELECT count(*) FROM {t}").fetchone()[0] if t in have else 0 for t in TABLES]
    volume = 0.0
    if "wall_qty" in have:
        volume = db.execute("SELECT coalesce(sum(volume), 0) FROM wall_qty").fetchone()[0]
    db.close()
    return [version, *counts, f"{volume:.6f}"]


def keep(path, tag, route, out, rows):
    f = figures(path)
    (out / f"{path.name}.z").write_bytes(zlib.compress(path.read_bytes(), 9))
    rows.append([path.name, tag, route, *f])


# what the released build changes on purpose; every other value must come through
EDITS = [
    ("wall", {"height"}, {"filter": "wall"}, {"height": 3.2}),
    ("opening", {"width", "along"}, {"filter": "door"}, {"width": 1.0}),
    ("slab", {"offset"}, {"filter": "floor"}, {"offset": -0.05}),
]
# derived, journal, or rewritten with the size of an element: rows are only counted
COUNTED = ("op", "meta", "join_cache")


def lost(before, after, edited):
    """Tables of `before` with fewer rows, or with rows gone over the columns not edited."""
    db = sqlite3.connect(":memory:")
    db.execute("ATTACH DATABASE ? AS a", [str(before)])
    db.execute("ATTACH DATABASE ? AS b", [str(after)])
    have = {r[0] for r in db.execute("SELECT name FROM b.sqlite_master WHERE type='table'")}
    out = []
    for (t,) in db.execute("SELECT name FROM a.sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchall():
        n = db.execute(f'SELECT count(*) FROM a."{t}"').fetchone()[0]
        if not n or t == "join_cache":
            continue
        m = db.execute(f'SELECT count(*) FROM b."{t}"').fetchone()[0] if t in have else 0
        if m < n:
            out.append(f"{t}: {n} rows, then {m}")
            continue
        if t in COUNTED or t.endswith("_qty") or t.startswith("comp"):
            continue
        cols = [r[1] for r in db.execute(f"PRAGMA a.table_info('{t}')") if r[1] not in edited.get(t, ())]
        names = ",".join(f'"{c}"' for c in cols)
        gone = db.execute(f'SELECT count(*) FROM (SELECT {names} FROM a."{t}" EXCEPT SELECT {names} FROM b."{t}")').fetchone()[0]
        if gone:
            out.append(f"{t}: {gone} rows changed")
    db.close()
    return out


def meta(path, key):
    db = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    row = db.execute("SELECT CAST(value AS INTEGER) FROM meta WHERE key=?", [key]).fetchone()
    db.close()
    return row[0] if row else None


def back(out, tag, new):
    out.mkdir(parents=True)
    work = out.parent / "old_back_work"
    work.mkdir()
    (work / "marker.lua").write_text(MARKER_LUA)
    with (out / "back.log").open("w") as log:
        def must(cmd):
            ok, text = run(cmd, log)
            if not ok:
                sys.exit(f"{' '.join(str(c) for c in cmd)}\n{text[-2000:]}")

        sample = work / "c.ddc"
        must([new, "run", "--new", Path("examples/family_house.lua").resolve(), "--out", work / "a.ddc"])
        _, floor = STEPS[1]
        must([new, "tool", "create_elements", json.dumps(floor), "--project", work / "a.ddc", "--out", work / "b.ddc"])
        must([new, "tool", "create_drawing_set", json.dumps(STEPS[2][1]), "--project", work / "b.ddc", "--out", sample])
        old = program(tag, work, log)
        if old is None:
            sys.exit(f"{tag}: no program")
        must([old, "new", work / "own.ddc"])
        reads, asks = meta(work / "own.ddc", "schema_version"), meta(sample, "min_reader")
        if asks and asks > reads:
            ok, text = run([old, "info", sample, "--verify"], log)
            if ok or "newer than supported" not in text:
                sys.exit(f"{tag} reads {reads}, the file asks {asks}: no clear refusal\n{text[-2000:]}")
            print(f"refused as intended: {tag} reads {reads}, the file asks {asks}")
            return 0
        last, edited = sample, {}
        for i, (table, cols, target, values) in enumerate(EDITS):
            nxt = work / f"edit{i}.ddc"
            args = {"title": f"edit {table}", "target": target, "set": values}
            must([old, "tool", "update_elements", json.dumps(args), "--project", last, "--out", nxt])
            last, edited[table] = nxt, cols
        again = work / "again.ddc"
        must([new, "info", last, "--verify"])
        must([new, "run", last, work / "marker.lua", "--out", again])
        for f in (sample, last, again):
            (out / f.name).write_bytes(f.read_bytes())
        wrong = [f"saved by {tag}: {x}" for x in lost(sample, last, edited)]
        wrong += [f"opened here again: {x}" for x in lost(last, again, {})]
        print("\n".join(wrong) or f"nothing lost through {tag}")
        return 1 if wrong else 0


def write_manifest(out, rows):
    head = ["file", "release", "route", "format", *TABLES, "wall_volume"]
    (out / "manifest.tsv").write_text("".join("\t".join(str(c) for c in r) + "\n" for r in [head, *rows]))


def by_tool(ddc, tag, d, empty, log):
    """The file the tools of a release write, when they give it walls."""
    last = d / "0.ddc"
    run([ddc, "new", last], log)
    for i, (name, args) in enumerate(STEPS, 1):
        nxt = d / f"{i}.ddc"
        ok, _ = run([ddc, "tool", name, json.dumps(args), "--project", last, "--out", nxt], log)
        if ok and nxt.is_file():
            last = nxt
        else:
            empty.append(f"{tag}: {name} refused")
    return last if last.name != "0.ddc" and figures(last)[1] else None


def one(tag, work, out, ifc, rows, empty, log):
    ddc = program(tag, work, log)
    if ddc is None:
        empty.append(f"{tag}: no program")
        return
    _, help_text = run([ddc, "--help"], log)
    d = work / tag
    target = d / f"house_{tag}.ddc"
    route = None
    if "ddc tool " in help_text:
        made = by_tool(ddc, tag, d, empty, log)
        if made:
            made.rename(target)
            route = "tool"
    if route is None and "run --new" in help_text:
        for script in ("house.lua", "house_old.lua"):
            ok, _ = run([ddc, "run", "--new", work / script, "--out", target], log)
            if ok and figures(target)[1]:
                route = "script"
                break
            target.unlink(missing_ok=True)
    if route:
        keep(target, tag, route, out, rows)
    if ifc.is_file():
        second = d / f"ifc_{tag}.ddc"
        ok, _ = run([ddc, "run", ifc, work / "marker.lua", "--out", second], log)
        if ok and figures(second)[1]:
            keep(second, tag, "ifc", out, rows)
    elif route:
        run([ddc, "open", target, "--export", "ifc", ifc], log)


def main():
    out = Path(sys.argv[1]).resolve()
    work = out.parent / "old_formats_work"
    out.mkdir(parents=True)
    work.mkdir()
    (work / "house.lua").write_text(HOUSE_LUA)
    (work / "marker.lua").write_text(MARKER_LUA)
    (work / "house_old.lua").write_text(HOUSE_LUA_OLD)
    ifc = work / "house.ifc"
    rows, empty = [], []
    log = (out / "log.txt").open("w")
    for tag in sys.argv[2:]:
        log.write(f"== {tag}\n")
        made = len(rows)
        # one broken release must not lose the files of the others
        try:
            one(tag, work, out, ifc, rows, empty, log)
        except Exception as e:
            empty.append(f"{tag}: {e!r}")
        if len(rows) == made:
            empty.append(f"{tag}: no file written")
        write_manifest(out, rows)
    log.write("\n".join(empty) + "\n")
    print((out / "manifest.tsv").read_text())
    print("\n".join(empty))
    return 0 if rows else 1


if __name__ == "__main__":
    if sys.argv[1] == "--back":
        sys.exit(back(Path(sys.argv[2]).resolve(), sys.argv[3], Path(sys.argv[4]).resolve()))
    sys.exit(main())
