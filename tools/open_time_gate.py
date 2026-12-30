#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The open time of big files, judged against the released version on the same machine.

Shared runners differ by half, so seconds alone say nothing. ci_archive.py builds the test of the
release tag beside the head (with the head's own test file, so both open the same files) and the
budget step runs the two by turns and compares the medians: the big file three times each, the short
one often enough that the release agrees with itself better than the limit it is judged by.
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
# the short file: one first pair thrown away, then this many pairs, once more if the release's spread is wide
SHORT_TURNS = 9
SHORT_ROUNDS = 2
SPREAD_MAX = 0.025

_LINE = re.compile(r"OPEN-TIME (\S+): .*\| model ([\d.]+) \|.*\| total ([\d.]+) s")
_STAGES = re.compile(r"OPEN-TIME (\S+) stages: (.*)")


def build_ref(root, features):
    """The test binary of REF with the head's cargo arguments `features`, put at BINARY under `root`;
    raises when it cannot be built. test-hooks traces every statement: on one side only it reads as slower."""
    # the same paths on every run, or the compile cache never hits
    work = os.path.join(root, os.path.dirname(BINARY))
    tree = os.path.join(work, "tree")
    subprocess.run(["git", "fetch", "-q", "--depth", "1", "origin", REF], cwd=root, check=True)
    subprocess.run(["git", "worktree", "add", "-q", "--force", "--detach", tree, REF], cwd=root, check=True)
    try:
        shutil.copyfile(os.path.join(root, SOURCE), os.path.join(tree, SOURCE))
        cmd = ["cargo", "test", "-p", "ddc-io", "--lib", "--locked", "--no-run", "--message-format=json-render-diagnostics",
               *features]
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


def spread(values):
    """How far the release is from itself: the medians of its odd and its even runs, apart, over the median."""
    return abs(statistics.median(values[0::2]) - statistics.median(values[1::2])) / statistics.median(values)


def judge(ref, head, ref_short, head_short):
    """(failures, warnings, rows) of the big file runs and of the short file runs, each a list from `parse`."""
    bad, warn, rows = [], [], []
    big, short = FILES
    groups = {big: (ref, head, TURNS), short: (ref_short, head_short, SHORT_TURNS)}
    for f, (a, b, turns) in groups.items():
        for side, runs in (("release", a), ("head", b)):
            n = sum(f in r for r in runs)
            if n < turns or n < len(runs):
                bad.append(f"{side}: {f} measured {n} of {max(turns, len(runs))} times")
    if bad:
        return bad, warn, rows
    med = statistics.median
    for f, (ra, ha, _) in groups.items():
        totals = [r[f][0] for r in ra]
        a, b = med(totals), med([r[f][0] for r in ha])
        if f == short:
            wide = spread(totals)
            rows.append(f"{f} release against itself: {wide * 100:.1f} % over {len(totals)} runs, "
                        f"{min(totals):.2f}-{max(totals):.2f} s")
            if wide > SPREAD_MAX:
                bad.append(f"{f}: not measurable here, the release differs from itself by {wide * 100:.1f} % "
                           f"(more than {SPREAD_MAX * 100:.1f} %) after {len(totals)} runs")
        else:
            rows.append(f"{f} release against itself: {min(totals):.2f}-{max(totals):.2f} s "
                        f"({(max(totals) - min(totals)) / a * 100:.1f} %)")
        rows.append(f"{f} total: release {a:.2f} s, head {b:.2f} s ({(b / a - 1) * 100:+.1f} %)")
        if b > a * TOTAL_GAIN:
            bad.append(f"{f}: {b:.2f} s is more than {(TOTAL_GAIN - 1) * 100:.0f} % over the release's {a:.2f} s")
        if b > TOTAL_MAX_S:
            bad.append(f"{f}: {b:.1f} s, budget {TOTAL_MAX_S:.0f} s")
        for stage in ra[0][f][2]:
            a = med([r[f][2].get(stage, 0.0) for r in ra])
            b = med([r[f][2].get(stage, 0.0) for r in ha])
            if a > STAGE_FROM_S and b > a * STAGE_GAIN:
                warn.append(f"{f} stage {stage}: {a:.2f} s -> {b:.2f} s ({(b / a - 1) * 100:+.1f} %)")
    a, b = med([r[big][1] for r in ref]), med([r[big][1] for r in head])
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
    exes = {"release": ref_exe, "head": head_exe}
    bad = []

    def turns(count, short, start=0):
        got = {"release": [], "head": []}
        e = dict(env, DDC_OPEN_TIME_SHORT="1") if short else env
        for turn in range(start, start + count):
            for side in ("release", "head") if turn % 2 == 0 else ("head", "release"):
                label = f"{side} {'short' if short else 'big'} run {turn + 1}"
                print(f"open_time_gate: {label}", flush=True)
                try:
                    p = subprocess.run([exes[side], name, "--exact", "--nocapture"], cwd=cwd, env=e, timeout=timeout,
                                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                    text, rc = p.stdout.decode("utf-8", "replace"), p.returncode
                except (OSError, subprocess.TimeoutExpired) as err:
                    text, rc = str(err), 1
                sys.stdout.buffer.write("".join(f"  {side} | {x}\n" for x in text.splitlines()
                                                if not short or "OPEN-TIME roundtrip2k:" in x or rc).encode("utf-8"))
                sys.stdout.flush()
                if rc or "1 passed" not in text:
                    bad.append(f"{label} did not pass (exit code {rc})")
                got[side].append(parse(text))
        return got["release"], got["head"]

    ref, head = turns(TURNS, False)
    short_ref, short_head = [], []
    for k in range(SHORT_ROUNDS):
        if k == 0:
            turns(1, True)  # the first pair warms the disk cache and is thrown away
        a, b = turns(SHORT_TURNS, True, start=1 + k * SHORT_TURNS)
        short_ref, short_head = short_ref + a, short_head + b
        totals = [r[FILES[1]][0] for r in short_ref if FILES[1] in r]
        if len(totals) < 2 or spread(totals) <= SPREAD_MAX:
            break
        print(f"open_time_gate: the release differs from itself by {spread(totals) * 100:.1f} % after "
              f"{len(totals)} runs", flush=True)
    failed, warn, rows = judge(ref, head, short_ref, short_head)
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
