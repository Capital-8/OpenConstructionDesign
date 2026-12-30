# One request per line; wait for the answer with that id before the next, so stdin EOF cuts nothing.
import json, os, queue, subprocess, sys, threading
ddc, calls, out = sys.argv[1], sys.argv[2], sys.argv[3]
os.makedirs(out + "/work", exist_ok=True)
err = open(f"{out}/stderr.log", "w", encoding="utf-8")
res = open(f"{out}/results.jsonl", "w", encoding="utf-8")
p = subprocess.Popen([ddc, "mcp", "stdio", "--out", "house.ddc", "--compact"], cwd=out + "/work",
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err, encoding="utf-8")
q = queue.Queue()
threading.Thread(target=lambda: [q.put(l) for l in p.stdout] + [q.put(None)], daemon=True).start()
missing = []
def take():
    l = q.get(timeout=600)
    if l is not None:
        res.write(l); res.flush()
    return l
for line in open(calls, encoding="utf-8"):
    if not line.strip():
        continue
    want = json.loads(line).get("id")
    p.stdin.write(line.rstrip("\r\n") + "\n"); p.stdin.flush()
    if want is None:
        continue
    while True:
        l = take()
        if l is None:
            missing.append(want); break
        if json.loads(l).get("id") == want:
            break
    if missing:
        break
p.stdin.close()
while take() is not None:
    pass
code = p.wait(timeout=600)
print("exit", code, "unanswered", missing)
with open(f"{out}/info.txt", "a", encoding="utf-8") as f:
    f.write(f"server exit {code}, unanswered ids {missing}\n")
