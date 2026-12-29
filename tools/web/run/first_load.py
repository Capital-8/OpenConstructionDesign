# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Run-only: cold start and first 3D switch of the deployed web build against a run's bundle, on one machine.
usage: python first_load.py <release tag> <bundle run id>   (needs gh, GH_TOKEN and the repository's tags)"""
import hashlib, json, mimetypes, os, shutil, statistics, subprocess, sys, tempfile, threading, time, zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import brotli

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from editor_test import Page
from playwright.sync_api import sync_playwright

TAG, RUN = sys.argv[1], sys.argv[2]
WORK = Path(tempfile.mkdtemp(prefix="ddc_first_"))
OUT = Path("shots"); OUT.mkdir(exist_ok=True)
VIEW = os.environ.get("FIRST_VIEW") == "1"  # only the first 3D view, no screenshots in the way, every GL call timed
N = 12 if VIEW else 5
MBIT = (0,) if VIEW else (20, 0)  # 0: not throttled
GLTIME = """(() => { const C = window.__gl = [], L = window.__long = [], P = window.WebGL2RenderingContext?.prototype;
  new PerformanceObserver((l) => l.getEntries().forEach((e) => L.push([e.startTime, e.duration]))).observe({ type: "longtask", buffered: true });
  if (P) for (const k of Object.getOwnPropertyNames(P)) { const d = Object.getOwnPropertyDescriptor(P, k); if (k === "constructor" || typeof d.value !== "function") continue;
    const f = d.value; P[k] = function (...a) { const t = performance.now(); try { return f.apply(this, a); } finally { const n = performance.now() - t; if (n > 5) C.push([t, n, k]); } }; } })();"""
ARGS = ["--ignore-gpu-blocklist"] + (["--use-angle=d3d11"] if os.name == "nt" else ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"])
INIT = """(() => { const M = window.__m = {gaps: [], first: 0}; let last = performance.now();
  const tick = () => { const n = performance.now(); if (n - last > 150) M.gaps.push([Math.round(last), Math.round(n - last)]); last = n;
    if (window.ddc?.started && !M.first) M.first = n; requestAnimationFrame(tick); }; requestAnimationFrame(tick); })();"""

def app(name, bundle, ref):
    """index.html, editor/ and samples/ as the site lays them out, everything but the page packed with brotli."""
    files = {"editor/" + f.relative_to(bundle).as_posix(): f.read_bytes() for f in bundle.rglob("*") if f.is_file() and f.suffix not in (".br", ".gz")}
    packed = {"editor/" + f.relative_to(bundle).as_posix()[:-3]: f.read_bytes() for f in bundle.rglob("*.br")}
    ver = json.loads(files["editor/manifest.json"])["version"]
    page = subprocess.run(["git", "show", f"{ref}:tools/web/demo.html"], capture_output=True, check=True, cwd=HERE).stdout
    files["index.html"] = page.replace(b"__VERSION__", ver.encode())
    packed["samples/housing.ddc"] = (HERE / "housing.ddc.br").read_bytes()
    files["samples/housing.ddc"] = brotli.decompress(packed["samples/housing.ddc"])
    for k, v in files.items():
        if k not in packed and k.endswith((".wasm", ".js", ".json")) and k != "editor/manifest.json":
            packed[k] = brotli.compress(v, quality=11)
    wasm = next(k for k in files if k.endswith("_bg.wasm"))
    print("APP", name, ref, ver, "files", len(files), "wasm", len(files[wasm]), "packed", len(packed.get(wasm, b"")), flush=True)
    return files, packed

def serve(files, packed):
    class H(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        def do_GET(self):
            p = self.path.split("?")[0]; rel = "index.html" if p == "/app/" else p[5:]
            data = files.get(rel) if p.startswith("/app/") else None
            if data is None:
                self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers(); return
            use = rel in packed and "br" in self.headers.get("Accept-Encoding", "")
            b = packed[rel] if use else data
            ext = Path(rel).suffix
            self.send_response(200)
            self.send_header("Content-Type", {".js": "text/javascript", ".wasm": "application/wasm", ".html": "text/html; charset=utf-8", ".json": "application/json"}.get(ext) or mimetypes.guess_type(rel)[0] or "application/octet-stream")
            self.send_header("Content-Length", str(len(b)))
            if use: self.send_header("Content-Encoding", "br")
            self.end_headers(); self.wfile.write(b)
        def log_message(self, *a): pass
    s = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=s.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{s.server_address[1]}/app/"

def one(pw, url, which, mbit, i):
    profile = WORK / f"profile_{which}_{mbit}_{i}"
    # a browser of its own per run: the compiled shader programs must not outlive it
    ctx = pw.chromium.launch_persistent_context(str(profile), channel="chromium", headless=True, viewport={"width": 1400, "height": 900}, args=ARGS)
    r = {}
    try:
        ctx.add_init_script(INIT)
        if VIEW: ctx.add_init_script(GLTIME)
        p = Page.__new__(Page); p.g = ctx.new_page()
        errors = []
        p.g.on("pageerror", lambda e: errors.append(str(e)[:200])); p.g.on("crash", lambda _: errors.append("crash"))
        if mbit:
            cdp = ctx.new_cdp_session(p.g); cdp.send("Network.enable")
            cdp.send("Network.emulateNetworkConditions", {"offline": False, "latency": 40, "downloadThroughput": mbit * 125000, "uploadThroughput": mbit * 125000})
        p.g.goto(url, timeout=600000)
        p.g.wait_for_function("window.__m && window.__m.first", timeout=600000, polling="raf")
        r["picture_s"] = p.ev("window.__m.first") / 1000
        p.ev("window.ddc.ed.watch_screen(true)")
        def texts():
            return [x["t"] for x in p.screen().get("texts", [])]
        def until(cond, limit=60):
            end = time.time() + limit
            while time.time() < end:
                if cond(): return True
                p.g.wait_for_timeout(50)
            return False
        until(lambda: texts()); before = set(texts())
        p.key("Control+k")
        if until(lambda: len(set(texts()) - before) > 3):
            r["draw_s"] = p.ev("performance.now()") / 1000
        p.g.keyboard.press("Escape"); until(lambda: len(set(texts()) - before) <= 3, 10); before = set(texts())
        mark = p.ev("performance.now()"); t1 = time.time(); p.key("Control+3")
        seen, quiet, last, shot, view = set(), time.time(), None, False, False
        if VIEW:
            p.g.wait_for_timeout(40000)
            s = p.screen(); r["view3d"] = bool(s.get("view3d"))
            gaps = [(at, g) for at, g in p.ev("window.__m.gaps") if at >= mark - 100]
            at, g = max(gaps, key=lambda x: x[1], default=(0, 0))
            def inside(rows):
                return [x for x in rows if x[0] < at + g and x[0] + x[1] > at]
            calls = {}
            for t, n, k in inside(p.ev("window.__gl")): calls[k] = calls.get(k, 0) + n
            r["stall_3d_ms"] = g; r["stall_at_ms"] = at - mark; r["gaps_over_1s"] = [[round(a - mark), b] for a, b in gaps if b > 1000]
            r["stall_gl_ms"] = sum(calls.values()); r["stall_gl"] = {k: round(v) for k, v in sorted(calls.items(), key=lambda x: -x[1])[:5]}
            r["stall_longtask_ms"] = round(sum(d for _, d in inside(p.ev("window.__long"))))
            if i < 2:
                took = []
                for _ in range(5):
                    t = time.time(); p.g.screenshot(clip={"x": 300, "y": 200, "width": 700, "height": 500}); took.append(round((time.time() - t) * 1000))
                r["screenshot_ms"] = took; p.g.screenshot(path=str(OUT / f"{which}{i}_view.png"))
            if errors: r["errors"] = errors[:3]
            return r
        while time.time() - t1 < 90:
            s = p.screen(); now = {x["t"] for x in s.get("texts", [])}
            if s.get("view3d"):
                view = True; seen |= now - before
                if not shot and i == 0: p.g.screenshot(path=str(OUT / f"{which}_{mbit}_3d_early.png")); shot = True
            pic = p.g.screenshot(clip={"x": 300, "y": 200, "width": 700, "height": 500})
            if pic != last: last, quiet = pic, time.time()
            elif view and time.time() - quiet > 3: break
            p.g.wait_for_timeout(100)
        if view: r["3d_drawn_s"] = quiet - t1
        if i == 0: p.g.screenshot(path=str(OUT / f"{which}_{mbit}_end.png"))
        gaps = p.ev("window.__m.gaps")
        r["stall_start_ms"] = max([g for at, g in gaps if at < mark] or [0]); r["stall_3d_ms"] = max([g for at, g in gaps if at >= mark - 100] or [0])
        r["words_3d"] = sorted(seen)[:10]
        r["gl"] = p.ev("(() => { const g = document.createElement('canvas').getContext('webgl2'); const e = g?.getExtension('WEBGL_debug_renderer_info'); return e ? g.getParameter(e.UNMASKED_RENDERER_WEBGL) : null; })()")
        if errors: r["errors"] = errors[:3]
    except Exception as ex:
        r["error"] = str(ex)[:300]
    finally:
        ctx.close(); shutil.rmtree(profile, ignore_errors=True)
        print("ROW", which, mbit, i, json.dumps({k: (round(v, 2) if isinstance(v, float) else v) for k, v in r.items()}), flush=True)
    return r

# the release carries no web asset: "published" is the build deployed to /app, from this run, checked by hash
subprocess.run(["gh", "run", "download", "52339145328", "-n", "web-editor-bundle", "-D", str(WORK / "old")], check=True)
got = hashlib.sha256(next((WORK / "old").rglob("ddc_web_editor_bg.wasm")).read_bytes()).hexdigest()
assert got == "e433940a76def9c7bd97516deb75917b3f2b1deb39b52f9269c48863da931f07", got
subprocess.run(["gh", "run", "download", RUN, "-n", "web-editor", "-D", str(WORK / "new")], check=True)
new_sha = subprocess.run(["gh", "run", "view", RUN, "--json", "headSha", "-q", ".headSha"], capture_output=True, text=True, check=True).stdout.strip()
urls = {}
for name, ref in (("old", TAG), ("new", new_sha)):
    urls[name] = serve(*app(name, next((WORK / name).rglob("manifest.json")).parent, ref))
rows = {(w, m): [] for m in MBIT for w in urls}
with sync_playwright() as pw:
    for mbit in MBIT:
        for i in range(N):
            for which in ("old", "new") if i % 2 == 0 else ("new", "old"):
                rows[which, mbit].append(one(pw, urls[which], which, mbit, i))
print("TABLE version mbit value n median min max")
for k in ("picture_s", "draw_s", "3d_drawn_s", "stall_start_ms", "stall_3d_ms", "stall_gl_ms", "stall_longtask_ms"):
    for (w, m), rs in rows.items():
        v = [r[k] for r in rs if k in r]
        print("TABLE", w, m, k, len(v), *([round(statistics.median(v), 2), round(min(v), 2), round(max(v), 2)] if v else ["-"] * 3))
