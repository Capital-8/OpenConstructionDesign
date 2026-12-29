#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The open time of big files, judged against the released version on the same machine.

Shared runners differ by half, so seconds alone say nothing. ci_archive.py builds the test of the
release tag beside the head (with the head's own test file, so both open the same files) and the
budget step runs the two by turns, three times each, and compares the medians.
"""
import os
import re
import shutil
import statistics
import subprocess
import sys
import json

# v2.1.4: a commit id is the hash of what gets built
REF = "05596b3a14afa1454d1836f97d7fbf04897e7464"
TEST = "open_time_of_big_files_per_stage_within_budget"
SOURCE = "crates/io/src/ifc/import/tests_any/open_time.rs"
BINARY = "target/open-time-ref/ddc_io_ref" + (".exe" if os.name == "nt" else "")
FILES = ("foreign100k", "roundtrip2k")
TOTAL_GAIN = 1.05
STAGE_GAIN = 1.15
STAGE_FROM_S = 2.0
# model build of the 100k file: held while the release itself has room under it
MODEL_MAX_S, MODEL_REF_S = 45.0, 40.0
TOTAL_MAX_S = 150.0
TURNS = 3

_LINE = re.compile(r"OPEN-TIME (\S+): .*\| model ([\d.]+) \|.*\| total ([\d.]+) s")
_STAGES = re.compile(r"OPEN-TIME (\S+) stages: (.*)")


def build_ref(root):
    """The test binary of REF, put at BINARY under `root`; raises when it cannot be built."""
    # the same paths on every run, or the compile cache never hits
    work = os.path.join(root, os.path.dirname(BINARY))
    tree = os.path.join(work, "tree")
    subprocess.run(["git", "fetch", "-q", "--depth", "1", "origin", REF], cwd=root, check=True)
    subprocess.run(["git", "worktree", "add", "-q", "--force", "--detach", tree, REF], cwd=root, check=True)
    try:
        shutil.copyfile(os.path.join(root, SOURCE), os.path.join(tree, SOURCE))
        cmd = ["cargo", "test", "-p", "ddc-io", "--lib", "--locked", "--no-run", "--message-format=json-render-diagnostics"]
        print(f"+ {' '.join(cmd)}  (of {REF[:9]})", flush=True)
        out = subprocess.run(cmd, cwd=tree, check=True, stdout=subprocess.PIPE,
                             env=dict(os.environ, CARGO_TARGET_DIR=os.path.join(work, "build"))).stdout
        exes = []
        for raw in out.splitlines():
            try:
                m = json.loads(raw)
            except ValueError:
                continue
            if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
                exes.append(m["executable"])
        (exe,) = exes
        shutil.copy2(exe, os.path.join(root, BINARY))
    finally:
        subprocess.run(["git", "worktree", "remove", "--force", tree], cwd=root)
    shutil.rmtree(os.path.join(work, "build"), ignore_errors=True)
    return os.path.join(root, BINARY)


def parse(text):
    """{file: (total, model, {stage: seconds})} of one run; a file without both lines is left out."""
    totals, stages = {}, {}
    for line in text.splitlines():
        if m := _LINE.search(line):
            totals[m[1]] = (float(m[3]), float(m[2]))
        elif m := _STAGES.search(line):
            d = stages.setdefault(m[1], {})
            for name, s in (x.rsplit(" ", 1) for x in m[2].split(", ")):
                d[name] = d.get(name, 0.0) + float(s)
    return {f: (*totals[f], stages[f]) for f in totals if f in stages}


def judge(ref, head):
    """(failures, warnings, rows) of the runs of the release and of the head, each from `parse`."""
    bad, warn, rows = [], [], []
    for side, runs in (("release", ref), ("head", head)):
        for f in FILES:
            n = sum(f in r for r in runs)
            if n < TURNS:
                bad.append(f"{side}: {f} measured {n} of {TURNS} times")
    if bad:
        return bad, warn, rows
    med = statistics.median
    for f in FILES:
        a, b = med([r[f][0] for r in ref]), med([r[f][0] for r in head])
        rows.append(f"{f} total: release {a:.2f} s, head {b:.2f} s ({(b / a - 1) * 100:+.1f} %)")
        if b > a * TOTAL_GAIN:
            bad.append(f"{f}: {b:.2f} s is more than {(TOTAL_GAIN - 1) * 100:.0f} % over the release's {a:.2f} s")
        if b > TOTAL_MAX_S:
            bad.append(f"{f}: {b:.1f} s, budget {TOTAL_MAX_S:.0f} s")
        for stage in ref[0][f][2]:
            a = med([r[f][2].get(stage, 0.0) for r in ref])
            b = med([r[f][2].get(stage, 0.0) for r in head])
            if a > STAGE_FROM_S and b > a * STAGE_GAIN:
                warn.append(f"{f} stage {stage}: {a:.2f} s -> {b:.2f} s ({(b / a - 1) * 100:+.1f} %)")
    a, b = med([r[FILES[0]][1] for r in ref]), med([r[FILES[0]][1] for r in head])
    if a > MODEL_REF_S:
        rows.append(f"model build: head {b:.1f} s, information only (the release needs {a:.1f} s here)")
    elif b > MODEL_MAX_S:
        bad.append(f"100k products: model build took {b:.1f} s, budget {MODEL_MAX_S:.0f} s (release {a:.1f} s)")
    else:
        rows.append(f"model build: release {a:.1f} s, head {b:.1f} s, budget {MODEL_MAX_S:.0f} s")
    return bad, warn, rows


def run(head_exe, ref_exe, name, env, cwd, timeout=900):
    """Run both by turns; returns (libtest-like lines of the verdict, exit code)."""
    env = dict(env, DDC_OPEN_TIME_GATED="1")
    sides = {"release": (ref_exe, []), "head": (head_exe, [])}
    bad = []
    for turn in range(TURNS):
        for side in ("release", "head") if turn % 2 == 0 else ("head", "release"):
            exe, runs = sides[side]
            print(f"open_time_gate: {side} run {turn + 1}", flush=True)
            try:
                p = subprocess.run([exe, name, "--exact", "--nocapture"], cwd=cwd, env=env, timeout=timeout,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                text, rc = p.stdout.decode("utf-8", "replace"), p.returncode
            except (OSError, subprocess.TimeoutExpired) as e:
                text, rc = str(e), 1
            sys.stdout.buffer.write("".join(f"  {side} | {x}\n" for x in text.splitlines()).encode("utf-8"))
            sys.stdout.flush()
            if rc or "1 passed" not in text:
                bad.append(f"{side} run {turn + 1} did not pass (exit code {rc})")
            runs.append(parse(text))
    failed, warn, rows = judge(sides["release"][1], sides["head"][1])
    bad += failed
    for r in rows:
        print(f"open_time_gate: {r}", flush=True)
    for w in warn:
        print(f"::warning::open time, {w}", flush=True)
    return verdict(name, bad)


def verdict(name, bad):
    if not bad:
        lines = ["running 1 test", f"test {name} ... ok", "",
                 "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"]
    else:
        lines = ["running 1 test", f"test {name} ... FAILED", "", "failures:", "", f"---- {name} stdout ----", *bad, "",
                 "failures:", f"    {name}", "", "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out",
                 "error: test failed, to rerun pass `--lib ddc_io`"]
    print("\n".join(lines), flush=True)
    return [x + "\n" for x in lines], 101 if bad else 0
