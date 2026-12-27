"""Probe, never joins: time and SQL statements per stage of opening a plan and of the first window
frames, two versions in turn on one machine. patch(tree) works on any version since 2.1.2."""
import os, re, shutil, statistics, subprocess, sys
from pathlib import Path

# functions whose top-level statements are timed one by one (nested ones are inside their caller)
FNS = [
    ("shell.rs", r"pub fn ui\(&mut self, ctx"),
    ("shell/panels.rs", r"fn panel_docks\("),
    ("shell/panels.rs", r"fn panel_views\("),
    ("plan_view.rs", r"pub fn show\(&mut self, ui"),
    ("editor.rs", r"pub fn replace_model\("),
    ("editor.rs", r"fn swap_model\("),
    ("editor.rs", r"pub fn reload\(&mut self\)"),
    ("elem/big_model.rs", r"fn frame\(&mut self\) -> \(f64, bool\)"),
]
PHASES = ["open", "frame1", "frame2", "frame3", "frame4"]


def instrument(path, sig):
    lines = path.read_text(encoding="utf-8").split("\n")
    at = next((i for i, l in enumerate(lines) if re.search(sig, l)), None)
    if at is None:
        sys.exit(f"{path}: no function {sig}")
    indent = len(lines[at]) - len(lines[at].lstrip())
    body = " " * (indent + 4)
    start = at
    while not lines[start].rstrip().endswith("{"):
        start += 1
    end = next(i for i in range(start + 1, len(lines)) if lines[i] == " " * indent + "}")
    name = re.search(r"fn (\w+)", lines[at]).group(1)
    out, prev, n = [], "{", 0
    for i in range(start + 1, end):
        l = lines[i]
        s = l.strip()
        if l.startswith(body) and len(l) > len(body) and l[len(body)].isalpha() and not s.startswith("else") \
                and prev.endswith(("{", ";", "}")):
            head = s[:70].replace("\\", "\\\\").replace('"', '\\"')
            out.append(f'{body}__lap.at("{name} > {head}");')
            n += 1
        out.append(l)
        if s and not s.startswith("//"):
            prev = re.sub(r"\s+//.*$", "", s)
    out.insert(0, f"{body}let mut __lap = crate::probe_lap::Lap::default();")
    lines[start + 1:end] = out
    path.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print(f"{path}: {name}: {n} stages")


def patch(tree):
    src, own = Path(tree) / "crates/app/src", Path(__file__).parent
    for file, sig in FNS:
        instrument(src / file, sig)
    shutil.copy(own / "stage_probe_lap.rs", src / "probe_lap.rs")
    shutil.copy(own / "stage_probe_test.rs", src / "elem/stage_probe.rs")
    for f, decl in ((src / "lib.rs", "mod probe_lap;\n"), (src / "elem/mod.rs", "#[cfg(test)]\nmod stage_probe;\n")):
        f.write_text(f.read_text(encoding="utf-8") + decl, encoding="utf-8", newline="\n")


def probe(exe, tree, mode, n, file):
    env = dict(os.environ, DDC_PLAN_MODE=mode, DDC_SCALE_N=str(n), DDC_PLAN_FILE=str(file))
    p = subprocess.run([exe, "--ignored", "--nocapture", "--exact", "elem::stage_probe::stage_probe"],
                       cwd=Path(tree) / "crates/app", env=env, capture_output=True, text=True, errors="replace")
    if p.returncode:
        sys.exit(p.stdout[-3000:] + p.stderr[-3000:])
    return [l.split("\t") for l in p.stdout.splitlines() if l.startswith(("STAGE\t", "PERF\t", "TOTAL\t"))]


def run(sides, temp):
    """sides: [(label, exe, tree)], the older version first."""
    times, sql = {}, {}
    for n in (100000, 250000):
        files = []
        for k, (label, exe, tree) in enumerate(sides):
            files.append(Path(temp) / f"{k}-{n}.ddc")
            probe(exe, tree, "build", n, files[k])
        for rnd in range(1, 13):
            # every second round the other way round: a drifting machine favours nobody
            for k in (0, 1) if rnd % 2 else (1, 0):
                label, exe, tree = sides[k]
                now = Path(temp) / "now.ddc"
                shutil.copy(files[k], now)
                for kind, phase, key, ms, _ in probe(exe, tree, "time", n, now):
                    print(f"round {rnd} {label} {n}\t{kind}\t{phase}\t{key}\t{ms}", flush=True)
                    times.setdefault((n, kind, phase, key), ([], []))[k].append(float(ms))
        for k, (label, exe, tree) in enumerate(sides):
            now = Path(temp) / "now.ddc"
            shutil.copy(files[k], now)
            # counting slows the statements down, so it has a run of its own
            for kind, phase, key, _, stmts in probe(exe, tree, "count", n, now):
                if kind != "PERF":
                    sql.setdefault((n, kind, phase, key), [0, 0])[k] = int(stmts)
    table(sides, times, sql)


def table(sides, times, sql):
    a, b = sides[0][0], sides[1][0]
    med = lambda v: statistics.median(v) if v else 0.0
    order = {p: i for i, p in enumerate(PHASES + ["open+frame1", "open..frame4"])}
    for n in (100000, 250000):
        print(f"\n== {n}: medians of 12 rounds, ms {a} -> {b}, SQL statements {a} -> {b}")
        for kind in ("TOTAL", "STAGE", "PERF"):
            keys = sorted((k for k in times if k[0] == n and k[1] == kind),
                          key=lambda k: (order.get(k[2], 9), -abs(med(times[k][1]) - med(times[k][0]))))
            for k in keys:
                x, y = med(times[k][0]), med(times[k][1])
                q = sql.get(k, [0, 0])
                if kind == "TOTAL" or max(x, y) >= 1.0 or q[0] != q[1]:
                    only = "" if times[k][0] and times[k][1] else f"  (only in {a if times[k][0] else b})"
                    print(f"{kind} {k[2]:13} {x:9.1f} -> {y:9.1f} {y - x:+8.1f}  sql {q[0]:6} -> {q[1]:6}  {k[3]}{only}")


if __name__ == "__main__":
    if sys.argv[1] == "patch":
        patch(sys.argv[2])
    else:
        it = sys.argv[2:-1]
        run([tuple(it[0:3]), tuple(it[3:6])], sys.argv[-1])
