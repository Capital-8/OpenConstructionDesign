# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Golden dumps and hole reading for probe_reds.py. In the nine golden projects with equal metrics, every upright pipe or duct through a
slab has its opening and every opening has its reason. Never joins."""
import collections, glob, os, re, shutil, subprocess

os.environ["CARGO_TARGET_DIR"] = os.path.abspath("target-probe")
def run(cmd, cwd, env=None):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace", env={**os.environ, **(env or {})})
    return r.returncode, r.stdout, r.stderr


NAMES = ["cantilever", "data_apartment_block", "data_hotel", "data_house", "data_mixed_use", "data_office", "hotel_basement_curve", "office_court", "tower_podium"]
FLOAT = re.compile(r"-?\d+\.\d+(?:e-?\d+)?")
ANCHOR = 'let p = build_project(&s).unwrap_or_else(|e| panic!("{name}: {e}"));'
WRITE = """
        let at = format!("{}/{name}", std::env::var("DUMP").unwrap());
        std::fs::write(format!("{at}.txt"), format!("{p:#?}")).unwrap();
        let g = ddc_gen::project::check_project(&s, &p);
        std::fs::write(format!("{at}.chk"), g.failures.iter().chain(&g.warnings).cloned().collect::<Vec<_>>().join("\\n")).unwrap();"""
tree_dir = os.path.abspath("../w-chain")


def dump(sha):
    if not os.path.exists(tree_dir):
        assert run(["git", "worktree", "add", "--detach", tree_dir, sha], ".")[0] == 0
    code, _, err = run(["git", "checkout", "-q", "-f", sha], tree_dir)
    assert code == 0, err
    out = os.path.abspath(f"../dump-{sha}")
    os.makedirs(out, exist_ok=True)
    golden = glob.glob(f"{tree_dir}/crates/gen/tests/**/golden.rs", recursive=True)[0]
    text = open(golden, encoding="utf-8", newline="").read()
    if text.count(ANCHOR) != 1:
        return None
    open(golden, "w", encoding="utf-8", newline="").write(text.replace(ANCHOR, ANCHOR + WRITE))
    binary = os.path.basename(os.path.dirname(golden))
    binary = "golden" if binary == "tests" else binary
    feat = ["--features", "generator"] if "generator = []" in open(f"{tree_dir}/crates/gen/Cargo.toml").read() else []
    code, o, err = run(["cargo", "test", "-q", "-p", "ddc-gen", *feat, "--test", binary, "the_fifteen"], tree_dir, {"DUMP": out})
    if not all(os.path.exists(f"{out}/{n}.chk") for n in NAMES):
        print(f"=== {sha}: no dump\n" + "\n".join(err.splitlines()[-25:]))
        return None
    return out


def tree(lines):
    """Pretty Debug text as nodes (header, children)."""
    root = ("", [])
    stack = [root]
    for l in lines:
        t = l.strip()
        if t[:1] in "}])" and len(stack) > 1:
            stack.pop()
            if not t.endswith(("{", "[", "(")):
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


def nums(n):
    return [float(x) for x in re.findall(r"-?\d+\.\d+(?:e-?\d+)?|-?\d+(?=,|$)", text(n), re.M)]


def nodes(n, head):
    """Every node below `n` whose header ends with `head`."""
    for c in n[1]:
        if c[0].endswith(head):
            yield c
        yield from nodes(c, head)


def child(n, name):
    return next((c for c in n[1] if c[0].startswith(name + ":")), None)


def rings(n, name):
    c = child(n, name)
    return [] if c is None else [[tuple(nums(q)) for q in ring[1]] for ring in c[1]]


def box(r):
    return [min(p[0] for p in r), min(p[1] for p in r), max(p[0] for p in r), max(p[1] for p in r)]


def inside(q, r):
    hit = False
    for (ax, ay), (bx, by) in zip(r, r[1:] + r[:1]):
        if (ay > q[1]) != (by > q[1]) and q[0] < ax + (q[1] - ay) / (by - ay) * (bx - ax):
            hit = not hit
    return hit


def holds(r, x, y, half):
    return all(inside((x + dx, y + dy), r) for dx in (-half, half) for dy in (-half, half))


def levels(root):
    out = []
    for group, tag in (("storeys", "s"), ("basements", "b")):
        c = child(root, group)
        for i, st in enumerate(c[1] if c else []):
            lay = child(st, "layout")
            slab = child(lay, "slab")
            out.append({
                "name": f"{tag}{i}",
                "z": float(child(st, "elevation")[0].split(":")[1].strip(" ,")),
                "holes": rings(lay, "slab_holes"),
                "shafts": [[tuple(nums(q)) for q in child(s, "ring")[1]] for s in (child(lay, "shafts") or ("", []))[1]],
                "slab": [tuple(nums(q)) for q in slab[1]] if slab else [],
            })
    return out


def uprights(root):
    """(what, x, y, z low, z high, half width) of every upright stretch."""
    out = []
    for kind in ("GRun {", "GDuct {"):
        for r in nodes(root, kind):
            pts = [tuple(nums(q)) for q in child(r, "points")[1]]
            size = child(r, "section" if kind == "GRun {" else "size")
            half = max(nums(size) or [float(v) for v in re.findall(r"[\d.]+", size[0])]) / 2.0
            sys = child(r, "sys")[0].split(":", 1)[1].strip(" ,({")
            for a, b in zip(pts, pts[1:]):
                if abs(a[0] - b[0]) < 1e-6 and abs(a[1] - b[1]) < 1e-6 and abs(a[2] - b[2]) > 1e-6:
                    out.append((sys, a[0], a[1], min(a[2], b[2]), max(a[2], b[2]), half))
    return out


def openings(name, tag, lines, gap):
    root = tree(lines)
    lv, up = levels(root), uprights(root)
    low = min(l["z"] for l in lv)
    court = child(root, "court")
    court = [[tuple(nums(q)) for q in r[1]] for r in court[1]] if court and court[1] else []
    n = collections.Counter()
    bad = []
    used = {(l["name"], i): [] for l in lv for i in range(len(l["holes"]))}
    for sys, x, y, z0, z1, half in up:
        for l in lv:
            if not z0 < l["z"] - 0.1 < z1:
                continue
            found = [i for i, h in enumerate(l["holes"]) if inside((x, y), h)]
            for i in found:
                used[l["name"], i].append(sys)
            if l["z"] <= low:
                k = "lowest_slab"
            elif any(holds(l["holes"][i], x, y, half + gap - 1e-6) for i in found):
                k = "hole_clear"
            elif any(holds(l["holes"][i], x, y, half - 1e-6) for i in found):
                k = "hole_tight"
            elif found:
                k = "hole_cuts"
            elif any(inside((x, y), s) for s in l["shafts"]):
                k = "shaft"
            elif any(inside((x, y), c) for c in court) or (l["slab"] and not inside((x, y), l["slab"])):
                k = "off_slab"
            else:
                k = "NO_HOLE"
            n[k] += 1
            if k in ("hole_tight", "hole_cuts", "NO_HOLE"):
                bad.append(f"{k} {l['name']} {sys} at {x:.3f},{y:.3f} d {2 * half:.3f}")
    for l in lv:
        for i, h in enumerate(l["holes"]):
            b = box(h)
            area = (b[2] - b[0]) * (b[3] - b[1])
            n["holes"] += 1
            if used[l["name"], i]:
                n["holes_with_riser"] += 1
            elif area > 1.0:
                n["holes_large_no_riser"] += 1
            else:
                n["holes_SMALL_EMPTY"] += 1
                bad.append(f"empty {l['name']} hole {b[0]:.3f},{b[1]:.3f} {b[2] - b[0]:.3f}x{b[3] - b[1]:.3f}")
    print(f"SUM {tag} | {name} | levels {len(lv)} uprights {len(up)} | " + " ".join(f"{k} {v}" for k, v in sorted(n.items())))
    for line, c in list(collections.Counter(re.sub(r" [sb]\d+ ", " * ", x) for x in bad).items())[:14]:
        print(f"BAD {tag} | {name} | {c}x {line}")



DUMPS = {}


def dump_here(tag):
    """The golden dumps of the tree as it stands."""
    if tag in DUMPS:
        return DUMPS[tag]
    out = os.path.abspath(f"../dump-{tag}")
    os.makedirs(out, exist_ok=True)
    golden = glob.glob(f"{tree_dir}/crates/gen/tests/**/golden.rs", recursive=True)[0]
    source = open(golden, encoding="utf-8", newline="").read()
    if source.count(ANCHOR) == 1:
        open(golden, "w", encoding="utf-8", newline="").write(source.replace(ANCHOR, ANCHOR + WRITE))
        binary = os.path.basename(os.path.dirname(golden))
        binary = "golden" if binary == "tests" else binary
        run(["cargo", "test", "-q", "-p", "ddc-gen", "--test", binary, "the_fifteen"], tree_dir, {"DUMP": out})
    DUMPS[tag] = out if all(os.path.exists(f"{out}/{n}.chk") for n in NAMES) else None
    print(f"DUMP {tag} {'ok' if DUMPS[tag] else 'failed'}")
    return DUMPS[tag]
