# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: what differs in the golden projects whose metrics did not move. Never joins."""
import collections, glob, os, re, subprocess

os.environ["CARGO_TARGET_DIR"] = os.path.abspath("target-probe")
NAMES = ["cantilever", "data_apartment_block", "data_hotel", "data_mixed_use", "data_office", "hotel_basement_curve", "office_court", "tower_podium"]
OLD, NEW = "f5498ffce", "588f8a933"
FLOAT = re.compile(r"-?\d+\.\d+(?:e-?\d+)?")


def run(cmd, cwd, env=None):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace", env={**os.environ, **(env or {})})
    return r.returncode, r.stdout, r.stderr


def dump(sha):
    d = os.path.abspath(f"../w-{sha}")
    code, _, err = run(["git", "worktree", "add", "--detach", d, sha], ".")
    assert code == 0, err
    out = os.path.abspath(f"../dump-{sha}")
    os.makedirs(out)
    golden = glob.glob(f"{d}/crates/gen/tests/**/golden.rs", recursive=True)[0]
    anchor = 'let p = build_project(&s).unwrap_or_else(|e| panic!("{name}: {e}"));'
    s = open(golden, encoding="utf-8", newline="").read()
    assert s.count(anchor) == 1, golden
    s = s.replace(anchor, anchor + '\n        std::fs::write(format!("{}/{name}.txt", std::env::var("DUMP").unwrap()), format!("{p:#?}")).unwrap();')
    open(golden, "w", encoding="utf-8", newline="").write(s)
    binary = os.path.basename(os.path.dirname(golden))
    binary = "golden" if binary == "tests" else binary
    feat = ["--features", "generator"] if "generator = []" in open(f"{d}/crates/gen/Cargo.toml").read() else []
    code, o, err = run(["cargo", "test", "-p", "ddc-gen", *feat, "--test", binary, "the_fifteen", "--", "--nocapture"], d, {"DUMP": out})
    print(f"=== {sha} exit {code}")
    if not os.path.exists(f"{out}/{NAMES[0]}.txt"):
        print("\n".join(err.splitlines()[-30:]))
    return out


def tree(lines):
    """Pretty Debug text as nodes (header, children)."""
    root = ("", [])
    stack = [root]
    for l in lines:
        t = l.strip()
        if t[:1] in "}])" and len(stack) > 1:
            stack.pop()
            if t.endswith(("{", "[", "(")):
                node = (t, [])
                stack[-1][1].append(node)
                stack.append(node)
            continue
        node = (t, [])
        stack[-1][1].append(node)
        if t.endswith(("{", "[", "(")):
            stack.append(node)
    return root[1][0]


def text(n):
    return "\n".join([n[0].rstrip(",")] + [text(c) for c in n[1]])


def walk(n, path, out):
    for c in n[1]:
        m = re.match(r"(\w+): (.*)", c[0])
        name = m[1] if m else ""
        if c[0].endswith("["):
            if name in ("storeys", "basements"):
                for i, el in enumerate(c[1]):
                    walk(el, f"{path}{name}[{i}].", out)
            else:
                out[path + name] += [text(el) for el in c[1]]
        elif c[1]:
            walk(c, f"{path}{name}." if name else path, out)
        else:
            out[path + "="].append(c[0])


def whose(e):
    got = dict(re.findall(r"^(family|ty|kind|role|system|service|name|what|class): (.*)$", e, re.M))
    head = re.match(r"\w*", e)[0]
    return " ".join([head] + [f"{k}={v.rstrip(',(')}" for k, v in got.items()])


def shape(e):
    return FLOAT.sub("#", re.sub(r"wall: Some\(\n\d+\n\)", "wall", e))


def point(e):
    m = re.search(r"^at: \(\n(\S+?),?\n(\S+?),?\n", e, re.M)
    return (float(m[1].rstrip(",")), float(m[2].rstrip(","))) if m else None


def compare(a, b):
    ea, eb = collections.defaultdict(list), collections.defaultdict(list)
    walk(tree(a), "", ea)
    walk(tree(b), "", eb)
    rows, step = collections.Counter(), collections.defaultdict(float)
    for key in sorted(set(ea) | set(eb)):
        ca, cb = collections.Counter(ea.get(key, [])), collections.Counter(eb.get(key, []))
        gone, added = list((ca - cb).elements()), list((cb - ca).elements())
        where = re.sub(r"\[\d+\]", "[*]", key)
        free = collections.defaultdict(list)
        for e in added:
            free[shape(e)].append(e)
        for e in gone:
            pool = free.get(shape(e))
            if pool:
                p = point(e)
                best = min(pool, key=lambda x: sum((i - j) ** 2 for i, j in zip(p, point(x))) if p and point(x) else 0)
                pool.remove(best)
                rows["moved", where, whose(e)] += 1
                if p and point(best):
                    q = point(best)
                    k = (where, whose(e))
                    step[k] = max(step[k], ((p[0] - q[0]) ** 2 + (p[1] - q[1]) ** 2) ** 0.5)
            else:
                rows["gone", where, whose(e)] += 1
        for e in (x for pool in free.values() for x in pool):
            rows["added", where, whose(e)] += 1
    return rows, step


old, new = dump(OLD), dump(NEW)
for name in NAMES:
    a, b = (open(f"{d}/{name}.txt", encoding="utf-8").read().splitlines() for d in (old, new))
    rows, step = compare(a, b)
    print(f"### {name}: {len(a)} -> {len(b)} lines, {sum(rows.values())} element(s) differ")
    for (kind, where, who), n in sorted(rows.items(), key=lambda r: -r[1])[:40]:
        far = f", up to {step[where, who]:.3f} m" if kind == "moved" and (where, who) in step else ""
        print(f"DIFF {name} | {kind} {n} | {where} | {who[:120]}{far}")
