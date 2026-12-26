# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Throwaway: the library tests of ddc-render in parts, each test in exactly one. Never to land.

render_parts.py plan <test exe> <lists> <out.json>    render_parts.py run <test exe> <plan.json> <part>
"""
import collections
import json
import re
import subprocess
import sys

LONG = "headless::tests::placement_culling_hides_nothing_over_cameras_cuts_and_views"
SPLIT = "headless::tests::placement_culling_hides_nothing_"
FIRST = ("headless::tests::rest_tests::", "headless::tests::shadow_tests::", "headless::tests::glass_tests::", "shadow_maps::")


def names(exe, *more):
    out = subprocess.run([exe, "--list", *more], capture_output=True, text=True, encoding="utf-8", check=True).stdout
    return [l[: -len(": test")] for l in out.splitlines() if l.endswith(": test")]


def plan(exe, lists, out):
    have = names(exe)
    assert len(have) == len(set(have)) and LONG in have, "the test list is not as expected"
    parts, taken, gone = collections.OrderedDict(first=[], long=[LONG]), {LONG}, []
    for line in open(lists, encoding="utf-8"):
        head, _, rest = line.partition(":")
        k = re.match(r"part (\d+)/", head).group(1)
        parts[k] = []
        for n in rest.split():
            if n.startswith(SPLIT) or n.startswith(FIRST):
                continue
            if n not in have:
                gone.append(n)
            elif n in taken:
                sys.exit(f"named twice: {n}")
            else:
                taken.add(n)
                parts[k].append(n)
    parts["first"] = [n for n in have if n not in taken]
    every = [n for p in parts.values() for n in p]
    assert sorted(every) == sorted(have), "a test is missing or in two parts"
    ignored = names(exe, "--ignored")
    print(f"TESTS {len(have)}, ignored {len(ignored)}: {ignored}")
    print("PARTS", {k: len(p) for k, p in parts.items()}, "sum", len(every))
    print("LISTED BUT NOT HERE", gone)
    print("FIRST", *parts["first"], sep="\n  ")
    json.dump(parts, open(out, "w", encoding="utf-8"))


def run(exe, plan_file, part):
    want = json.load(open(plan_file, encoding="utf-8"))[part]
    p = subprocess.Popen([exe, "--exact", *want], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    text = []
    for l in p.stdout:
        text.append(l)
        print(l, end="", flush=True)
    rc = p.wait()
    m = re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out(?:; finished in ([\d.]+)s)?", "".join(text))
    if not m:
        sys.exit(f"PART {part}: NOT CHECKED, no summary, exit {rc}")
    ok, bad, ign = map(int, m[-1][:3])
    print(f"PART {part}: wanted {len(want)}, passed {ok}, failed {bad}, ignored {ign}, exit {rc}, {m[-1][4]} s")
    if rc or bad or ok + ign != len(want):
        sys.exit(f"PART {part}: RED")


{"plan": plan, "run": run}[sys.argv[1]](*sys.argv[2:])
