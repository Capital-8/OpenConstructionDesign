#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Tests of tools/open_time_gate.py: python tools/test_open_time_gate.py."""
import contextlib
import io
import json
import os
import subprocess
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import known_tests  # noqa: E402
import open_time_gate as g  # noqa: E402

# total and model build of the 100k file as measured on a fast and on a slow runner
FAST, SLOW = (38.0, 30.0), (56.5, 47.0)


def runs(total, model, gain=1.0, stage=10.0):
    text = "".join(
        f"test x ... OPEN-TIME {f}: 1.0 MB, 5 plan elements | parse 1.00 | model {model * gain:.2f} | ui_ready 1.00 "
        f"| total {total * gain * k:.2f} s\nOPEN-TIME {f} stages: parse 1.00, c_meshes {stage * gain:.2f}\n"
        for f, k in (("foreign100k", 1.0), ("roundtrip2k", 0.1)))
    return [g.parse(text)] * g.TURNS  # the short file takes three times as many


def judge(ref, head):
    return g.judge(ref, head, ref * 3, head * 3)


class Judge(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(runs(*FAST)[0]["foreign100k"], (38.0, 30.0, {"parse": 1.0, "c_meshes": 10.0}))

    def test_the_same_times_pass_on_both_kinds_of_machine(self):
        for m in (FAST, SLOW):
            bad, warn, _ = judge(runs(*m), runs(*m))
            self.assertEqual((bad, warn), ([], []), m)

    def test_ten_percent_slower_is_red_on_both_kinds_of_machine(self):
        for m in (FAST, SLOW):
            bad, _, _ = judge(runs(*m), runs(*m, gain=1.10))
            self.assertEqual(sorted(x.split(":")[0] for x in bad), ["foreign100k", "roundtrip2k"], m)

    def test_model_budget_holds_only_where_the_release_has_room(self):
        over = g.parse("OPEN-TIME foreign100k: | model 46.00 | u | total 38.00 s\nOPEN-TIME foreign100k stages: a 1.00\n")
        head = [dict(r, foreign100k=over["foreign100k"]) for r in runs(*FAST)]
        self.assertIn("budget 45 s", " ".join(judge(runs(*FAST), head)[0]))
        self.assertEqual(judge(runs(*SLOW), runs(*SLOW))[0], [])

    def test_a_slower_stage_warns_and_stays_green(self):
        bad, warn, _ = judge(runs(*FAST), runs(*FAST, stage=12.0))
        self.assertEqual((bad, len(warn)), ([], 2))
        self.assertIn("c_meshes", warn[0])

    def test_a_missing_measurement_is_red(self):
        bad, _, _ = judge([{}] * g.TURNS, runs(*FAST))
        self.assertIn("release: foreign100k measured 0 of 3 times", bad)

    def test_a_release_that_disagrees_with_itself_is_red(self):
        def short(t):
            return dict(runs(*FAST)[0], roundtrip2k=(t, 3.0, {"parse": 1.0}))
        noisy = [short(4.0 + 0.3 * (k % 2)) for k in range(g.SHORT_TURNS)]
        steady = [short(4.0 + 0.3 * (k % 3 == 0)) for k in range(g.SHORT_TURNS)]
        self.assertIn("not measurable", " ".join(g.judge(runs(*FAST), runs(*FAST), noisy, noisy)[0]))
        self.assertEqual(g.judge(runs(*FAST), runs(*FAST), steady, steady)[0], [])

    def test_the_release_is_built_with_the_features_of_the_head(self):
        calls = []

        def cargo(cmd, **_):
            calls.append(cmd)
            return subprocess.CompletedProcess(cmd, 0, stdout=json.dumps(
                {"reason": "compiler-artifact", "executable": "x", "profile": {"test": True}}).encode())
        with mock.patch.object(g.subprocess, "run", cargo), mock.patch.object(g.shutil, "copyfile"), \
                mock.patch.object(g.shutil, "copy2"), contextlib.redirect_stdout(io.StringIO()):
            g.build_ref("nowhere", ["--features", "link,test-hooks"])
        (built,) = [c for c in calls if c[0] == "cargo"]
        self.assertEqual(built[-2:], ["--features", "link,test-hooks"])

    def test_known_tests_reads_the_verdict(self):
        for bad in ([], ["too slow"]):
            with contextlib.redirect_stdout(io.StringIO()):
                lines, rc = g.verdict("a::" + g.TEST, bad)
            o = known_tests.Outcome()
            o.add(lines, rc)
            self.assertEqual((o.failed, o.passed, o.problems),
                             ({"a::" + g.TEST}, set(), []) if bad else (set(), {"a::" + g.TEST}, []))


if __name__ == "__main__":
    unittest.main()
