# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""h01 (the 300 m tower through the tools) of the checkouts old, new and onepart in turn on one machine.

onepart is new with connect_members in one part and without the limit of a call: what the parts cost.
usage: measure_h01.py debug|release [h01|h11 <order: old,new,...>]
"""
import glob
import os
import re
import shutil
import subprocess
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
profile = sys.argv[1]
T = "crates/app/tests/app_ai_b/e2e_ai_h01_tower.rs"
which = sys.argv[2] if len(sys.argv) > 2 else "h01"
TEST = "e2e_ai_h01_tower::" + {"h01": "h01_tower", "h11": "h11_russian_tower"}[which] + "_through_the_tools_meets_every_oracle"
order = ["old", "new", "onepart", "old"] if profile == "debug" else ["old", "new", "onepart", "onepart", "new", "old", "old", "new", "onepart"]
order = sys.argv[3].split(",") if len(sys.argv) > 3 else order
dirs = list(dict.fromkeys(order))


def edit(path, pairs):
    s = open(path, encoding="utf-8", newline="").read()
    for a, b in pairs:
        assert s.count(a) == 1, (path, a, s.count(a))
        s = s.replace(a, b)
    open(path, "w", encoding="utf-8", newline="").write(s)


NOTE = '    eprintln!("MARK {}");\n'
SEND = "    s.send_turn(&mut ed, brief.clone(), view, Mode::Propose).unwrap();\n"
TAKE = ('    { let mut v = ddc_model::perf::take(); v.sort_by(|a, b| b.ms.total_cmp(&a.ms)); '
        'for p in v.iter().take(40) { eprintln!("PHASE {} {:.0} ms x{}", p.name, p.ms, p.calls); } }\n')
WAIT = '    assert!(s.wait_idle(&mut ed, LONG), "the turn did not finish");\n'
APPLY = "    let seq = apply_and_check(&mut s, &mut ed);\n"
RESULTS = "    let results = tool_results(&p);\n"
REPLY = '    for r in &results { eprintln!("REPLY {}", r.0.chars().take(700).collect::<String>().replace(\'\\n\', " ")); }\n'
FACTS = "    let facts = Facts::read(&ed.model).unwrap();\n"
COUNT = '    for c in ["steel_conn", "steel_conn_part"] { eprintln!("COUNT {c} {:?}", facts.count(c).ok()); }\n'
common = [
    (APPLY, NOTE.format("apply begins") + APPLY + NOTE.format("apply checked")),
    (RESULTS, RESULTS + REPLY), (FACTS, FACTS + COUNT)]
if "old" in dirs:
    edit(f"old/{T}", common + [
        (SEND, "    ddc_model::perf::enable(true);\n" + NOTE.format("turn begins") + SEND),
        (WAIT, WAIT + NOTE.format("turn done") + TAKE)])
for d in [x for x in dirs if x != "old"]:
    edit(f"{d}/{T}", common + [
        (SEND, NOTE.format("turn begins") + SEND),
        ("    let times: Vec<String> =", NOTE.format("turn done") + "    let times: Vec<String> =")])
if "onepart" in dirs:
    edit("onepart/crates/app/src/ai/conn_parts.rs", [("const FIRST: usize = 200;", "const FIRST: usize = usize::MAX;")])
    src = open("onepart/crates/app/src/ai/tool_progress.rs", encoding="utf-8", newline="").read()
    src, n = re.subn(r"= ddc_ai::limits::TOOL_TIME(_BIG)?\.dur\(\);", "= Duration::from_secs(3000);", src)
    assert n == 2, n
    open("onepart/crates/app/src/ai/tool_progress.rs", "w", encoding="utf-8", newline="").write(src)

exe = {}
for d in dirs:
    print(d, subprocess.run(["git", "-C", d, "rev-parse", "HEAD"], capture_output=True, text=True).stdout, flush=True)
    t = time.time()
    env = dict(os.environ, CARGO_TARGET_DIR=os.path.abspath(f"target-{d}"))
    cmd = ["cargo", "test", "-p", "ddc-app", "--locked", "--no-run", "--test", "app_ai_b"] + (["--release"] if profile == "release" else [])
    p = subprocess.run(cmd, cwd=d, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    if p.returncode:
        print(p.stdout[-6000:])
        sys.exit(1)
    built = glob.glob(f"target-{d}/{profile}/deps/app_ai_b-*.exe")
    assert len(built) == 1, built
    exe[d] = f"{d}/app_ai_b.exe"
    shutil.copy(built[0], exe[d])
    shutil.rmtree(f"target-{d}", ignore_errors=True)  # three of them do not fit on the disk
    print(f"built {d} in {time.time() - t:.0f} s: {exe[d]}", flush=True)

bad = 0
for i, d in enumerate(order):
    t = time.time()
    print(f"RUN {i + 1} {d}", flush=True)
    p = subprocess.Popen([os.path.abspath(exe[d]), TEST, "--exact", "--nocapture"], cwd=f"{d}/crates/app",
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    for line in p.stdout:
        if line.strip():
            print(f"{d} {time.time() - t:8.1f} {line.rstrip()[:3000]}", flush=True)
    bad += p.wait() != 0
    print(f"END {i + 1} {d} {time.time() - t:.1f} s, exit {p.returncode}", flush=True)
sys.exit(1 if bad else 0)
