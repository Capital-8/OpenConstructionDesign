# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: why form_ziggurat changed, and what differs in data_house. Never joins."""
import collections, difflib, glob, os, re, subprocess

os.environ["CARGO_TARGET_DIR"] = os.path.abspath("target-probe")


def run(cmd, cwd, env=None):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace", env={**os.environ, **(env or {})})
    return r.returncode, r.stdout, r.stderr


def tree(sha):
    d = os.path.abspath(f"../w-{sha.replace('~', '-')}")
    if not os.path.exists(d):
        code, _, err = run(["git", "worktree", "add", "--detach", d, sha], ".")
        if code:
            run(["git", "fetch", "origin", sha.split("~")[0]], ".")
            code, _, err = run(["git", "worktree", "add", "--detach", d, sha], ".")
        assert code == 0, err
    return d


def patch(path, anchor, text, after=True):
    s = open(path, encoding="utf-8", newline="").read()
    if s.count(anchor) != 1:
        print(f"PATCH MISSED {path}: {anchor!r} {s.count(anchor)}")
        return
    s = s.replace(anchor, anchor + text if after else text + anchor)
    open(path, "w", encoding="utf-8", newline="").write(s)


print("##### ZIGGURAT")
for sha in ["e39f41e40", "cc89bfbf6", "32cd1e535", "8d5971260~1", "8d5971260", "588f8a933"]:
    d = tree(sha)
    suite = f"{d}/crates/gen/bench/suite.rs"
    patch(suite, "let gates = check_project(&s, &p);", '\n    for x in gates.failures.iter().chain(&gates.warnings) { eprintln!("NORM {x:?}"); }')
    patch(suite, "if !of_room[r].is_empty() && far.is_finite() {",
          'eprintln!("EGR s{i} {:?} at {:?} far {far:.2} stairs {}", m.kind, g.polygon.first(), l.stairs.len());\n            ', after=False)
    code, out, err = run(["cargo", "run", "-q", "-p", "ddc-gen", "--example", "gen_bench", "--", "form_ziggurat"], d)
    print(f"=== {sha} exit {code}")
    print("\n".join(l for l in out.splitlines() if l.startswith(("brief", "form_ziggurat"))))
    lines = err.splitlines()
    if code:
        print("\n".join(lines[-30:]))
    for l in lines:
        if l.startswith("NORM "):
            print(l[:300])
    egr = sorted((l for l in lines if l.startswith("EGR ")), key=lambda l: -float(re.search(r"far ([\d.]+)", l)[1]))
    print("\n".join(list(dict.fromkeys(egr))[:8]))

print("##### DATA_HOUSE")
dumps = {}
for sha in ["f5498ffce", "0e6944caf", "588f8a933"]:
    d = tree(sha)
    out_file = os.path.abspath(f"../house-{sha}.txt")
    golden = glob.glob(f"{d}/crates/gen/tests/**/golden.rs", recursive=True)[0]
    patch(golden, 'let p = build_project(&s).unwrap_or_else(|e| panic!("{name}: {e}"));',
          '\n        if name == "data_house" { std::fs::write(std::env::var("DUMP").unwrap(), format!("{p:#?}")).unwrap(); eprintln!("BRIEF {v}"); }')
    binary = os.path.basename(os.path.dirname(golden))
    binary = "golden" if binary == "tests" else binary
    feat = ["--features", "generator"] if "generator = []" in open(f"{d}/crates/gen/Cargo.toml").read() else []
    code, out, err = run(["cargo", "test", "-p", "ddc-gen", *feat, "--test", binary, "the_fifteen", "--", "--nocapture"], d, {"DUMP": out_file})
    print(f"=== {sha} exit {code}")
    for l in (out + err).splitlines():
        if l.startswith(("data_house", "BRIEF ", "test result")):
            print(l[:400])
    if not os.path.exists(out_file):
        print("\n".join(err.splitlines()[-30:]))
        continue
    dumps[sha] = open(out_file, encoding="utf-8").read().splitlines()


def paths(lines):
    """Each line with the field path of its struct nesting."""
    stack, out = [], []
    for l in lines:
        ind = (len(l) - len(l.lstrip())) // 4
        t = l.strip()
        del stack[ind:]
        out.append(".".join(stack) + " | " + t)
        m = re.match(r"(\w+):", t)
        stack += [""] * (ind - len(stack))
        stack.append(m[1] if m else "[]" if t[:1] in "([" or t[:1].isupper() else "")
    return [re.sub(r"\.{2,}", ".", x) for x in out]


base = dumps.get("f5498ffce")
for sha in ["0e6944caf", "588f8a933"]:
    if base is None or sha not in dumps:
        continue
    a, b = paths(base), paths(dumps[sha])
    count, sample = collections.Counter(), {}
    for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, a, b, autojunk=False).get_opcodes():
        if tag == "equal":
            continue
        for sign, part in (("-", a[i1:i2]), ("+", b[j1:j2])):
            for x in part:
                path, _, val = x.partition(" | ")
                field = re.match(r"(\w+):", val)
                key = f"{sign} {path}.{field[1] if field else ''}"
                count[key] += 1
                sample.setdefault(key, val[:80])
    print(f"=== data_house f5498ffce -> {sha}: {len(base)} -> {len(dumps[sha])} lines, {sum(count.values())} differ")
    for key, n in count.most_common(40):
        print(f"{n:6} {key}   e.g. {sample[key]}")
