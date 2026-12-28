# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: the central openings, the bench, the services test and the golden moves, 2.1.3 against the candidate. Never joins."""
import json, os, re, subprocess

OLD, NEW = "a5fd4a5d7", "2270239c5"
tree = os.path.abspath("../w-gap")
env = {**os.environ, "CARGO_TARGET_DIR": os.path.abspath("../target-gap"), "CARGO_PROFILE_DEV_DEBUG": "0"}

COURT = r'''
fn inside_probe(q: (f64, f64), r: &[(f64, f64)]) -> bool {
    let mut hit = false;
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        if (a.1 > q.1) != (b.1 > q.1) && q.0 < a.0 + (q.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            hit = !hit;
        }
    }
    hit
}

fn covered(a: (f64, f64), b: (f64, f64), segs: &[((f64, f64), (f64, f64))]) -> (f64, f64) {
    let len = (b.0 - a.0).hypot(b.1 - a.1);
    let u = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let mut iv = vec![];
    let mut off: f64 = 0.0;
    for (p, q) in segs {
        let d = |x: &(f64, f64)| ((x.0 - a.0) * -u.1 + (x.1 - a.1) * u.0).abs();
        if d(p) > 0.6 || d(q) > 0.6 {
            continue;
        }
        let t = |x: &(f64, f64)| (x.0 - a.0) * u.0 + (x.1 - a.1) * u.1;
        let (s, e) = (t(p).min(t(q)).max(0.0), t(p).max(t(q)).min(len));
        if e > s {
            iv.push((s, e));
            off = off.max(d(p));
        }
    }
    iv.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut sum, mut end) = (0.0, 0.0f64);
    for (s, e) in iv {
        sum += (e - s.max(end)).max(0.0);
        end = end.max(e);
    }
    (sum / len, off)
}

#[test]
fn probe_court() {
    for (name, v) in briefs() {
        let name = name.to_string();
        let s = parse_spec(&v).unwrap();
        let p = build_project(&s).unwrap();
        let Some(c) = p.court.clone() else {
            if name == "office_court" || name == "data_apartment_block" {
                eprintln!("COURT {name} no court field");
            }
            continue;
        };
        let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for q in &c {
            lo = (lo.0.min(q.0), lo.1.min(q.1));
            hi = (hi.0.max(q.0), hi.1.max(q.1));
        }
        let pts: Vec<(f64, f64)> = (0..400)
            .map(|i| (lo.0 + (hi.0 - lo.0) * ((i % 20) as f64 + 0.5) / 20.0, lo.1 + (hi.1 - lo.1) * ((i / 20) as f64 + 0.5) / 20.0))
            .filter(|q| inside_probe(*q, &c))
            .collect();
        let roofed = pts
            .iter()
            .filter(|q| std::iter::once(&p.roof).chain(&p.extra_roofs).any(|r| inside_probe(**q, &r.ring)))
            .count();
        eprintln!("COURT {name} {:.2},{:.2} {:.2}x{:.2} roofed {roofed}/{}", lo.0, lo.1, hi.0 - lo.0, hi.1 - lo.1, pts.len());
        for (k, st) in p.storeys.iter().enumerate() {
            let l = &st.layout;
            let hole = l.slab_holes.iter().any(|h| *h == c);
            let roomed = pts.iter().filter(|q| l.rooms.iter().any(|r| inside_probe(**q, &r.polygon))).count();
            let segs: Vec<_> = l.walls.iter().map(|w| (w.a, w.b)).chain(st.curtains.iter().map(|w| (w.a, w.b))).collect();
            let mut edges = vec![];
            for i in 0..c.len() {
                let (f, off) = covered(c[i], c[(i + 1) % c.len()], &segs);
                edges.push(format!("{f:.2}@{off:.2}"));
            }
            let mut roles = std::collections::BTreeSet::new();
            let (mut doors, mut windows) = (0, 0);
            for (wi, w) in l.walls.iter().enumerate() {
                let on = (0..c.len()).any(|i| covered(c[i], c[(i + 1) % c.len()], &[(w.a, w.b)]).0 > 0.05);
                if !on {
                    continue;
                }
                roles.insert(format!("{:?}", w.role));
                for o in l.openings.iter().filter(|o| o.wall == wi) {
                    if o.door {
                        doors += 1;
                    } else {
                        windows += 1;
                    }
                }
            }
            eprintln!(
                "COURT {name} s{k} hole {hole} room_points {roomed} edges {} roles {roles:?} doors {doors} windows {windows} curtains {} railings {}",
                edges.join(" "),
                st.curtains.len(),
                st.railings.len()
            );
        }
    }
}
'''
GOLD = 'for (n, (h, m)) in &now {\n        eprintln!("GOLD {n} {h} {}", serde_json::to_string(m).unwrap());\n    }\n    '


def git(*a, cwd="."):
    subprocess.run(["git", *a], cwd=cwd, check=True)


def out(*a):
    return subprocess.run(["git", *a], check=True, capture_output=True, text=True).stdout.strip()


def put(sha):
    if not os.path.exists(tree):
        git("worktree", "add", "--detach", tree, sha)
    git("checkout", "-q", "-f", sha, cwd=tree)


def test(binary, name, extra=None):
    feat = ["--features", "generator"] if "generator = []" in open(f"{tree}/crates/gen/Cargo.toml").read() else []
    r = subprocess.run(["cargo", "test", "-p", "ddc-gen", *feat, "--test", binary, "--", name, "--nocapture"], cwd=tree,
                       env={**env, **(extra or {})}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    return r.stdout


seen = {}


def golden(sha):
    """Name to (hash, metrics) of the fifteen pinned projects at `sha`."""
    if sha not in seen:
        put(sha)
        path = f"{tree}/crates/gen/tests/gen_b/golden.rs"
        src = open(path, encoding="utf-8").read()
        anchor = "assert_eq!(now.len(), 15);"
        assert src.count(anchor) == 1
        open(path, "w", encoding="utf-8").write(src.replace(anchor, GOLD + anchor))
        o = test("gen_b", "the_fifteen")
        seen[sha] = {n: (h, json.loads(m)) for n, h, m in re.findall(r"^GOLD (\S+) (\S+) (\{.*\})$", o, re.M)}
        if len(seen[sha]) != 15:
            print(f"NOGOLD {sha}\n" + "\n".join(o.splitlines()[-20:]))
    return seen[sha]


def moves(tag, a, b):
    for n in sorted(set(a) & set(b)):
        d = [f"{k} {a[n][1].get(k)}->{b[n][1].get(k)}" for k in sorted(set(a[n][1]) | set(b[n][1])) if a[n][1].get(k) != b[n][1].get(k)]
        if d or a[n][0] != b[n][0]:
            print(f"{tag} {n}: {'; '.join(d) or 'geometry only'}"[:700])


bench = {}
for tag, sha in (("OLD", OLD), ("NEW", NEW)):
    put(sha)
    with open(f"{tree}/crates/gen/tests/gen_b/golden.rs", "a", encoding="utf-8") as f:
        f.write(COURT)
    print(f"===== {tag} {sha}")
    o = test("gen_b", "probe_court")
    print("\n".join(l for l in o.splitlines() if l.startswith(("COURT", "error"))), flush=True)
    o = test("gen_c", "services_every_typology")
    print("\n".join(f"SVC {tag} {l}" for l in o.splitlines() if l.startswith(("== ", "   ", "error"))), flush=True)
    report = os.path.abspath(f"../bench-{tag}.json")
    o = test("gen_e", "the_bench_holds", {"DDC_BENCH_OUT": report})
    hit = o.find("bench regressed")
    print(f"BENCHFAIL {tag}\n" + (o[hit:].split("\nnote:")[0] if hit >= 0 else "\n".join(o.splitlines()[-12:])), flush=True)
    bench[tag] = json.load(open(report, encoding="utf-8"))["briefs"] if os.path.exists(report) else {}

a, b = bench["OLD"], bench["NEW"]
print(f"BENCHSIZE old {len(a)} new {len(b)} only_old {sorted(set(a) - set(b))} only_new {sorted(set(b) - set(a))}")
for n in sorted(set(a) & set(b)):
    x, y = a[n].get("metrics", {}), b[n].get("metrics", {})
    d = [f"{k} {x.get(k)}->{y.get(k)}" for k in sorted(set(x) | set(y)) if x.get(k) != y.get(k) and "runtime" not in k]
    if d or a[n].get("refused") != b[n].get("refused"):
        print(f"BENCHDIFF {n}: {'; '.join(d)} refused {a[n].get('refused')}->{b[n].get('refused')}")

moves("GOLDTOTAL", golden(OLD), golden(NEW))
for sha in out("rev-list", "--topo-order", "--reverse", "--no-merges", f"{OLD}..{NEW}", "--", "crates/gen/src", "crates/gen/data", "crates/model/src", "crates/geom/src").split():
    print(f"COMMIT {out('log', '-1', '--format=%h %s', sha)[:110]}", flush=True)
    moves(f"MOVE {sha[:9]}", golden(out("rev-parse", f"{sha}^")), golden(sha))
