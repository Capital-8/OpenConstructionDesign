# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Memory of the 3D bench over time (Windows): `measure_3d_memory.py <folder with exe-<name>>`, one JSON line a run."""
import ctypes, json, os, subprocess, sys, tempfile, time
from ctypes import wintypes

import perf_budget as pb

# version, elements, frames a phase, placement culling as the version starts it
SMALL = [("train", 20000, 20, True), ("repaired", 20000, 20, True), ("v2.1.2", 20000, 20, True)]
TRAINS = [("repaired", 100000, 20, True), ("train", 100000, 20, True)]
OLD = [("v2.1.2", 100000, 5, True)]
RUNS = {"20000": SMALL + SMALL[::-1] + SMALL + [("repaired", 250000, 5, True)],
        "100000": TRAINS + OLD + TRAINS[::-1] + TRAINS + OLD}[os.environ["MEASURE_SIZE"]]
RUN_S, MB = 2400, 1e6


class Counters(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(n, ctypes.c_size_t) for n in (
        "peak_ws", "ws", "a", "b", "c", "d", "pagefile", "peak_pagefile", "private")]


def memory(handle):
    c = Counters(cb=ctypes.sizeof(Counters))
    ok = ctypes.windll.kernel32.K32GetProcessMemoryInfo(wintypes.HANDLE(handle), ctypes.byref(c), c.cb)
    return c if ok else None


def once(folder, name, elements, frames, cull):
    out = os.path.abspath("bench_line.jsonl")
    if os.path.exists(out):
        os.remove(out)
    exe = os.path.abspath(os.path.join(folder, "exe-" + name, "ddc-app.exe"))
    env = {**os.environ, pb.BENCH_START: "app", **({} if cull else {"DDC_PLACE_CULL": "0"})}
    t0, curve, last, ended = time.time(), [], None, "by itself"
    with tempfile.TemporaryFile() as log:
        p = subprocess.Popen([exe, "--bench", f"synthetic:{elements}", "--frames", str(frames), "--size", "640x360", "--bench-jsonl", out],
                             stdout=log, stderr=subprocess.STDOUT, env=env)
        while p.poll() is None:
            m = memory(int(p._handle))
            if m and m.ws:
                last = m
                curve.append((round(time.time() - t0, 1), round(m.ws / MB), round(m.private / MB)))
            if time.time() - t0 > RUN_S:
                p.kill()
                ended = f"stopped after {RUN_S} s"
            time.sleep(0.5)
        log.seek(0)
        tail = log.read().decode(errors="replace")[-300:]
    raw = {}
    if os.path.exists(out):
        with open(out, encoding="utf-8") as f:
            raw = json.loads(f.read().splitlines()[-1])
    step = max(1, len(curve) // 60)
    return {"version": name, "elements": elements, "frames": frames, "culling": cull, "ended": ended, "exit": p.returncode,
            "peak_ws_mb": round(last.peak_ws / MB) if last else None, "peak_private_mb": round(last.peak_pagefile / MB) if last else None,
            "highest_at_s": max(curve, key=lambda x: x[2])[0] if curve else None, "secs": round(time.time() - t0, 1),
            "curve_s_ws_private": curve[::step], "raw": raw, "tail": "" if raw else tail}


for run in RUNS:
    r = once(sys.argv[1], *run)
    print("MEMORY", json.dumps(r), flush=True)
    with open("figures.jsonl", "a", encoding="utf-8") as f:
        f.write(json.dumps(r) + "\n")
