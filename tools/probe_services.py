# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: generation time before and after the egress doors, then which commit changed what
in the nine golden projects with equal metrics. Never joins."""
import collections, glob, os, re, shutil, subprocess

os.environ["CARGO_TARGET_DIR"] = os.path.abspath("target-probe")
MAIN = '''#[path = "../bench/suite.rs"]
#[allow(dead_code)]
mod suite;
use ddc_gen::project::{build_project, parse_spec};

fn main() {
    for b in suite::load_briefs() {
        let Ok(s) = parse_spec(&b.spec) else { continue };
        let (mut best, mut ground) = (f64::MAX, (0, 0));
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let Ok(p) = build_project(&s) else { break };
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            let l = &p.storeys[0].layout;
            ground = (l.rooms.len(), l.openings.iter().filter(|o| o.door).count());
        }
        println!("T {} {best:.2} rooms {} doors {}", b.name, ground.0, ground.1);
    }
}
'''


def run(cmd, cwd):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return r.returncode, r.stdout, r.stderr


bins = {}
for sha in ["588f8a933", "f252f366e"]:
    d = os.path.abspath(f"../w-{sha}")
    if run(["git", "worktree", "add", "--detach", d, sha], ".")[0]:
        run(["git", "fetch", "origin", "fix/egress-doors-214"], ".")
        code, _, err = run(["git", "worktree", "add", "--detach", d, sha], ".")
        assert code == 0, err
    open(f"{d}/crates/gen/examples/probe_time.rs", "w", encoding="utf-8").write(MAIN)
    code, _, err = run(["cargo", "build", "--release", "-q", "-p", "ddc-gen", "--example", "probe_time"], d)
    assert code == 0, err[-3000:]
    exe = f"target-probe/release/examples/probe_time{'.exe' if os.name == 'nt' else ''}"
    os.replace(exe, f"time-{sha}.exe")
    bins[sha] = (os.path.abspath(f"time-{sha}.exe"), d)

got = {sha: {} for sha in bins}
for _ in range(3):  # alternate, so a slow spell of the machine hits both
    for sha, (exe, d) in bins.items():
        code, out, err = run([exe], d)
        assert code == 0, err[-3000:]
        for line in out.splitlines():
            if line.startswith("T "):
                _, name, ms, rest = line.split(" ", 3)
                old = got[sha].get(name)
                got[sha][name] = (min(float(ms), old[0]) if old else float(ms), rest)

a, b = got.values()
both = [n for n in a if n in b]
for n in sorted(both, key=lambda n: -int(a[n][1].split()[1]))[:12] + ["form_ziggurat", "courtyard_block"]:
    if n in a and n in b:
        print(f"TIME {n}: {a[n][0]:.1f} -> {b[n][0]:.1f} ms ({(b[n][0] / a[n][0] - 1) * 100:+.1f} %) | {a[n][1]} -> {b[n][1]}")
sa, sb = sum(a[n][0] for n in both), sum(b[n][0] for n in both)
print(f"TIME all {len(both)} briefs: {sa:.0f} -> {sb:.0f} ms ({(sb / sa - 1) * 100:+.1f} %)")
worst = max(both, key=lambda n: b[n][0] / a[n][0])
print(f"TIME worst: {worst} {a[worst][0]:.1f} -> {b[worst][0]:.1f} ms")


CHAIN = "f5498ffce 666c0f84c 2f616f7ce 02e820346 254004030 455bfe3c1 b77128a4b 10c5f79a6 e7cacabd1 644e3dd0b d1bceecbc 977977cb1 9496e31a1 0e6944caf 07954cbad 87f494212 13ef47536 aee848e54 3a4560a5e 4abd71bd2 8fba4cc4a 5ec62f088 ef28081bb 4f78ca89f 8091e818d 988f49435 8a2cbd629 9e5ed0f45 a30ca94af bbcbcae87 2176d5912 355373d93 d537367d5 b3f830fb0 8d5971260 4bf90b930 dc39de5a5 377ae95ac 4efe10c8d cc3c4a9f1 42d543bbb 779ce2a57 ff0bd3ac2 b0eedd1c4 9e8529039 588f8a933".split()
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


def elements(lines):
    """List elements by path, indices into walls and fixtures replaced by what they point at."""
    e = collections.defaultdict(list)
    walk(tree(lines), "", e)
    walls = {k[: -len("walls")]: list(v) for k, v in e.items() if k.endswith(".layout.walls")}
    fixtures = {k: list(v) for k, v in e.items() if k.endswith(".layout.fixtures")}

    def fixture(m):
        own = fixtures.get(f"storeys[{m[1]}].layout.fixtures", [])
        if int(m[2]) >= len(own):
            return m[0]
        x = own[int(m[2])]
        return f"storey: {m[1]}\nfixture: " + " ".join(re.findall(r'family: "[^"]*"', x) + FLOAT.findall(x)[:2])

    for prefix, w in walls.items():
        def wall(m):
            i = int(m[2] or m[3])
            return f"{m[1]}: " + " ".join(FLOAT.findall(w[i])[:4]) if i < len(w) else m[0]

        for key in (prefix + "openings", prefix + "fixtures"):
            if key in e:
                e[key] = [re.sub(r"\b(wall): (?:Some\(\n(\d+)|(\d+))", wall, x) for x in e[key]]
    for key in [k for k in e if k.endswith(".links")]:
        e[key] = [re.sub(r"storey: (\d+)\nfixture: (\d+)", fixture, x) for x in e[key]]
    return e


def whose(x):
    got = dict(re.findall(r"^(family|ty|kind|role|system|sys|service|name|what|class): (.*)$", x, re.M))
    return " ".join([re.match(r"\w*", x)[0]] + [f"{k}={v.rstrip(',(')}" for k, v in got.items()])


def compare(ea, eb):
    rows = collections.Counter()
    for key in sorted(set(ea) | set(eb)):
        ca, cb = collections.Counter(ea.get(key, [])), collections.Counter(eb.get(key, []))
        if ca == cb:
            if ea.get(key) != eb.get(key):
                rows["reordered", re.sub(r"\[\d+\]", "[*]", key), ""] += 1
            continue
        where = re.sub(r"\[\d+\]", "[*]", key)
        free = collections.Counter(FLOAT.sub("#", x) for x in (cb - ca).elements())
        for x in (ca - cb).elements():
            moved = free[FLOAT.sub("#", x)] > 0
            free[FLOAT.sub("#", x)] -= moved
            rows["moved" if moved else "gone", where, whose(x)] += 1
        for x in (cb - ca).elements():
            if free[FLOAT.sub("#", x)] > 0:
                free[FLOAT.sub("#", x)] -= 1
                rows["added", where, whose(x)] += 1
    return rows


def report(tag, old, new):
    for name in NAMES:
        read = lambda d, ext: open(f"{d}/{name}.{ext}", encoding="utf-8").read().splitlines()
        a, b = read(old, "txt"), read(new, "txt")
        if a != b:
            for (kind, where, who), n in sorted(compare(elements(a), elements(b)).items(), key=lambda r: -r[1])[:30]:
                print(f"DIFF {tag} | {name} | {kind} {n} | {where} | {who[:100]}")
        ca, cb = read(old, "chk"), read(new, "chk")
        for sign, lines in (("-", sorted(set(ca) - set(cb))), ("+", sorted(set(cb) - set(ca)))):
            for line in lines[:8]:
                print(f"CHK {tag} | {name} | {sign} {line[:220]}")


first = prev = None
for sha in CHAIN:
    now = dump(sha)
    print(f"STEP {sha} {'ok' if now else 'skipped'}", flush=True)
    if now is None:
        continue
    if prev:
        report(sha, prev, now)
        if prev != first:
            shutil.rmtree(prev)
    first, prev = first or now, now
report("TOTAL", first, prev)
