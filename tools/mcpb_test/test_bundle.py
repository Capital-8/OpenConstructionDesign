# Start the server exactly as manifest.json of an .mcpb says and build a small house over stdio.
import json, os, queue, re, subprocess, sys, threading, zipfile
from pathlib import Path

def extract(bundle, to):
    with zipfile.ZipFile(bundle) as z:
        for i in z.infolist():
            p = z.extract(i, to)
            if os.name != "nt" and (i.external_attr >> 16) & 0o777:
                os.chmod(p, (i.external_attr >> 16) & 0o777)

def run(bundle, work, folder):
    home = work / "ext"
    extract(bundle, home)
    folder.mkdir(parents=True, exist_ok=True)
    man = json.loads((home / "manifest.json").read_text(encoding="utf-8"))
    cfg = man["server"]["mcp_config"]
    sub = {"__dirname": str(home), "user_config.folder": str(folder)}
    for k, v in man.get("user_config", {}).items():
        sub.setdefault("user_config." + k, str(v.get("default", k)))
    fill = lambda s: re.sub(r"\$\{([^}]+)\}", lambda m: sub[m.group(1)], s)
    cmd = [fill(cfg["command"])] + [fill(a) for a in cfg["args"]]
    print("command:", cmd, flush=True)
    p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8", cwd=work)
    lines = queue.Queue()
    threading.Thread(target=lambda: [lines.put(l) for l in p.stdout], daemon=True).start()
    n = [0]
    def send(o):
        p.stdin.write(json.dumps(o) + "\n"); p.stdin.flush()
    def ask(method, params):
        n[0] += 1
        send({"jsonrpc": "2.0", "id": n[0], "method": method, "params": params})
        while True:
            v = json.loads(lines.get(timeout=300))
            if v.get("id") == n[0]:
                assert "error" not in v, f"{method}: {v['error']}"
                return v["result"]
    init = ask("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "bundle test", "version": "1"}})
    print("server:", init.get("serverInfo"))
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    names = [t["name"] for t in ask("tools/list", {})["tools"]]
    print(len(names), "tools listed:", " ".join(names))
    def call(name, args, must=True):
        if name in names:
            r = ask("tools/call", {"name": name, "arguments": args})
        else:
            r = ask("tools/call", {"name": "use_tool", "arguments": {"name": name, "arguments": args}})
        text = " ".join(c.get("text", "") for c in r.get("content", []))
        print(f"--- {name} error={r.get('isError', False)}: {text[:600]}", flush=True)
        assert not (must and r.get("isError")), f"{name} failed: {text[:600]}"
        return text
    for cat in ("door", "window", "room"):
        call("describe_category", {"cat": cat}, must=False)
    walls = [([0, 0], [8, 0]), ([8, 0], [8, 6]), ([8, 6], [0, 6]), ([0, 6], [0, 0])]
    text = call("create_elements", {"title": "Walls", "cat": "wall", "items": [{"a": a, "b": b} for a, b in walls]})
    m = re.search(r"wall:(n?)(\d+)\.\.n?(\d+)", text)
    if m:
        ids = [f"wall:{m[1]}{i}" for i in range(int(m[2]), int(m[3]) + 1)]
    else:
        ids = list(dict.fromkeys(re.findall(r"wall:n?\d+", text)))
    assert ids, "no wall ids in the answer"
    call("create_elements", {"title": "Door", "cat": "door", "items": [{"wall": ids[0], "along": 2.0, "width": 0.9, "height": 2.1}]})
    call("create_elements", {"title": "Window", "cat": "window", "items": [{"wall": ids[1], "along": 3.0, "width": 1.2, "height": 1.2, "sill": 0.9}]})
    call("create_elements", {"title": "Room", "cat": "room", "items": [{"point": [4, 3], "name": "Living room"}]})
    call("request_apply", {})
    call("create_drawing_set", {"title": "Drawing set"})
    call("request_apply", {})
    call("draft_status", {}, must=False)
    p.stdin.close()
    code = p.wait(timeout=600)
    assert code == 0, f"server exit code {code}"
    made = sorted(x.name for x in folder.rglob("*") if x.is_file())
    print("files:", made)
    out = [x for x in folder.glob("*.ddc")]
    assert out, f"no .ddc in the folder: {made}"
    exe = cmd[0]
    for args in (["check", str(out[0])], ["info", str(out[0]), "--json"]):
        r = subprocess.run([exe, *args], capture_output=True, encoding="utf-8", timeout=600)
        print(f"--- ddc {args[0]} exit {r.returncode}: {(r.stdout + r.stderr)[:1500]}", flush=True)
        assert r.returncode == 0, f"ddc {args[0]} exit {r.returncode}"

bundle, root = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
bad = []
for label, sub in (("plain", "plain"), ("spaces and non-ASCII", "my folder Ünïcode Проект 图")):
    print(f"===== {label}", flush=True)
    try:
        run(bundle, root / sub, root / sub / ("projects " + sub if label != "plain" else "projects"))
        print(f"PASS {label}")
    except Exception as e:
        bad.append(label)
        print(f"FAIL {label}: {type(e).__name__}: {e}")
sys.exit(1 if bad else 0)
