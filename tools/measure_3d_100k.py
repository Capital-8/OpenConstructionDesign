# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The 3D scene (100k elements unless told otherwise) of three versions in turn on one machine, each run printed as it ends.
  patch <name> <tree>   lets the bench of a release start as its own app does (perf_budget.start_like_app)
  run <folder>          at least 3 rounds over exe-<name>/ddc-app.exe"""
import json, os, statistics, subprocess, sys, time

import perf_budget as pb

RUN_S, STEP_S, ROUNDS = 3600, 330 * 60, 5
SIDES = [("v2.1.2", "app"), ("train", "app"), ("v2.0.8", "own"), ("train", "full")]
if os.environ.get("THREE_PAIR_ONLY") == "true":
    SIDES = SIDES[:2]
ELEMENTS, FRAMES = os.environ.get("THREE_ELEMENTS") or "100000", os.environ.get("THREE_FRAMES") or "20"


def once(folder, name, start):
    out = os.path.abspath("bench_line.jsonl")
    if os.path.exists(out):
        os.remove(out)
    exe, t0 = os.path.abspath(os.path.join(folder, "exe-" + name, "ddc-app.exe")), time.time()
    env = {**os.environ, **({pb.BENCH_START: start} if start != "own" else {})}
    try:
        p = subprocess.run([exe, "--bench", "synthetic:" + ELEMENTS, "--frames", FRAMES, "--size", "640x360", "--bench-jsonl", out],
                           capture_output=True, text=True, errors="replace", timeout=RUN_S, env=env)
    except subprocess.TimeoutExpired:
        return {"failed": f"no result in {RUN_S} s"}
    took = round(time.time() - t0, 1)
    if p.returncode or not os.path.exists(out):
        return {"failed": f"exit {p.returncode}: {(p.stdout + p.stderr)[-400:]}", "secs": took}
    with open(out, encoding="utf-8") as f:
        raw = json.loads(f.read().splitlines()[-1])
    m = pb.re.search(rf"^{pb.BENCH_START}=(\w+)$", p.stderr, pb.re.M)
    if m:
        raw.setdefault("start", m.group(1))
    if start != "own" and raw.get("start") != start:
        return {"failed": f"started as {raw.get('start')}, not {start}", "secs": took}
    return {**pb.render_figures(raw), "settle_frames": raw.get("settle_frames"), "secs": took, "raw": raw}


def main():
    if sys.argv[1] == "patch":
        # the bench of the train knows both starts; v2.0.8 has one start for app and bench
        got = "as it is" if sys.argv[2] != "v2.1.2" else pb.start_like_app(sys.argv[3])
        if got is False:
            raise SystemExit("v2.1.2 has no start of its own")
        print(sys.argv[2], "bench start:", got)
        return
    folder, t0, got, longest = sys.argv[2], time.time(), {s: [] for s in SIDES}, 0.0
    for name in sorted({n for n, _ in SIDES}):
        with open(os.path.join(folder, "exe-" + name, "sha.txt")) as f:
            print(name, f.read().strip())
    for n in range(ROUNDS):
        r0 = time.time()
        if n >= 3 and r0 - t0 + longest > STEP_S:
            break
        for side in SIDES if n % 2 == 0 else SIDES[::-1]:
            r = once(folder, *side)
            print(f"[{time.time() - t0:6.0f}s] round {n + 1} {side[0]} start={side[1]} "
                  + json.dumps({k: v for k, v in r.items() if k != "raw"}))
            with open("figures.jsonl", "a", encoding="utf-8") as f:
                f.write(json.dumps({"round": n + 1, "version": side[0], "start_asked": side[1], **r}) + "\n")
            if "failed" not in r:
                got[side].append(r)
        longest = max(longest, time.time() - r0)
    for side in SIDES:
        for k in ("gpu_first_frame_ms", "gpu_full_ms", "orbit_fps"):
            v = [r[k] for r in got[side] if r.get(k)]
            print(f"RESULT {side[0]:7} start={side[1]:4} {k:19} median {statistics.median(v):10.3f} of {[round(x, 3) for x in v]}" if v
                  else f"RESULT {side[0]:7} start={side[1]:4} {k:19} NOT MEASURED")
    short = [f"{s[0]} {s[1]}: {len(g)}" for s, g in got.items() if len(g) < 3]
    if short:
        raise SystemExit(f"fewer than 3 runs: {short}")


main()
