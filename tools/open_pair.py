# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The IFC open test of two commits in turn on one machine, every stage printed (measuring branch only).
  open_pair.py <tree a> <name a> <tree b> <name b> <rounds> <profile>...   profile: debug or release"""
import json, os, re, shutil, statistics, subprocess, sys

TEST = "open_time_of_big_files_per_stage_within_budget"
trees, rounds, profiles = [(sys.argv[2], sys.argv[1]), (sys.argv[4], sys.argv[3])], int(sys.argv[5]), sys.argv[6:]
env = {**os.environ, "CARGO_TARGET_DIR": os.path.abspath("target_pair")}
short = []


def build(tree, name, profile):
    p = subprocess.run(["cargo", "test", "-q", "--locked", "-p", "ddc-io", "--lib", "--no-run", "--message-format=json"]
                       + (["--release"] if profile == "release" else []), cwd=tree, env=env, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if p.returncode:
        raise SystemExit(f"{name} {profile}: build failed")
    exe = [m["executable"] for m in map(json.loads, p.stdout.splitlines()) if m.get("executable")][-1]
    to = os.path.abspath(f"{name}_{profile}.exe")
    shutil.copy(exe, to)
    return to


for profile in profiles:
    exes = {n: build(t, n, profile) for n, t in trees}
    got = {n: [] for n in exes}
    for r in range(rounds):
        for name, tree in trees if r % 2 == 0 else trees[::-1]:
            p = subprocess.run([exes[name], TEST, "--nocapture", "--test-threads", "1"], cwd=os.path.join(tree, "crates", "io"),
                               capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=1800)
            out = p.stdout + p.stderr
            v = {}
            m = re.search(r"OPEN-TIME foreign100k: .*? plan elements \| (.*) \| total ([\d.]+) s", out)
            s = re.search(r"OPEN-TIME foreign100k stages: (.*)", out)
            w = re.search(r"OPEN-TIME foreign100k save ([\d.]+) s", out)
            if m and s:
                v = {**{"PHASE " + a: float(b) for a, b in re.findall(r"(\w+) ([\d.]+)", m[1])}, "TOTAL": float(m[2])}
                for a, b in re.findall(r"(\w+) ([\d.]+)", s[1]):
                    v["  " + a] = v.get("  " + a, 0) + float(b)
                if w:
                    v["SAVE"] = float(w[1])
                got[name].append(v)
            over = re.findall(r"(?:model build|open) took .*", out)
            print(f"{profile} round {r + 1} {name} exit {p.returncode} {over} {json.dumps(v)}", flush=True)
            if not v:
                print(out[-1500:], flush=True)
    a, b = trees[0][0], trees[1][0]
    keys = list(dict.fromkeys(k for n in got for v in got[n] for k in v))
    for k in keys:
        x, y = ([v[k] for v in got[n] if k in v] for n in (a, b))
        if x and y:
            mx, my = statistics.median(x), statistics.median(y)
            spread = max((max(z) - min(z)) / statistics.median(z) if statistics.median(z) else 0 for z in (x, y))
            print(f"RESULT {profile:7} {k:16} {a} {mx:7.2f} s  {b} {my:7.2f} s  {(my / mx - 1) * 100 if mx else 0:+6.1f} %  spread {spread * 100:4.1f} %  {x} | {y}")
        else:
            print(f"RESULT {profile:7} {k:16} only one side: {a} {x} | {b} {y}")
    short += [f"{profile} {n}: {len(v)} runs" for n, v in got.items() if len(v) < 3]
if short:
    raise SystemExit(f"fewer than 3 runs: {short}")
