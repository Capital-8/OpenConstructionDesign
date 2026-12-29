# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Run-only: the title bar of the freshly built web editor at phone and tablet widths."""
import json, mimetypes, sys, tempfile, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import brotli
from PIL import Image
from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
OUT = Path("title_shots"); OUT.mkdir(exist_ok=True)
pkg = Path(sys.argv[1])
ver = json.loads((pkg / "manifest.json").read_text())["version"]

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        p = self.path.split("?")[0]
        if p == "/app/": data = (HERE.parent / "demo.html").read_bytes().replace(b"__VERSION__", ver.encode())
        elif p.startswith("/app/editor/") and (pkg / p[12:]).is_file(): data = (pkg / p[12:]).read_bytes()
        elif p == "/app/samples/housing.ddc": data = brotli.decompress((HERE / "housing.ddc.br").read_bytes())
        else: data = None
        self.send_response(200 if data is not None else 404)
        kind = {".js": "text/javascript", ".wasm": "application/wasm", ".json": "application/json"}.get(Path(p).suffix) or ("text/html; charset=utf-8" if p == "/app/" else mimetypes.guess_type(p)[0] or "application/octet-stream")
        self.send_header("Content-Type", kind); self.send_header("Content-Length", str(len(data or b""))); self.end_headers(); self.wfile.write(data or b"")
    def log_message(self, *a): pass
server = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=server.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{server.server_address[1]}/app/?view=plan&lang="
rows = []
with sync_playwright() as pw:
    browser = pw.chromium.launch(channel="chromium", args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"])
    for lang in ("en", "ar"):
        for w in (320, 360, 390, 768):
            g = browser.new_page(viewport={"width": w, "height": 740}, has_touch=True, is_mobile=True, device_scale_factor=2)
            g.goto(url + lang, timeout=600000)
            g.wait_for_function("window.ddc?.started", timeout=600000)
            g.wait_for_timeout(5000)
            f = OUT / f"{lang}_{w}.png"
            g.screenshot(path=str(f), clip={"x": 0, "y": 34, "width": w, "height": 56})
            rows.append(f)
            print("SHOT", lang, w, flush=True)
            g.close()
    browser.close()
ims = [Image.open(f).convert("RGB") for f in rows]
sheet = Image.new("RGB", (max(i.width for i in ims), sum(i.height + 8 for i in ims)), "red")
y = 0
for i in ims: sheet.paste(i, (0, y)); y += i.height + 8
sheet.save(OUT / "sheet.png")
