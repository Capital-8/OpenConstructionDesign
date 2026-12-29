# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Probe, never joins: the gate's render bench for several builds in turn on one machine.
Arguments: pairs of label and program."""
import ctypes, json, os, statistics, subprocess, sys
from ctypes import wintypes
from pathlib import Path

# (line of crates/render/src/synth.rs after which a phase has ended, its name)
MARKS = (("    let info = rig.info.clone();\n", "device"),
         ("    let setup_ms = t0.elapsed().as_secs_f64() * 1000.0;\n", "setup"),
         ("    let (settle_ms, settle_frames, first_frame_ms) = rig.settle(&mut renderer, &cam);\n", "first+settle"),
         ("    let moving = phase_split(&ms, renderer.chunks.frame_stats());\n", "orbit"),
         ("    let still = phase_split(&ms, renderer.chunks.frame_stats());\n", "still"))


def patch(tree):
    """Makes the bench say where each phase ends."""
    path = Path(tree) / "crates/render/src/synth.rs"
    text = path.read_text(encoding="utf-8")
    for line, name in MARKS:
        if text.count(line) != 1:
            sys.exit(f"{path}: {text.count(line)} places for {line!r}")
        text = text.replace(line, f'{line}    println!("PHASE {name}");\n')
    # DDC_BENCH_HIDE: every fourth body in a category of its own, and that category hidden
    hide = "    let t0 = Instant::now();\n    let mut renderer = Renderer::new(&rig.device, rig.targets(), scene);\n"
    if text.count(hide) != 1:
        sys.exit(f"{path}: no place for the hidden category")
    text = text.replace(hide, """    let mut rig = rig;
    let hidden;
    let scene = if std::env::var_os("DDC_BENCH_HIDE").is_some() {
        let n = scene.meshes.len() + scene.instanced.len();
        hidden = scene.clone().with_cats((0..n).map(|i| if i % 4 == 0 { 6 } else { 1 }).collect());
        rig.cats[6] = 0.0;
        &hidden
    } else {
        scene
    };
""" + hide)
    path.write_text(text, encoding="utf-8", newline="\n")


class Counters(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(n, ctypes.c_size_t) for n in (
        "peak", "now", "peak_paged", "paged", "peak_nonpaged", "nonpaged", "pagefile", "peak_pagefile")]


def peak_mb(process):
    c = Counters()
    c.cb = ctypes.sizeof(c)
    ok = ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(int(process._handle)), ctypes.byref(c), c.cb)
    return round(c.peak / 1e6, 1) if ok else None

FIELDS = ("cold_first_frame_ms", "device_ms", "setup_ms", "first_frame_ms", "settle_ms", "peak_memory_bytes")


def one(exe, n):
    out = f"bench_{n}.jsonl"
    if os.path.exists(out):
        os.remove(out)
    p = subprocess.Popen([exe, "--bench", f"synthetic:{n}", "--frames", "60", "--size", "640x360", "--bench-jsonl", out],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    said, peaks = [], {}
    for line in p.stdout:
        said.append(line)
        if line.startswith("PHASE "):
            # the process peak so far: it grows in the phase that needed more than every one before
            peaks[f"peak_mb_by_{line.split(None, 1)[1].strip()}"] = peak_mb(p)
    if p.wait(timeout=60):
        sys.exit(f"{exe} {n}: exit {p.returncode}: {''.join(said)[-1500:]}")
    r = json.loads(open(out, encoding="utf-8").read().splitlines()[-1])
    fig = {k: r[k] for k in FIELDS if r.get(k) is not None}
    fig.update(peaks)
    for phase in ("moving", "still"):
        last = r[phase].get("last", {})
        for k in ("triangles", "draws", "drawn", "gpu_mb"):
            if k in last:
                fig[f"{phase}_{k}"] = last[k]
    fig["orbit_p50_ms"] = r["moving"]["p50_ms"]
    fig["orbit_p95_ms"] = r["moving"]["p95_ms"]
    fig["orbit_fps"] = round(1000 / fig["orbit_p50_ms"], 2)
    return r.get("adapter"), fig


def main(rounds, versions):
    for n, hide in [(int(x), h) for x in os.environ.get("ONLY", "100000").split(",") for h in (False, True)]:
        os.environ.pop("DDC_BENCH_HIDE", None)
        if hide:
            os.environ["DDC_BENCH_HIDE"] = "1"
        versions_n = versions
        got = {label: [] for label, _ in versions_n}
        for r in range(rounds):
            # the order turns every round: a machine that gets slower or faster favours nobody
            k = r % len(versions_n)
            for label, exe in versions_n[k:] + versions_n[:k]:
                adapter, fig = one(exe, n)
                got[label].append(fig)
                print(f"round {r + 1} {label} {n} {adapter} {json.dumps(fig)}", flush=True)
        print(f"\n== {n} hidden={hide}: medians (min-max) of {rounds} rounds")
        print("figure | " + " | ".join(got))
        for key in got[versions_n[0][0]][0]:
            cells = []
            for label in got:
                v = [x[key] for x in got[label] if key in x]
                cells.append(f"{statistics.median(v):.2f} ({min(v):.2f}-{max(v):.2f})" if v else "-")
            print(f"{key} | " + " | ".join(cells))
        print(flush=True)


if __name__ == "__main__":
    if sys.argv[1] == "patch":
        patch(sys.argv[2])
    else:
        main(int(os.environ.get("ROUNDS", "5")), list(zip(sys.argv[1::2], sys.argv[2::2])))
