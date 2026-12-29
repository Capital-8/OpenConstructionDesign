# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Run-only: the deployed web build with a branch's demo page: recomputes the sample, checks the page by
mouse on desktop and phone, times the two 3D views. usage: python demo_check.py <ref of demo.html>"""
import base64, json, mimetypes, shutil, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import brotli

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from editor_test import Page
from playwright.sync_api import sync_playwright

WORK = Path(tempfile.mkdtemp(prefix="ddc_demo_"))
OUT = Path("shots"); OUT.mkdir(exist_ok=True)
subprocess.run(["gh", "run", "download", "52339145328", "-n", "web-editor-bundle", "-D", str(WORK)], check=True)
bundle = next(WORK.rglob("manifest.json")).parent
files = {"editor/" + f.relative_to(bundle).as_posix(): f.read_bytes() for f in bundle.rglob("*") if f.is_file() and f.suffix not in (".br", ".gz")}
ver = json.loads(files["editor/manifest.json"])["version"]
page = subprocess.run(["git", "show", f"{sys.argv[1]}:tools/web/demo.html"], capture_output=True, check=True, cwd=HERE).stdout
files["index.html"] = page.replace(b"__VERSION__", ver.encode())
NEW = "samples/housing-214.ddc"
files[NEW] = brotli.decompress((HERE / "housing.ddc.br").read_bytes())
STALE = ("not computed by this version", "nicht von dieser Version")

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        p = self.path.split("?")[0]; rel = "index.html" if p == "/app/" else p[5:]
        data = files.get(rel) if p.startswith("/app/") else None
        if p == "/app/frame": data, rel = b'<!DOCTYPE html><iframe src="/app/?lang=en&view=3d" style="width:1440px;height:880px;border:0"></iframe>', "frame.html"
        if data is None: print("404", p, flush=True)
        self.send_response(200 if data is not None else 404)
        if data is not None:
            self.send_header("Content-Type", {".js": "text/javascript", ".wasm": "application/wasm", ".html": "text/html; charset=utf-8", ".json": "application/json"}.get(Path(rel).suffix) or mimetypes.guess_type(rel)[0] or "application/octet-stream")
        self.send_header("Content-Length", str(len(data or b""))); self.end_headers(); self.wfile.write(data or b"")
    def log_message(self, *a): pass
server = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=server.serve_forever, daemon=True).start()
URL = f"http://127.0.0.1:{server.server_address[1]}/app/"
DESK = dict(viewport={"width": 1440, "height": 900})
PHONE = dict(viewport={"width": 360, "height": 740}, has_touch=True, is_mobile=True, device_scale_factor=2)

class Run:
    def __init__(self, pw, name, lang="en", context=DESK, query=""):
        shutil.rmtree(WORK / name, ignore_errors=True)
        self.name, self.bad, self.away = name, [], []
        self.ctx = pw.chromium.launch_persistent_context(str(WORK / name), channel="chromium", headless=True, args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"], **context)
        p = self.p = Page.__new__(Page); g = p.g = self.ctx.pages[0] if self.ctx.pages else self.ctx.new_page()
        g.on("pageerror", lambda e: self.bad.append(f"pageerror: {e}"[:250])); g.on("crash", lambda _: self.bad.append("crash"))
        g.on("console", lambda m: self.bad.append(f"console: {m.text} {m.location.get('url', '')}"[:250]) if m.type == "error" or "3d view:" in m.text else None)
        g.on("request", lambda r: None if r.url.startswith(URL.split("/app/")[0]) or r.url.startswith(("data:", "blob:")) else self.away.append(r.url[:120]))
        t = time.time()
        g.goto(URL + "?lang=" + lang + query, timeout=600000)
        g.wait_for_function("window.ddc?.started", timeout=600000)
        print("LOADED", name, round(time.time() - t, 2), flush=True)
        p.ev("window.ddc.ed.watch_screen(true)")
        g.wait_for_timeout(4000)

    def texts(self):
        return [t["t"] for t in self.p.screen().get("texts", [])]

    def seen(self, step, wait=2500):
        self.p.g.wait_for_timeout(wait)
        self.p.g.screenshot(path=str(OUT / f"{self.name}_{step}.png"))
        t = self.texts()
        print("STEP", self.name, step, "stale", any(s in x for x in t for s in STALE), "busy", self.p.ev("window.ddc.busy?.()"), json.dumps(t, ensure_ascii=False)[:2500], flush=True)

    def press(self, *labels):
        for label in labels:
            hit = [t for t in self.p.screen().get("texts", []) if t["t"].startswith(label)]
            if hit:
                box = self.p.g.locator("#ddc").bounding_box()
                self.p.click_at(box["x"] + hit[-1]["x"] + hit[-1]["w"] / 2, box["y"] + hit[-1]["y"] + hit[-1]["h"] / 2)
                return True
        print("MISSING", self.name, repr(labels), flush=True)
        return False

    def settle(self, start):
        quiet, last = 0, time.time()
        while quiet < 3 and time.time() - start < 120:
            t = time.time()
            self.p.ev("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")
            now = time.time()
            if now - t < 0.4: quiet += 1
            else: quiet, last = 0, now
            self.p.g.wait_for_timeout(100)
        return round(last - start, 2)

    def close(self):
        print("RESULT", self.name, "errors", json.dumps(self.bad[:8]), "outside", json.dumps(self.away[:8]), flush=True)
        self.ctx.close()

with sync_playwright() as pw:
    r = Run(pw, "recompute")
    r.seen("before")
    if r.press("Recalculate"):
        r.seen("after", 20000)
        for _ in range(20):
            if not any(x.startswith(STALE) or any(y in x for y in STALE) for x in r.texts()): break
            r.p.g.wait_for_timeout(5000)
        r.seen("done")
        r.p.g.keyboard.press("Escape"); r.p.g.wait_for_timeout(2000)
        b64 = r.p.ev("(() => { const a = window.ddc.ed.save_model(); let s = ''; for (let i = 0; i < a.length; i += 32768) s += String.fromCharCode(...a.subarray(i, i + 32768)); return btoa(s); })()")
        files[NEW] = base64.b64decode(b64)
        (OUT / "housing-214.ddc").write_bytes(files[NEW])
        print("SAMPLE bytes", len(files[NEW]), "br", len(brotli.compress(files[NEW])), flush=True)
    r.close()
    for name, lang, context in (("desktop", "en", DESK), ("desktop_de", "de", DESK), ("phone", "en", PHONE)):
        r = Run(pw, name, lang, context)
        r.seen("start")
        if context is DESK:
            r.press("Describe the task", "Ask about the model", "Aufgabe beschreiben")
            r.p.g.keyboard.type("Add a wall", delay=20); r.p.g.keyboard.press("Enter"); r.seen("typed")
            for label in (("Generate", "Generieren"), ("Check", "Prüfen"), ("Ask AI", "KI fragen")):
                if r.press(*label): r.seen(label[0].replace(" ", "_").lower())
            r.p.g.keyboard.press("Escape"); r.p.g.keyboard.press("Control+k"); r.p.g.wait_for_timeout(1500)
            r.p.g.keyboard.type("AI settings" if lang == "en" else "KI-Einstellungen", delay=30); r.p.g.wait_for_timeout(1500); r.p.g.keyboard.press("Enter")
            r.seen("settings")
        elif r.press("Chat"):
            r.seen("chat_tab")
        r.close()
    views = [("first_default", "en", "")] + [(f"first_3d_{x}", x, "&view=3d") for x in ("en", "de", "ar", "fa", "he", "ur", "sv", "tr", "zh")] + [("first_plan", "he", "&view=plan")]
    wrong = []
    for name, lang, query in views:
        r = Run(pw, name, lang, DESK, query)
        r.seen("view", 3000)
        screen = r.p.screen()
        flag = screen.get("view3d")
        print("VIEW3D", name, flag, flush=True)
        if flag is not (query == "&view=3d"): wrong.append((name, flag))
        r.close()
    assert not wrong, wrong

    # a page nobody has clicked into: the window has no focus, the start in 3D must hold
    browser = pw.chromium.launch(channel="chromium", args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"])
    g = browser.new_page(viewport={"width": 1440, "height": 900})
    g.goto(URL + "frame", timeout=600000)
    g.wait_for_timeout(2000)
    f = g.frames[1]
    f.wait_for_function("window.ddc?.started", timeout=600000)
    f.evaluate("window.ddc.ed.watch_screen(true)")
    g.wait_for_timeout(5000)
    flag = json.loads(f.evaluate("window.ddc.ed.screen()")).get("view3d")
    print("VIEW3D FRAMED", flag, "focus", f.evaluate("document.hasFocus()"), flush=True)
    browser.close()
    assert flag is True, "framed page stayed on the plan"
