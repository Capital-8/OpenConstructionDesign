#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Before/after table of the generator: devices, unserved items and lost rooms per typology.

    python tools/gen_table.py BEFORE/ddc AFTER/ddc [--only house_2,...] [--all-rows] [--jobs 4] [--out DIR]

Generates the same briefs with both programs (no network, no model) and prints one table per
brief: metrics, devices and open connections. Exit 1 when a fault count grew, devices got fewer,
a row of the program before is missing after, or a side failed.
"""
import argparse
import concurrent.futures as cf
import json
import os
import re
import sqlite3
import subprocess
import tempfile
from collections import Counter

BRIEFS = {
    "house_2": {"typology": "house", "floors": 2},
    "apartment_section_3": {"typology": "apartment_section", "floors": 3},
    "apartment_section_5": {"typology": "apartment_section", "floors": 5},
    "office_4": {"typology": "office", "floors": 4},
    "school_3": {"typology": "school", "floors": 3},
}
# a larger number is a fault
WORSE = ("power_unserved_rooms", "water_unserved", "water_ports_unplaced", "hvac_unserved", "hvac_lost_depth",
         "hvac_lost_shaft", "hvac_lost_spacing", "hvac_lost_window", "lux_short_rooms")
SIZE = ("rooms", "appliances", "hvac_terminals", "hvac_duct_m")
DEVICES = ("Socket Outlet", "Ceiling Light", "Light Switch", "Distribution Board", "Supply Diffuser", "Exhaust Grille",
           "Cooker", "Refrigerator", "Dishwasher", "Washing Machine", "Water Heater", "WC", "Washbasin", "Bathtub", "Shower Tray", "Sink")
POWER = ("Cooker", "Refrigerator", "Dishwasher", "Washing Machine", "Water Heater", "Socket Outlet", "Ceiling Light")
WASTE = ("WC", "Washbasin", "Bathtub", "Shower Tray", "Sink", "Dishwasher", "Washing Machine")


def read(ddc, answer):
    """Rows of one generated project: name -> number."""
    m = re.search(r'"metrics":(\{[^}]*\})', answer)
    if not m:
        raise ValueError("the answer has no metrics")
    metrics = json.loads(m.group(1))
    rows = {k: metrics[k] for k in SIZE + WORSE if k in metrics}
    db = sqlite3.connect(ddc)
    comps = db.execute("select k.id, f.name from comp k join comp_type t on t.id = k.ctype join comp_family f on f.id = t.family").fetchall()
    systems = dict(db.execute("select id, kind from mep_system"))
    ports = {(c, systems.get(s)) for c, s in db.execute("select comp, system from mep_port")}
    db.close()
    n = Counter(name for _, name in comps)
    rows.update({f"n {d}": n[d] for d in DEVICES})
    rows.update({f"open power {d}": sum(1 for i, f in comps if f == d and (i, "power") not in ports) for d in POWER})
    rows.update({f"open waste {d}": sum(1 for i, f in comps if f == d and (i, "sanitary") not in ports) for d in WASTE})
    return rows


def generate(exe, brief, stem):
    with open(stem + ".json", "w", encoding="utf-8") as f:
        json.dump({"spec": {**brief, "services": True}}, f)
    r = subprocess.run([exe, "tool", "generate_project", f"@{stem}.json", "--out", stem + ".ddc", "--force"],
                       capture_output=True, text=True, encoding="utf-8", timeout=1800)
    if r.returncode:
        raise RuntimeError(f"exit {r.returncode}: {(r.stderr or r.stdout)[:300]}")
    return read(stem + ".ddc", r.stdout)


def is_fault(key):
    return key in WORSE or key.startswith("open ")


def table(name, a, b, all_rows):
    """The table's lines and what got worse."""
    out, worse = [f"\n### {name}", "| item | before | after | change |", "|---|---:|---:|---:|"], []
    for k in dict.fromkeys([*a, *b]):
        x, y = a.get(k), b.get(k)
        if x is None or y is None:
            out.append(f"| {k} | {'-' if x is None else f'{x:g}'} | {'-' if y is None else f'{y:g}'} | {'MISSING AFTER' if y is None else 'new'} |")
            if y is None:
                worse.append(f"{name}: {k} is no longer reported")
            continue
        grew = (is_fault(k) and y > x) or (k.startswith("n ") and y < x)
        if grew:
            worse.append(f"{name}: {k} {x:g} -> {y:g}")
        if all_rows or x != y or (is_fault(k) and y):
            out.append(f"| {k} | {x:g} | {y:g} | {'' if x == y else f'{y - x:+g}'}{' WORSE' if grew else ''} |")
    if len(out) == 3:
        out.append("| no change, no fault | | | |")
    return out, worse


def unseen(sides):
    """Rows that say nothing in this run, so their silence is not taken for a good result."""
    out = [f"{k}: reported by neither program" for k in WORSE if not any(k in s for s in sides)]
    return out + [f"{d}: placed in no brief by either program" for d in DEVICES if not any(s[f"n {d}"] for s in sides)]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("before")
    ap.add_argument("after")
    ap.add_argument("--only", help="briefs, comma separated: " + ", ".join(BRIEFS))
    ap.add_argument("--all-rows", action="store_true", help="also the rows that did not change")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--out", help="folder for the generated projects (default: a temporary one)")
    o = ap.parse_args()
    names = o.only.split(",") if o.only else list(BRIEFS)
    for n in names:
        if n not in BRIEFS:
            ap.error(f"no brief {n}")
    with tempfile.TemporaryDirectory() as tmp:
        d = o.out or tmp
        os.makedirs(d, exist_ok=True)
        with cf.ThreadPoolExecutor(o.jobs) as ex:
            jobs = {(n, s): ex.submit(generate, exe, BRIEFS[n], os.path.join(d, f"{n}.{s}")) for n in names for s, exe in (("before", o.before), ("after", o.after))}
        bad, sides = [], []
        for n in names:
            errs = {s: jobs[n, s].exception() for s in ("before", "after")}
            if any(errs.values()):
                bad += [f"{n} {s}: {e}" for s, e in errs.items() if e]
                continue
            pair = [jobs[n, s].result() for s in ("before", "after")]
            sides += pair
            lines, worse = table(n, *pair, o.all_rows)
            print("\n".join(lines))
            bad += worse
    print("\n" + ("\n".join(["WORSE OR FAILED:", *bad]) if bad else "No fault count grew, no device is missing."))
    if sides and (blind := unseen(sides)):
        print("\nNOT CHECKED:\n" + "\n".join(blind))
    return bool(bad)


if __name__ == "__main__":
    raise SystemExit(main())
