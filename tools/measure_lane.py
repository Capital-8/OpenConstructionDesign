# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""The generator lane of ddc-app as ci_shard.py runs it, in parts: rest | h01 | h11 (run in the checkout to test)."""
import subprocess
import sys

sys.path.insert(0, "tools")
import ci_shard
import known_tests

part = sys.argv[1]
crate, tier = "ddc-app", "generator"
print(subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True).stdout)
shards, _ = ci_shard.assign(ci_shard.metadata(crate), 1, tier)
for cmd in ci_shard.commands(crate, shards[0], True, tier):
    print("+ " + " ".join(cmd), flush=True)
    subprocess.run(cmd, check=True)
solo = ci_shard.SOLO[crate]["app_ai_b"]
seen = known_tests.Outcome()
for cmd in ci_shard.commands(crate, shards[0], False, tier):
    if part == "rest":
        cmd = cmd + ["--skip", "e2e_ai_h01_tower::"]
    else:
        cmd = cmd[:cmd.index("--tests")] + ["--test", "app_ai_b", "--", "--exact", solo[f"app_ai_b:{part}_tower"]]
    seen.run(cmd)
sys.exit(known_tests.report(crate, seen, known_tests.load(known_tests.UNFINISHED), known_tests.load(known_tests.TIMING)))
