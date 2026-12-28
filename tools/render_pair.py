# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Probe, never joins: the gate's render bench for several builds in turn on one machine.
Arguments: pairs of label and program."""
import json, os, statistics, subprocess, sys

FIELDS = ("cold_first_frame_ms", "device_ms", "setup_ms", "first_frame_ms", "settle_ms", "peak_memory_bytes")


def one(exe, n):
    out = f"bench_{n}.jsonl"
    if os.path.exists(out):
        os.remove(out)
    p = subprocess.run([exe, "--bench", f"synthetic:{n}", "--frames", "20", "--size", "640x360", "--bench-jsonl", out],
                       capture_output=True, text=True, timeout=1500)
    if p.returncode:
        sys.exit(f"{exe} {n}: exit {p.returncode}: {(p.stdout + p.stderr)[-1500:]}")
    r = json.loads(open(out, encoding="utf-8").read().splitlines()[-1])
    fig = {k: r[k] for k in FIELDS if r.get(k) is not None}
    fig["orbit_p50_ms"] = r["moving"]["p50_ms"]
    fig["orbit_fps"] = round(1000 / fig["orbit_p50_ms"], 2)
    return r.get("adapter"), fig


def main(rounds, versions):
    for n in (100000, 250000):
        got = {label: [] for label, _ in versions}
        for r in range(rounds):
            # the order turns every round: a machine that gets slower or faster favours nobody
            k = r % len(versions)
            for label, exe in versions[k:] + versions[:k]:
                adapter, fig = one(exe, n)
                got[label].append(fig)
                print(f"round {r + 1} {label} {n} {adapter} {json.dumps(fig)}", flush=True)
        print(f"\n== {n}: medians (min-max) of {rounds} rounds")
        print("figure | " + " | ".join(got))
        for key in got[versions[0][0]][0]:
            cells = []
            for label in got:
                v = [x[key] for x in got[label] if key in x]
                cells.append(f"{statistics.median(v):.2f} ({min(v):.2f}-{max(v):.2f})" if v else "-")
            print(f"{key} | " + " | ".join(cells))
        print(flush=True)


if __name__ == "__main__":
    main(int(os.environ.get("ROUNDS", "5")), list(zip(sys.argv[1::2], sys.argv[2::2])))
