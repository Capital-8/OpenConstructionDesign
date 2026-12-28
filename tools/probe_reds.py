# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""One-off: the same ddc-gen tests on four commits. Never joins."""
import os, re, subprocess

SHAS = ["a5fd4a5d7", "160cf324e", "71b1b5482", "9fcf0c45e"]
TESTS = """the_south_facade_bows_out trees_differ_in_size basements_build_under_plotted_plates
the_plate_keeps_its_set_backs an_end_stair_without_room the_builder_holds_no_number_outside_the_rules
ventilation_serves_every_room every_cooker_hood_has_power services_drain_every_wc services_kitchen_has_power""".split()
tree = os.path.abspath("../w-reds")
env = {**os.environ, "CARGO_TARGET_DIR": os.path.abspath("../target-reds"), "CARGO_PROFILE_DEV_DEBUG": "0"}


def git(*a, cwd="."):
    subprocess.run(["git", *a], cwd=cwd, check=True)


table = {}
for sha in SHAS:
    if not os.path.exists(tree):
        git("worktree", "add", "--detach", tree, sha)
    git("checkout", "-q", "-f", sha, cwd=tree)
    feat = ["--features", "generator"] if "generator = []" in open(f"{tree}/crates/gen/Cargo.toml").read() else []
    r = subprocess.run(["cargo", "test", "-p", "ddc-gen", *feat, "--no-fail-fast", "--", *TESTS], cwd=tree, env=env,
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    print(f"===== {sha} exit {r.returncode}", flush=True)
    for line in r.stdout.splitlines():
        m = re.match(r"test (\S+) \.\.\. (\w+)", line)
        if m:
            table.setdefault(m[1].split("::")[-1], {})[sha] = m[2]
    # panic texts, cut to keep the log readable
    keep = 0
    for line in r.stdout.splitlines():
        if re.match(r"---- .* stdout ----", line):
            keep = 7
        if keep or line.startswith("error"):
            print(line[:900])
            keep = max(0, keep - 1)

print("\nTABLE test | " + " | ".join(SHAS))
for t in sorted(set(table) | set(TESTS)):
    print(f"TABLE {t} | " + " | ".join(table.get(t, {}).get(s, "-") for s in SHAS))
