# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: the gen reds with candidate reverts, and what lies in the large openings. Never joins."""
import os, re, subprocess
import probe_lib
from probe_lib import box, child, inside, nums, rings, uprights
from probe_lib import tree as tree_of

TESTS = """the_south_facade_bows_out trees_differ_in_size basements_build_under_plotted_plates
the_plate_keeps_its_set_backs an_end_stair_without_room the_builder_holds_no_number_outside_the_rules
ventilation_serves_every_room every_cooker_hood_has_power services_drain_every_wc services_kitchen_has_power a_square_45_m_plate one_more_floor_keeps_every_key appliances_come_once
services_every_typology the_fifteen_pinned the_bench_holds without_the_rule_or_without_room
stairs_stand_apart_and_are_wide_enough_with_one_place_lost""".split()
tree = os.path.abspath("../w-reds")
env = {**os.environ, "CARGO_TARGET_DIR": os.path.abspath("../target-reds"), "CARGO_PROFILE_DEV_DEBUG": "0"}


def git(*a, cwd="."):
    subprocess.run(["git", *a], cwd=cwd, check=True)


HEAD = "9fcf0c45e"
VARIANTS = {
    "A": (HEAD, "75e33af6c 05a28540d"),
    "C": (HEAD, "75e33af6c 05a28540d becbd3cf8 7f9d51365"),
    "D": ("4d2b07686", ""),
    "E": ("a5fd4a5d7", ""),
}


def put(sha, reverts):
    if not os.path.exists(tree):
        git("worktree", "add", "--detach", tree, sha)
    subprocess.run(["git", "revert", "--quit"], cwd=tree)
    git("reset", "-q", "--hard", cwd=tree)
    git("checkout", "-q", "-f", sha, cwd=tree)
    if reverts:
        order = subprocess.run(["git", "log", "--no-walk", "--date-order", "--format=%h", *reverts.split()], cwd=tree,
                               check=True, capture_output=True, text=True).stdout.split()
        git("revert", "--no-commit", *order, cwd=tree)


NEW_DRAIN = """
/// Replayed on 2.1.3: the drain test of the 2.1.4 fix.
#[test]
fn services_drain_every_wc() {
    let p = build_project(&parse_spec(&json!({"typology": "apartment_section", "floors": 5, "services": true})).unwrap()).unwrap();
    assert_eq!(metric(&p, "water_unserved"), 0.0);
}
"""


def replay():
    """The new tests of the stair and drain fixes, on the released code."""
    git("checkout", "75e33af6c", "--", "crates/gen/tests/gen_e/fire_egress.rs", cwd=tree)
    with open(f"{tree}/crates/gen/tests/gen_c/services.rs", "a", encoding="utf-8") as f:
        f.write(NEW_DRAIN)


table = {}
for tag, (sha, reverts) in VARIANTS.items():
    put(sha, reverts)
    if tag == "E":
        replay()
    feat = ["--features", "generator"] if "generator = []" in open(f"{tree}/crates/gen/Cargo.toml").read() else []
    r = subprocess.run(["cargo", "test", "-p", "ddc-gen", *feat, "--no-fail-fast", "--", *TESTS], cwd=tree, env=env,
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    print(f"===== {tag} {sha} minus [{reverts}] exit {r.returncode}", flush=True)
    for line in r.stdout.splitlines():
        m = re.match(r"test (\S+) \.\.\. (\w+)", line)
        if m:
            table.setdefault(m[1].split("::")[-1], {})[tag] = m[2]
    keep = 0
    for line in r.stdout.splitlines():
        if re.match(r"---- .* stdout ----", line):
            keep = 7
        if keep or line.startswith("error"):
            print(line[:900])
            keep = max(0, keep - 1)

print("\nTABLE test | " + " | ".join(VARIANTS))
for t in sorted(table):
    print(f"TABLE {t} | " + " | ".join(table[t].get(v, "-") for v in VARIANTS))


def points(n):
    for c in n[1]:
        if c[0].endswith("(") and len(c[1]) == 2 and len(nums(c)) == 2:
            yield tuple(nums(c))
        else:
            yield from points(c)


# the two site tests on every gen commit since 2.1.3, oldest first
commits = subprocess.run(["git", "rev-list", "--topo-order", "--reverse", "--no-merges", "a5fd4a5d7..160cf324e", "--",
                          "crates/gen/src", "crates/gen/data"], check=True, capture_output=True, text=True).stdout.split()
for sha in commits:
    put(sha, "")
    r = subprocess.run(["cargo", "test", "-p", "ddc-gen", "--test", "gen_d", "--", "basements_build_under_plotted_plates",
                        "the_plate_keeps_its_set_backs"], cwd=tree, env=env, stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, text=True, errors="replace")
    subject = subprocess.run(["git", "log", "-1", "--format=%h %p %s", sha], check=True, capture_output=True, text=True).stdout.strip()
    got = " ".join(re.findall(r"^test \S+ \.\.\. (\w+)", r.stdout, re.M)) or f"exit {r.returncode}"
    print(f"SITE {got} | {subject[:110]}", flush=True)

put(*VARIANTS["A"])
probe_lib.tree_dir = tree
for name in ("data_apartment_block", "office_court"):
    out = probe_lib.dump_here("A")
    if not out:
        break
    root = tree_of(open(f"{out}/{name}.txt", encoding="utf-8").read().splitlines())
    lv = []
    for group, tag in (("storeys", "s"), ("basements", "b")):
        c = child(root, group)
        lv += [(f"{tag}{i}", child(st, "layout")) for i, st in enumerate(c[1] if c else [])]
    ups = uprights(root)
    for j, (lname, lay) in enumerate(lv):
        for h, hole in enumerate(rings(lay, "slab_holes")):
            b = box(hole)
            if (b[2] - b[0]) * (b[3] - b[1]) <= 1.0 or any(inside((u[1], u[2]), hole) for u in ups):
                continue
            found = []
            for other, olay in lv[max(0, j - 1):j + 1]:
                for kind in ("stairs", "shafts"):
                    c = child(olay, kind)
                    for i, x in enumerate(c[1] if c else []):
                        if any(b[0] - 0.05 <= p[0] <= b[2] + 0.05 and b[1] - 0.05 <= p[1] <= b[3] + 0.05 for p in points(x)):
                            found.append(f"{kind[:-1]} {other}#{i}")
            print(f"HOLE {name} {lname}#{h} {b[0]:.2f},{b[1]:.2f} {b[2] - b[0]:.2f}x{b[3] - b[1]:.2f} : {' '.join(found) or 'NOTHING'}")
