# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Run-only: load time of the app page, several variants in turn on one machine.
usage: python compare.py base=DIR stream=DIR 3d=DIR all=DIR names=DIR  (DIR: index.html, editor/, samples/)"""
import collections, io, json, mimetypes, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright

variants = dict(a.split("=", 1) for a in sys.argv[1:])
OUT = Path("shots"); OUT.mkdir(exist_ok=True)

def serve(root):
    class H(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        def do_GET(self):
            p = self.path.split("?")[0]
            f = root / ("index.html" if p == "/app/" else p[5:]) if p.startswith("/app/") else None
            if not f or not f.is_file():
                self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers(); return
            br = Path(str(f) + ".br"); use = br.is_file() and "br" in self.headers.get("Accept-Encoding", "")
            b = (br if use else f).read_bytes()
            ct = {".js": "text/javascript", ".wasm": "application/wasm", ".html": "text/html; charset=utf-8", ".json": "application/json"}.get(f.suffix) or mimetypes.guess_type(f.name)[0] or "application/octet-stream"
            self.send_response(200); self.send_header("Content-Type", ct); self.send_header("Content-Length", str(len(b))); self.send_header("Cache-Control", "no-store")
            if use: self.send_header("Content-Encoding", "br")
            self.end_headers(); self.wfile.write(b)
        def log_message(self, *a): pass
    srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}/app/"

WATCH = """window.__t = []; window.__long = []; window.__mem = [];
const mark = (n) => window.__t.push([n, Math.round(performance.now())]);
new MutationObserver(() => {
  const s = document.getElementById("step")?.textContent; if (s && window.__s !== s) { window.__s = s; mark(s); }
  if (!window.__off && document.getElementById("load")?.classList.contains("off")) { window.__off = 1; mark("shown"); }
}).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
new PerformanceObserver((l) => l.getEntries().forEach((e) => { if (e.duration > 300) window.__long.push([Math.round(e.startTime), Math.round(e.duration)]); })).observe({ type: "longtask", buffered: true });
for (const k of ["instantiate", "instantiateStreaming"]) { const f = WebAssembly[k]; WebAssembly[k] = async function (...a) { const r = await f.apply(this, a); const m = (r.instance || r).exports?.memory; if (m) window.__mem.push(m); return r; }; }
"""
ARGS = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"]

def profile_top(p):
    nodes = {n["id"]: n for n in p["nodes"]}
    parent = {c: n["id"] for n in p["nodes"] for c in n.get("children", [])}
    own, incl = collections.Counter(), collections.Counter()
    for i, dt in zip(p["samples"], p["timeDeltas"]):
        own[nodes[i]["callFrame"]["functionName"][:150]] += dt
        seen = set()
        while i:
            seen.add(nodes[i]["callFrame"]["functionName"][:150]); i = parent.get(i)
        for name in seen: incl[name] += dt
    for title, c, n in (("self", own, 30), ("inclusive", incl, 60)):
        print("PROFILE", title, flush=True)
        for name, us in c.most_common(n): print(f"  {us / 1e6:7.2f} s  {name}", flush=True)

def one(browser, url, name, cpu=1, mbit=0, shot=None, profile=False):
    ctx = browser.new_context(viewport={"width": 1400, "height": 900}); ctx.add_init_script(WATCH); g = ctx.new_page()
    errors = []
    g.on("pageerror", lambda e: errors.append(str(e)[:300])); g.on("crash", lambda _: errors.append("crash"))
    cdp = ctx.new_cdp_session(g)
    if mbit:
        cdp.send("Network.enable"); cdp.send("Network.emulateNetworkConditions", {"offline": False, "latency": 40, "downloadThroughput": mbit * 125000, "uploadThroughput": mbit * 125000})
    if cpu > 1: cdp.send("Emulation.setCPUThrottlingRate", {"rate": cpu})
    if profile:
        cdp.send("Profiler.enable"); cdp.send("Profiler.setSamplingInterval", {"interval": 2000}); cdp.send("Profiler.start")
    row = {"v": name, "cpu": cpu, "mbit": mbit}
    try:
        g.goto(url)
        g.wait_for_function("window.ddc?.started || !document.getElementById('err')?.hidden", timeout=600000, polling=250)
        row["ok"] = g.evaluate("!!window.ddc?.started")
        row.update(g.evaluate("({ms: window.ddc?.ms, marks: window.__t, long: window.__long, wasm_mb: Math.round((window.__mem[0]?.buffer.byteLength || 0) / 1048576), js_mb: Math.round((performance.memory?.usedJSHeapSize || 0) / 1048576)})"))
        if shot:
            time.sleep(4); Image.open(io.BytesIO(g.screenshot())).convert("RGB").save(OUT / shot)
        if profile: profile_top(cdp.send("Profiler.stop")["profile"])
    except Exception as ex:
        row["error"] = str(ex)[:300]
    row["errors"] = errors[:5]
    print("ROW", json.dumps(row), flush=True)
    ctx.close()
    return row

urls = {n: serve(Path(d)) for n, d in variants.items()}
rows = []
with sync_playwright() as pw:
    b = pw.chromium.launch(channel="chrome", headless=True, args=ARGS)
    timed = [n for n in urls if n != "names"]
    for r in range(3):
        for n in timed: rows.append(one(b, urls[n], n, shot=f"{n}.png" if r == 0 else None))
    for n in timed: rows.append(one(b, urls[n], n, mbit=50))
    for cpu in (4, 6):
        for n in ("base", "all"): rows.append(one(b, urls[n], n, cpu=cpu))
    one(b, urls["names"], "names", profile=True)
    b.close()
base = Image.open(OUT / "base.png")
for n in timed[1:]:
    if (OUT / f"{n}.png").is_file():
        d = ImageChops.difference(base, Image.open(OUT / f"{n}.png")).convert("L").point(lambda v: 255 if v > 8 else 0)
        print("PICTURE", n, "differing pixels", d.histogram()[255], "box", d.getbbox())
med = collections.defaultdict(list)
for x in rows:
    if x.get("ok"): med[(x["v"], x["cpu"], x["mbit"])].append(x)
print("TABLE variant cpu mbit n page_ms(median) longest_task_ms wasm_mb js_mb")
for k, xs in med.items():
    ms = sorted(x["ms"] for x in xs)
    print("TABLE", *k, len(xs), ms[len(ms) // 2], max((d for x in xs for _, d in x["long"]), default=0), xs[-1]["wasm_mb"], xs[-1]["js_mb"])
