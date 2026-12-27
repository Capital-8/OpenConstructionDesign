# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: generation time of every bench brief before and after the egress doors. Never joins."""
import os, subprocess

os.environ["CARGO_TARGET_DIR"] = os.path.abspath("target-probe")
MAIN = '''#[path = "../bench/suite.rs"]
#[allow(dead_code)]
mod suite;
use ddc_gen::project::{build_project, parse_spec};

fn main() {
    for b in suite::load_briefs() {
        let Ok(s) = parse_spec(&b.spec) else { continue };
        let (mut best, mut ground) = (f64::MAX, (0, 0));
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let Ok(p) = build_project(&s) else { break };
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            let l = &p.storeys[0].layout;
            ground = (l.rooms.len(), l.openings.iter().filter(|o| o.door).count());
        }
        println!("T {} {best:.2} rooms {} doors {}", b.name, ground.0, ground.1);
    }
}
'''


def run(cmd, cwd):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return r.returncode, r.stdout, r.stderr


bins = {}
for sha in ["588f8a933", "9f37655d5"]:
    d = os.path.abspath(f"../w-{sha}")
    if run(["git", "worktree", "add", "--detach", d, sha], ".")[0]:
        run(["git", "fetch", "origin", "fix/egress-doors-214"], ".")
        code, _, err = run(["git", "worktree", "add", "--detach", d, sha], ".")
        assert code == 0, err
    open(f"{d}/crates/gen/examples/probe_time.rs", "w", encoding="utf-8").write(MAIN)
    code, _, err = run(["cargo", "build", "--release", "-q", "-p", "ddc-gen", "--example", "probe_time"], d)
    assert code == 0, err[-3000:]
    exe = f"target-probe/release/examples/probe_time{'.exe' if os.name == 'nt' else ''}"
    os.replace(exe, f"time-{sha}.exe")
    bins[sha] = (os.path.abspath(f"time-{sha}.exe"), d)

got = {sha: {} for sha in bins}
for _ in range(3):  # alternate, so a slow spell of the machine hits both
    for sha, (exe, d) in bins.items():
        code, out, err = run([exe], d)
        assert code == 0, err[-3000:]
        for line in out.splitlines():
            if line.startswith("T "):
                _, name, ms, rest = line.split(" ", 3)
                old = got[sha].get(name)
                got[sha][name] = (min(float(ms), old[0]) if old else float(ms), rest)

a, b = got.values()
both = [n for n in a if n in b]
for n in sorted(both, key=lambda n: -int(a[n][1].split()[1]))[:12] + ["form_ziggurat", "courtyard_block"]:
    if n in a and n in b:
        print(f"TIME {n}: {a[n][0]:.1f} -> {b[n][0]:.1f} ms ({(b[n][0] / a[n][0] - 1) * 100:+.1f} %) | {a[n][1]} -> {b[n][1]}")
sa, sb = sum(a[n][0] for n in both), sum(b[n][0] for n in both)
print(f"TIME all {len(both)} briefs: {sa:.0f} -> {sb:.0f} ms ({(sb / sa - 1) * 100:+.1f} %)")
worst = max(both, key=lambda n: b[n][0] / a[n][0])
print(f"TIME worst: {worst} {a[worst][0]:.1f} -> {b[worst][0]:.1f} ms")
