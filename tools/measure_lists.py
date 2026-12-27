# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The names of the three generator jobs of ddc-app against those of the one job before (run in the checkout to test)."""
import collections
import subprocess
import sys

sys.path.insert(0, "tools")
import ci_shard
import ci_tiers


def names(cmd):
    cmd = [x for x in cmd if x != "--no-fail-fast"] + ["--list"]
    print("+ " + " ".join(cmd)[:300], flush=True)
    out, prog = collections.Counter(), None
    p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    for line in p.stdout.splitlines():
        if line.strip().startswith("Running "):
            prog = line.split("(")[0].split("Running ")[1].strip().replace("\\", "/")
        elif line.endswith(": test"):
            out[(prog, line[:-6])] += 1
    if p.returncode:
        sys.exit(p.stdout[-3000:])
    return out


base = ["cargo", "test", "-p", "ddc-app", "--locked", "--tests", "--"]
subprocess.run(base[:-1] + ["--no-run"], check=True)
old = names(base + ci_tiers.filters("ddc-app", "generator"))
shards, _ = ci_shard.assign(ci_shard.metadata("ddc-app"), 3, "generator")
new = collections.Counter()
for k, shard in enumerate(shards, 1):
    for cmd in ci_shard.commands("ddc-app", shard, False, "generator"):
        got = names([x for x in cmd])
        print(f"NAMES job {k}/3: {sum(got.values())}", *(sorted(n for _, n in got) if len(got) < 4 else []))
        new += got
# a test target listed by the solo jobs prints the same source path as before
print(f"NAMES one job before: {sum(old.values())}, three jobs together: {sum(new.values())}")
print("NAMES missing", sorted((old - new).elements()))
print("NAMES too many", sorted((new - old).elements()))
print("NAMES", "equal" if old == new and old else "DIFFERENT")
sys.exit(old != new or not old)
