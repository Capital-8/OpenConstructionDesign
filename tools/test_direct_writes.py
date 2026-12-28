# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""No file of the user is written in place: python tools/test_direct_writes.py [list]

A write straight into a file empties it first, so a full disk or a crash loses the old one. Write
with `ddc_io::fsutil::replace_durably` or `safe_file::write_atomic`. A write to a path called
tmp, part or probe is the first half of that; any other needs a line with its reason in
tools/direct_writes.tsv. `list` prints the places that have none."""
import os
import re
import sys
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ALLOW = os.path.join(ROOT, "tools", "direct_writes.tsv")
QUIET = re.compile(r"""//[^\n]*|/\*.*?\*/|\bb?r(#*)".*?"\1|"(?:\\.|[^"\\])*"|'(?:\\[^']+|\\'|[^\\'\n])'""", re.S)
WRITE = re.compile(r"\b(?:fs::write|fs::copy|File::create)\s*\(|\.truncate\(\s*true\s*\)")
TEST = re.compile(r"#\[(?:cfg\(\s*(?:all\(\s*)?test\b[^\]]*|test)\]")
MOD = re.compile(r"\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
PATH = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')
SIDE = re.compile(r"\b(?:\w+_)?(?:tmp|part|probe)\b")


def blank(m):
    return re.sub(r"[^\n]", " ", m if isinstance(m, str) else m[0])


def close(s, i, a, b):
    """The place after the `b` that closes the `a` at `i`."""
    deep = 0
    for m in re.compile("[" + re.escape(a + b) + "]").finditer(s, i):
        deep += 1 if m[0] == a else -1
        if deep == 0:
            return m.end()
    return len(s)


def production(text):
    """The source with comments, strings and test items blanked."""
    s, out, at = QUIET.sub(blank, text), [], 0
    while m := TEST.search(s, at):
        stop = re.compile(r"[{;]").search(s, m.end())
        end = len(s) if not stop else stop.end() if stop[0] == ";" else close(s, stop.start(), "{", "}")
        out += [s[at : m.start()], blank(s[m.start() : end])]
        at = end
    return "".join(out) + s[at:]


def test_modules(text):
    """(name, own path or None) of the test modules this source keeps in other files."""
    for m in TEST.finditer(text):
        if d := MOD.match(text, m.end()):
            own = PATH.search(text, m.start(), d.end())
            yield d[1], own and own[1]


def writes(s):
    """(line, function, target) of each write in place."""
    fns = [(m.start(), m[1]) for m in re.finditer(r"\bfn\s+(\w+)", s)]
    for m in WRITE.finditer(s):
        to = "truncate"
        if m[0].endswith("("):
            args = s[m.end() : close(s, m.end() - 1, "(", ")") - 1]
            deep, cut = 0, []
            for i, c in enumerate(args):
                deep += (c in "([{") - (c in ")]}")
                if c == "," and deep == 0:
                    cut.append(i)
            first = cut[0] if cut else len(args)
            to = args[first + 1 :] if "copy" in m[0] else args[:first]
        if not SIDE.search(to):
            fn = [n for p, n in fns if p < m.start()]
            yield s.count("\n", 0, m.start()) + 1, fn[-1] if fn else "-", " ".join(to.split())


def sources():
    for crate in sorted(os.listdir(os.path.join(ROOT, "crates"))):
        for d, _, names in os.walk(os.path.join(ROOT, "crates", crate, "src")):
            for n in sorted(names):
                if n.endswith(".rs"):
                    yield os.path.join(d, n)


def found():
    """{(file, function): [line and target, ...]} over the sources that ship."""
    texts, tests = {}, set()
    for f in sources():
        with open(f, encoding="utf-8") as h:
            text = h.read()
        if any(w in text for w in ("fs::write", "fs::copy", "File::create", ".truncate(")):
            texts[f] = text
        stem = os.path.dirname(f) if os.path.basename(f) in ("mod.rs", "lib.rs", "main.rs") else f[:-3]
        for name, own in test_modules(text):
            at = os.path.join(os.path.dirname(f), own)[:-3] if own else os.path.join(stem, name)
            tests.add(os.path.normpath(at))
    out = {}
    for f, s in texts.items():
        p = os.path.normpath(f)[:-3]
        if any(p == t or p.startswith(t + os.sep) for t in tests):
            continue
        rel = os.path.relpath(f, os.path.join(ROOT, "crates")).replace(os.sep, "/")
        for line, fn, to in writes(production(s)):
            out.setdefault((rel, fn), []).append(f"{line}: {to}")
    return out


def allowed():
    out = {}
    with open(ALLOW, encoding="utf-8") as h:
        for row in h.read().splitlines():
            if row and not row.startswith("#"):
                file, fn, count, why = row.split("\t")
                out[file, fn] = (int(count), why)
    return out


def new_ones(got, allow):
    return [f"crates/{f} in {fn}, line {w}" for (f, fn), ws in sorted(got.items())
            if len(ws) > allow.get((f, fn), (0, ""))[0] for w in ws]


def targets(text):
    return [to for _, _, to in writes(production(text))]


class DirectWrites(unittest.TestCase):
    def test_no_new_write_in_place(self):
        got = found()
        self.assertIn(("app/src/shot_timing.rs", "report"), got, "the search finds nothing")
        self.assertEqual(new_ones(got, allowed()), [], __doc__)

    def test_every_allowed_place_has_a_reason(self):
        for place, (count, why) in allowed().items():
            self.assertTrue(count > 0 and len(why) > 10, place)

    def test_a_planted_write_is_found(self):
        self.assertEqual(targets("fn a() { std::fs::write(&path, b)?; }"), ["&path"])
        self.assertEqual(targets("fn a() { ddc_model::fs::write(\n  d.join(name(1, 2)),\n  b) }"), ["d.join(name(1, 2))"])
        self.assertEqual(targets("fn a() { let f = File::create(out)?; }"), ["out"])
        self.assertEqual(targets("fn a() { fs::copy(&tmp, dest)?; }"), ["dest"])
        self.assertEqual(targets("fn a() { OpenOptions::new().write(true).truncate(true).open(p) }"), ["truncate"])
        got = {("app/src/x.rs", "a"): ["1: p", "2: q"]}
        self.assertEqual(len(new_ones(got, {("app/src/x.rs", "a"): (1, "one of them")})), 2)
        self.assertEqual(new_ones(got, {("app/src/x.rs", "a"): (2, "both of them")}), [])

    def test_side_files_tests_and_comments_do_not_count(self):
        for ok in ("fn a() { fs::write(&tmp, b)?; }", "fn a() { fs::copy(src, &own_part)?; }", "// fs::write(p, b)",
                   'fn a() { say("fs::write(p, b)") }', "#[cfg(test)]\nmod tests { fn a() { fs::write(p, b); } }",
                   "#[test]\nfn a() { fs::write(p, '{'); }"):
            self.assertEqual(targets(ok), [], ok)
        after = "#[cfg(test)]\nmod tests { fn a() { fs::write(p, \"}\"); } }\nfn b() { fs::write(q, x); }"
        self.assertEqual(targets(after), ["q"])
        self.assertEqual(list(test_modules("#[cfg(test)]\n#[path = \"x/y.rs\"]\nmod far;")), [("far", "x/y.rs")])


if __name__ == "__main__":
    if sys.argv[1:] == ["list"]:
        have = allowed() if os.path.exists(ALLOW) else {}
        print("\n".join(new_ones(found(), have)))
    else:
        unittest.main()
