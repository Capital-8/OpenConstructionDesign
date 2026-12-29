# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Run-only: the deployed web build with a branch's page, AI chat driven by the real mouse.
usage: python ai_demo.py <ref of demo.html>   (needs gh, GH_TOKEN and the repository's branches)"""
import json, mimetypes, subprocess, sys, tempfile, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import brotli

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from editor_test import Page
from playwright.sync_api import sync_playwright

WORK = Path(tempfile.mkdtemp(prefix="ddc_ai_"))
OUT = Path("shots"); OUT.mkdir(exist_ok=True)
subprocess.run(["gh", "run", "download", "52339145328", "-n", "web-editor-bundle", "-D", str(WORK)], check=True)
bundle = next(WORK.rglob("manifest.json")).parent
files = {"editor/" + f.relative_to(bundle).as_posix(): f.read_bytes() for f in bundle.rglob("*") if f.is_file() and f.suffix not in (".br", ".gz")}
ver = json.loads(files["editor/manifest.json"])["version"]
page = subprocess.run(["git", "show", f"{sys.argv[1]}:tools/web/demo.html"], capture_output=True, check=True, cwd=HERE).stdout
files["index.html"] = page.replace(b"__VERSION__", ver.encode())
files["samples/housing.ddc"] = brotli.decompress((HERE / "housing.ddc.br").read_bytes())

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        p = self.path.split("?")[0]; rel = "index.html" if p == "/app/" else p[5:]
        data = files.get(rel) if p.startswith("/app/") else None
        self.send_response(200 if data is not None else 404)
        if data is not None:
            self.send_header("Content-Type", {".js": "text/javascript", ".wasm": "application/wasm", ".html": "text/html; charset=utf-8", ".json": "application/json"}.get(Path(rel).suffix) or mimetypes.guess_type(rel)[0] or "application/octet-stream")
        self.send_header("Content-Length", str(len(data or b""))); self.end_headers(); self.wfile.write(data or b"")
    def log_message(self, *a): pass
server = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=server.serve_forever, daemon=True).start()
URL = f"http://127.0.0.1:{server.server_address[1]}/app/"

def run(pw, name, lang, **context):
    ctx = pw.chromium.launch_persistent_context(str(WORK / name), channel="chromium", headless=True, args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"], **context)
    bad, away = [], []
    p = Page.__new__(Page); p.g = ctx.pages[0] if ctx.pages else ctx.new_page()
    p.g.on("pageerror", lambda e: bad.append(f"pageerror: {e}"[:250])); p.g.on("crash", lambda _: bad.append("crash"))
    p.g.on("console", lambda m: bad.append(f"console: {m.text}"[:250]) if m.type == "error" else None)
    p.g.on("request", lambda r: None if r.url.startswith(URL.split("/app/")[0]) or r.url.startswith(("data:", "blob:")) else away.append(r.url[:120]))
    p.g.goto(URL + "?lang=" + lang, timeout=600000)
    p.g.wait_for_function("window.ddc?.started", timeout=600000)
    p.ev("window.ddc.ed.watch_screen(true)")

    def texts():
        return [t["t"] for t in p.screen().get("texts", [])]

    def seen(step, wait=3000):
        p.g.wait_for_timeout(wait)
        p.g.screenshot(path=str(OUT / f"{name}_{step}.png"))
        print("STEP", name, step, json.dumps(texts(), ensure_ascii=False), flush=True)

    def press(label):
        hit = [t for t in p.screen().get("texts", []) if t["t"].startswith(label)]
        if not hit:
            print("MISSING", name, repr(label), flush=True)
            return False
        p.click_at(hit[-1]["x"] + hit[-1]["w"] / 2, hit[-1]["y"] + hit[-1]["h"] / 2)
        return True

    seen("start", 5000)
    print("READY", name, p.ev("typeof window.ddc.ready"), "busy", p.ev("window.ddc.busy?.()"), flush=True)
    if "width" in context.get("viewport", {}) and context["viewport"]["width"] >= 900:
        if press("What to build") or press("Describe the task") or press("Ask about the model"):
            p.g.keyboard.type("Add a wall", delay=20)
            print("BUSY typing", p.ev("window.ddc.busy?.()"), flush=True)
            p.g.keyboard.press("Enter")
            seen("answer", 8000)
            print("BUSY later", p.ev("window.ddc.busy?.()"), flush=True)
        for label in ("Generate", "Check", "Chat", "Ask AI"):
            if press(label):
                seen(label.replace(" ", "_").lower(), 3000)
        p.g.keyboard.press("Escape"); p.g.keyboard.press("Control+k"); p.g.wait_for_timeout(1500)
        p.g.keyboard.type("AI settings", delay=30); p.g.wait_for_timeout(1500); p.g.keyboard.press("Enter")
        seen("settings", 4000)
    else:
        if press("Chat"):
            seen("chat_tab", 4000)
    print("RESULT", name, "errors", json.dumps(bad[:8]), "outside", json.dumps(away[:8]), flush=True)
    ctx.close()

with sync_playwright() as pw:
    run(pw, "desktop", "en", viewport={"width": 1400, "height": 900})
    run(pw, "laptop_de", "de", viewport={"width": 1280, "height": 720})
    run(pw, "phone", "en", viewport={"width": 390, "height": 844}, has_touch=True, is_mobile=True, device_scale_factor=2)
