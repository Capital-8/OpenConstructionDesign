"""Run only: edit times of three ddc-model opt-levels on one runner.  opt_probe.py <sample.ddc> name=pkg_dir ..."""
import json, statistics, sys, time
from editor_test import WEB, VIEW, Page, serve
from playwright.sync_api import sync_playwright

ROUNDS, PAIRS, WALL = 7, 3, 12  # wall 12: level 1, five openings
FROM, TO = "Gen Exterior RC MW inside", "Masonry 200"
RAF = "const raf = () => new Promise(r => requestAnimationFrame(r));"
# [sync part of the call, call until two frames after the model changed], ms
TIMED = "async () => {" + RAF + """ const ed = window.ddc.ed, r0 = ed.revision(), t0 = performance.now();
  const out = %s; const t1 = performance.now(); if (out) throw new Error(out);
  while (ed.revision() === r0) { if (performance.now() - t0 > 120000) throw new Error('no change'); await raf(); }
  await raf(); await raf(); return [t1 - t0, performance.now() - t0]; }"""
OPEN = "async () => {" + RAF + """ const b = new Uint8Array(await (await fetch('/big/sample.ddc')).arrayBuffer());
  const t0 = performance.now(); window.ddc.ed.load_model(b); const t1 = performance.now();
  await raf(); await raf(); return [t1 - t0, performance.now() - t0]; }"""

sample, pkgs = sys.argv[1], dict(a.split("=", 1) for a in sys.argv[2:])
bases = {n: serve({"/": WEB, "/pkg/": d, "/big/sample.ddc": sample})[1] for n, d in pkgs.items()}
res = {n: {} for n in pkgs}


def find(s, text):
    return next((t for t in s["texts"] if text in t["t"]), None)


def click(p, t):
    box = p.ev("(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return [r.x, r.y]; })()")
    p.g.mouse.click(box[0] + t["x"] + t["w"] / 2, box[1] + t["y"] + t["h"] / 2)


def change_type(p):
    combo = find(p.settle(), FROM)
    assert combo, "no type box: " + str([t["t"] for t in p.screen()["texts"]])[:1500]
    click(p, combo)
    item = find(p.settle(), TO)
    assert item, "no type list: " + str([t["t"] for t in p.screen()["texts"]])[:1500]
    r0 = p.ev("window.ddc.ed.revision()")
    t0 = p.ev("performance.now()")
    click(p, item)
    t = p.ev("async ([r0, t0]) => {" + RAF + """ const ed = window.ddc.ed;
      while (ed.revision() === r0) { if (performance.now() - t0 > 120000) throw new Error('type not changed'); await raf(); }
      await raf(); await raf(); return performance.now() - t0; }""", [r0, t0])
    return [None, t]


with sync_playwright() as pw:
    browser = pw.chromium.launch(headless=True, args=["--ignore-gpu-blocklist", "--enable-unsafe-swiftshader"])
    names = list(pkgs)
    for i in range(ROUNDS):
        for name in names[i % len(names):] + names[:i % len(names)]:
            ctx = browser.new_context(viewport=VIEW)
            p = Page(ctx, f"{bases[name]}/index.html?demo=1", [])
            p.g.set_default_timeout(300000)
            p.g.wait_for_function("window.ddc && (window.ddc.error || window.ddc.started)", timeout=300000)
            p.ev("window.ddc.ed.watch_screen(true)")
            p.settle(limit=180)
            got = lambda k, v: res[name].setdefault(k, []).append(v)
            got("open", p.ev(OPEN))
            p.settle(quiet=2, limit=240)
            ok = p.ev(f"(() => {{ for (let i = 0; ; i++) {{ const id = window.ddc.ed.select_wall(i); if (id === {WALL}) return true; if (id < 0) return false; }} }})()")
            assert ok, "wall not on the shown level"
            p.settle(limit=180)
            for _ in range(PAIRS):
                got("move", p.ev(TIMED % "window.ddc.ed.move_selection(0.2, 0.2)"))
                got("undo", p.ev(TIMED % "(window.ddc.ed.run_command('edit.undo'), '')"))
                p.settle(limit=180)
            try:
                got("type", change_type(p))
                got("undo_type", p.ev(TIMED % "(window.ddc.ed.run_command('edit.undo'), '')"))
            except Exception as e:
                print("type skipped:", name, str(e)[:1800], flush=True)
            errors = [e for e in p.errors if "403" not in e and "404" not in e]
            print("round", i, name, {k: [round(x[1]) for x in v[-PAIRS:]] for k, v in res[name].items()}, errors[:3], flush=True)
            ctx.close()
    browser.close()

base = list(pkgs)[0]
med = lambda n, k, j: statistics.median(x[j] for x in res[n][k]) if res[n].get(k) and res[n][k][0][j] is not None else None
print("RESULT median ms: call / until painted; % against", base)
for k in ("open", "move", "undo", "type", "undo_type"):
    for n in pkgs:
        row = []
        for j in (0, 1):
            v, b = med(n, k, j), med(base, k, j)
            row.append("-" if v is None else f"{v:.0f} ({100 * v / b - 100:+.1f} %)" if b else f"{v:.0f}")
        print("RESULT", k, n, " / ".join(row), "n =", len(res[n].get(k, [])))
json.dump(res, open("opt_probe.json", "w"))
