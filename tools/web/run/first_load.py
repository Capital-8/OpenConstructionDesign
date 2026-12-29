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
PASSES = os.environ.get("FIRST_VIEW") == "2"  # GPU time of each render pass at the first 3D view
VIEW = os.environ.get("FIRST_VIEW") == "1"  # only the first 3D view, no screenshots in the way, every GL call timed
N = 2 if PASSES else 12 if VIEW else 5
MBIT = (0,) if VIEW or PASSES else (20, 0)  # 0: not throttled
GLTIME = """(() => { const C = window.__gl = [], L = window.__long = [], P = window.WebGL2RenderingContext?.prototype;
  new PerformanceObserver((l) => l.getEntries().forEach((e) => L.push([e.startTime, e.duration]))).observe({ type: "longtask", buffered: true });
  if (P) for (const k of Object.getOwnPropertyNames(P)) { const d = Object.getOwnPropertyDescriptor(P, k); if (k === "constructor" || typeof d.value !== "function") continue;
    const f = d.value; P[k] = function (...a) { const t = performance.now(); try { return f.apply(this, a); } finally { const n = performance.now() - t; if (n > 5) C.push([t, n, k]); } }; } })();"""
ARGS = ["--ignore-gpu-blocklist"] + (["--use-angle=d3d11"] if os.name == "nt" else ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"])
GPU = r"""(() => { const P = window.WebGL2RenderingContext?.prototype; if (!P) return;
  const G = window.__p = { on: false, ext: undefined, cur: null, pend: [], rows: [], frames: [], last: 0, vp: [0, 0], col: false, dep: false, progs: 0 };
  const close = (gl) => { if (G.cur) { gl.endQuery(G.ext.TIME_ELAPSED_EXT); G.pend.push(G.cur); G.cur = null; } };
  const open = (gl) => { if (!G.on) return null; if (G.ext === undefined) G.ext = gl.getExtension("EXT_disjoint_timer_query_webgl2"); if (!G.ext) return null;
    if (!G.cur) { const q = gl.createQuery(); gl.beginQuery(G.ext.TIME_ELAPSED_EXT, q); G.cur = { gl, q, w: G.vp[0], h: G.vp[1], c: G.col, d: G.dep, draws: 0, verts: 0, progs: new Set() }; } return G.cur; };
  const wrap = (k, make) => { const f = P[k]; if (f) P[k] = make(f); };
  for (const k of ["bindFramebuffer", "framebufferTexture2D", "framebufferTextureLayer", "framebufferRenderbuffer"]) wrap(k, (f) => function (...a) { close(this);
    if (k !== "bindFramebuffer") { const on = !!a[k === "framebufferTextureLayer" ? 2 : 3]; if (a[1] === 0x8CE0) G.col = on; if (a[1] === 0x8D00 || a[1] === 0x821A) G.dep = on; } return f.apply(this, a); });
  wrap("viewport", (f) => function (x, y, w, h) { G.vp = [w, h]; return f.call(this, x, y, w, h); });
  wrap("useProgram", (f) => function (p) { if (p && !p.__n) p.__n = ++G.progs; this.__prog = p?.__n; return f.call(this, p); });
  for (const [k, n, i] of [["drawArrays", 2, 0], ["drawElements", 1, 0], ["drawArraysInstanced", 2, 3], ["drawElementsInstanced", 1, 4], ["drawRangeElements", 3, 0]]) wrap(k, (f) => function (...a) {
    const c = open(this); if (c) { c.draws++; c.verts += a[n] * (i ? a[i] : 1); c.progs.add(this.__prog); } return f.apply(this, a); });
  wrap("blitFramebuffer", (f) => function (...a) { close(this); const c = open(this); if (c) c.blit = a[6] + "x" + a[7]; const r = f.apply(this, a); close(this); return r; });
  const poll = () => { const now = performance.now(); if (G.on && G.last) G.frames.push(Math.round(now - G.last)); G.last = now;
    while (G.pend.length && G.pend[0].gl.getQueryParameter(G.pend[0].q, 0x8867)) { const x = G.pend.shift(); G.rows.push([x.w, x.h, x.c ? 1 : 0, x.d ? 1 : 0, x.draws, x.verts, [...x.progs].join("+"), x.blit || "", x.gl.getQueryParameter(x.q, 0x8866) / 1e6]); x.gl.deleteQuery(x.q); }
    requestAnimationFrame(poll); }; requestAnimationFrame(poll); })();"""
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
        if PASSES: ctx.add_init_script(GPU)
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
        if PASSES:
            p.ev("window.__p.on = true"); p.g.wait_for_timeout(60000)
            G = p.ev("(({ rows, frames, ext }) => ({ rows, frames, ext: !!ext }))(window.__p)")
            r["timer_queries"] = G["ext"]; r["frames_over_200ms"] = [x for x in G["frames"] if x > 200][:60]
            sums = {}
            for w, h, c, d, draws, verts, progs, blit, ms in G["rows"]:
                k = f"{w}x{h} colour={c} depth={d} draws={draws} verts={verts} programs={progs} blit={blit}"
                n, total, top = sums.get(k, (0, 0.0, 0.0)); sums[k] = (n + 1, total + ms, max(top, ms))
            print("PASSES", which, i, "total_gpu_ms", round(sum(t for _, t, _ in sums.values())), "passes", len(G["rows"]), flush=True)
            for k, (n, total, top) in sorted(sums.items(), key=lambda x: -x[1][1])[:24]:
                print("PASS", which, i, f"total={total:.0f} n={n} max={top:.0f}", k, flush=True)
            p.g.screenshot(path=str(OUT / f"{which}{i}_passes.png"))
            return r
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
