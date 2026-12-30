"""Self-tests for the scoreboard's ranking, expected failures, suite summary, exit status and page.

    cd bench/scoreboard && python3 -m unittest
    python3 -m unittest discover -s bench/scoreboard      # from the repository root

They need no runtime and no network. test_fetch.py covers the downloads.
"""

from __future__ import annotations

import builtins
import contextlib
import dis
import io
import json
import math
import re
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path
from unittest import mock

import known_main
import page
import scoreboard
import yield_candidates
from scoreboard import Row, Runtime, rank, suite_summary


def runtime(runtime_id: str, role: str = "contender", baseline: bool = False) -> Runtime:
    return Runtime(runtime_id, runtime_id, "1", role, "luau", Path("/nonexistent"), ["{bin}", "{script}"], [runtime_id],
                   baseline=baseline)


RUNTIMES = [runtime("fino-main", "fino"), runtime("lune"), runtime("zune"), runtime("luau", "reference")]


def ok(median: float, low: float | None = None, high: float | None = None, n: int = 5) -> dict:
    return {"status": "ok", "n": n, "median": median, "low": median if low is None else low,
            "high": median if high is None else high, "min": median, "max": median}


def ranked(better: str, cells: dict) -> dict:
    row = {"better": better, "cells": cells}
    rank(row, RUNTIMES)
    return row


class RankTest(unittest.TestCase):
    def test_lower_is_better(self):
        row = ranked("lower", {"fino-main": ok(2.0), "lune": ok(1.0), "zune": ok(1.04)})
        self.assertEqual(row["leader"], "lune")
        self.assertEqual(row["leaders"], ["lune"])
        self.assertEqual(row["cells"]["lune"]["vs_first"], 1.0)
        self.assertEqual(row["cells"]["fino-main"]["vs_first"], 2.0)
        self.assertFalse(row["cells"]["fino-main"]["within_5pct"])
        self.assertTrue(row["cells"]["zune"]["within_5pct"])

    def test_higher_is_better(self):
        row = ranked("higher", {"fino-main": ok(1000.0), "lune": ok(4000.0), "zune": ok(3900.0)})
        self.assertEqual(row["leader"], "lune")
        self.assertEqual(row["cells"]["fino-main"]["vs_first"], 4.0)
        self.assertTrue(row["cells"]["zune"]["within_5pct"])
        self.assertFalse(row["cells"]["fino-main"]["within_5pct"])

    def test_reference_is_compared_but_cannot_lead(self):
        row = ranked("lower", {"fino-main": ok(2.0), "lune": ok(4.0), "luau": ok(1.0)})
        self.assertEqual(row["leader"], "fino-main")
        self.assertEqual(row["leader_overall"], "luau")
        self.assertEqual(row["cells"]["luau"]["vs_first"], 0.5)

    def test_tie_gives_every_tied_column_first_place(self):
        row = ranked("lower", {"fino-main": ok(1.0), "lune": ok(1.0), "zune": ok(3.0)})
        self.assertEqual(row["leaders"], ["fino-main", "lune"])
        self.assertEqual(row["leader"], "fino-main")
        self.assertEqual(row["cells"]["lune"]["vs_first"], 1.0)
        self.assertNotIn("within_noise_of_first", row["cells"]["lune"])
        self.assertEqual(row["cells"]["zune"]["vs_first"], 3.0)

    def test_timeout_is_not_ranked(self):
        row = ranked("lower", {"fino-main": {"status": "timeout", "reason": "no result within 120 s"},
                               "lune": ok(5.0), "zune": ok(9.0)})
        self.assertEqual(row["leaders"], ["lune"])
        for key in ("vs_first", "within_5pct", "within_noise_of_first", "median"):
            self.assertNotIn(key, row["cells"]["fino-main"])

    def test_failure_is_not_ranked(self):
        row = ranked("higher", {"fino-main": {"status": "failed", "reason": "exit 1"}, "lune": ok(5.0), "zune": ok(9.0)})
        self.assertEqual(row["leaders"], ["zune"])
        self.assertNotIn("vs_first", row["cells"]["fino-main"])

    def test_failing_never_improves_a_place(self):
        """Whatever a column measured, replacing its result with a failure or a
        timeout leaves it without a place and the other columns as they were."""
        for better in ("lower", "higher"):
            for fino in (0.001, 1.0, 400.0):
                for status in ("failed", "timeout"):
                    before = ranked(better, {"fino-main": ok(fino), "lune": ok(2.0), "zune": ok(3.0)})
                    after = ranked(better, {"fino-main": {"status": status, "reason": "x"}, "lune": ok(2.0), "zune": ok(3.0)})
                    self.assertNotIn("fino-main", after["leaders"])
                    self.assertNotIn("vs_first", after["cells"]["fino-main"])
                    others = ranked(better, {"lune": ok(2.0), "zune": ok(3.0)})
                    for rid in ("lune", "zune"):
                        self.assertEqual(after["cells"][rid], others["cells"][rid])
                    if "fino-main" not in before["leaders"]:
                        self.assertEqual(after["leaders"], before["leaders"])

    def test_missing_cell(self):
        row = ranked("lower", {"lune": ok(2.0)})  # no cell at all for fino-main, zune, luau
        self.assertEqual(row["leaders"], ["lune"])
        self.assertEqual(set(row["cells"]), {"lune"})

    def test_no_result_at_all(self):
        row = ranked("lower", {"fino-main": {"status": "failed", "reason": "x"},
                               "lune": {"status": "unsupported", "reason": "no program"}, "luau": ok(1.0)})
        self.assertIsNone(row["leader"])
        self.assertEqual(row["leaders"], [])
        self.assertEqual(row["leader_overall"], "luau")
        self.assertIsNone(row["within_noise"])

    def test_within_noise(self):
        row = ranked("lower", {"fino-main": ok(1.1, 0.9, 1.3), "lune": ok(1.0, 0.8, 1.2), "zune": ok(5.0, 4.0, 6.0)})
        self.assertTrue(row["within_noise"])
        self.assertTrue(row["cells"]["fino-main"]["within_noise_of_first"])
        self.assertFalse(row["cells"]["zune"]["within_noise_of_first"])
        apart = ranked("lower", {"fino-main": ok(2.0, 1.9, 2.1), "lune": ok(1.0, 0.9, 1.1)})
        self.assertFalse(apart["within_noise"])
        single = ranked("lower", {"fino-main": ok(2.0, n=1), "lune": ok(1.0, n=1)})
        self.assertIsNone(single["within_noise"])


class RowTest(unittest.TestCase):
    def test_a_failure_discards_the_samples_before_it(self):
        row = Row("tasks-16000", "tasks", "Tasks", "s", "lower")
        row.add("fino-main", 0.001)  # a fast first run ...
        row.mark("fino-main", "timeout", "no result within 120 s")  # ... then a timeout
        row.add("lune", 2.0)
        result = row.finish(RUNTIMES, [])
        self.assertEqual(result["cells"]["fino-main"]["status"], "timeout")
        self.assertEqual(result["leaders"], ["lune"])
        self.assertTrue(scoreboard.is_unexpected(result["cells"]["fino-main"]))
        self.assertEqual(result["cells"]["zune"]["status"], "unsupported")

    def test_totals_and_socket_error_rate(self):
        row = Row("http-plaintext-8", "http", "Plaintext", "req/s", "higher")
        row.judge = scoreboard.judge_socket_errors
        row.add("lune", 1000.0, totals={"socket_errors": 1, "responses": 99}, p50_seconds=0.1)
        row.add("lune", 3000.0, totals={"socket_errors": 3, "responses": 297}, p50_seconds=0.3)
        cell = row.finish(RUNTIMES, [])["cells"]["lune"]
        self.assertEqual((cell["socket_errors"], cell["responses"]), (4, 396))
        self.assertAlmostEqual(cell["socket_error_rate"], 0.01)
        self.assertEqual(cell["status"], "ok")  # exactly at the limit is not above it
        self.assertAlmostEqual(cell["p50_seconds"], 0.2)
        self.assertEqual(scoreboard.socket_error_rate(0, 0), 0.0)


class SocketErrorTest(unittest.TestCase):
    """An HTTP cell is judged once, on the socket errors of all its runs together."""

    FINO, LUNE, ZUNE = RUNTIMES[0], RUNTIMES[1], RUNTIMES[2]

    def row(self, runs: dict[str, list[tuple[float, int, int]]]) -> dict:
        row = Row("http-plaintext-1024", "http", "Plaintext", "req/s", "higher")
        row.judge = scoreboard.judge_socket_errors
        for runtime_id, samples in runs.items():
            for rate, responses, errors in samples:
                row.add(runtime_id, rate, totals={"socket_errors": errors, "responses": responses})
        return row.finish(RUNTIMES, [])

    def test_one_bad_run_does_not_decide(self):
        """Lune's three observed runs: 1.04%, 0.005% and 0.26% of the requests."""
        runs = [(27_000.0, 53_858, 565), (32_000.0, 64_000, 3), (31_000.0, 62_000, 162)]
        for order in (runs, runs[::-1], [runs[1], runs[0], runs[2]]):
            cell = self.row({"lune": order, "zune": [(10.0, 100, 0)]})["cells"]["lune"]
            self.assertEqual(cell["status"], "ok")
            self.assertEqual(cell["median"], 31_000.0)
            self.assertAlmostEqual(cell["socket_error_rate"], 730 / (179_858 + 730))

    def test_a_clean_cell_still_shows_its_rate(self):
        cell = self.row({"lune": [(1000.0, 5000, 0)]})["cells"]["lune"]
        self.assertEqual((cell["status"], cell["socket_error_rate"], cell["socket_errors"]), ("ok", 0.0, 0))

    def test_over_the_limit_keeps_the_number_but_not_the_rank(self):
        result = self.row({"lune": [(50_000.0, 9_800, 200), (52_000.0, 9_800, 200)], "zune": [(10.0, 100, 0)]})
        cell = result["cells"]["lune"]
        self.assertEqual(cell["status"], "unranked")
        self.assertEqual(cell["median"], 51_000.0)
        self.assertAlmostEqual(cell["socket_error_rate"], 0.02)
        self.assertEqual(cell["reason"], "400 socket errors against 19,600 responses over 2 runs: 2.00% of the requests,"
                                         " above the 1% limit")
        self.assertEqual(result["leaders"], ["zune"])  # 10 req/s leads: the unranked 51,000 is not compared
        self.assertNotIn("vs_first", cell)
        self.assertEqual(result["cells"]["zune"]["vs_first"], 1.0)

    def test_an_unranked_rival_is_no_problem_but_an_unranked_fino_is(self):
        result = self.row({"lune": [(50_000.0, 9_800, 200)], "fino-main": [(900.0, 9_800, 200)]})
        self.assertFalse(scoreboard.is_unexpected(result["cells"]["lune"]))
        self.assertIsNone(scoreboard.cell_problem(result["cells"]["lune"], self.LUNE))
        self.assertIn("not ranked", scoreboard.cell_problem(result["cells"]["fino-main"], self.FINO))
        self.assertEqual(result["leaders"], [])

    def test_no_entry_can_make_the_outcome_depend_on_the_run(self):
        manifest = json.loads(scoreboard.MANIFEST.read_text())
        self.assertFalse([entry for entry in manifest["expected_failures"] if "socket" in entry.get("match", "")])


class ExpectationTest(unittest.TestCase):
    ENTRIES = [
        {"row": "http-*", "runtime": "seal", "status": "failed", "match": r"\(exit 101\)", "reason": "seal exits"},
        {"row": "tasks-1000000", "runtime": "baseline-fino", "status": "timeout", "reason": "quadratic scheduler"},
    ]
    BASELINE = runtime("fino-main", "fino", baseline=True)
    CANDIDATE = runtime("fino-candidate", "fino")

    def judge(self, row_id: str, who: Runtime, cell: dict) -> dict:
        scoreboard.judge_expectation(cell, scoreboard.expectation_for(self.ENTRIES, row_id, who))
        return cell

    def test_matching_failure_is_known(self):
        cell = self.judge("http-json-64", runtime("seal"), {"status": "failed", "reason": "server exited (exit 101)"})
        self.assertEqual(cell["expected"], "seal exits")
        self.assertFalse(scoreboard.is_unexpected(cell))
        self.assertIsNone(scoreboard.cell_problem(cell, runtime("seal")))

    def test_a_different_failure_on_a_listed_cell_is_unexpected(self):
        cell = self.judge("http-json-64", runtime("seal"), {"status": "failed", "reason": "3 of 9 responses were wrong"})
        self.assertNotIn("expected", cell)
        self.assertEqual(cell["expected_differs"], "seal exits")
        self.assertTrue(scoreboard.is_unexpected(cell))
        timed_out = self.judge("http-json-64", runtime("seal"), {"status": "timeout", "reason": "(exit 101)"})
        self.assertTrue(scoreboard.is_unexpected(timed_out))

    def test_unlisted_timeout_is_unexpected(self):
        cell = self.judge("tasks-16000", self.BASELINE, {"status": "timeout", "reason": "no result"})
        self.assertTrue(scoreboard.is_unexpected(cell))

    def test_only_the_baseline_column_is_excused(self):
        timeout = {"status": "timeout", "reason": "no result within 120 s"}
        baseline = self.judge("tasks-1000000", self.BASELINE, dict(timeout))
        self.assertEqual(baseline["expected"], "quadratic scheduler")
        self.assertIsNone(scoreboard.cell_problem(baseline, self.BASELINE))
        candidate = self.judge("tasks-1000000", self.CANDIDATE, dict(timeout))
        self.assertNotIn("expected", candidate)
        self.assertEqual(scoreboard.cell_problem(candidate, self.CANDIDATE), "timeout: no result within 120 s")
        # A Fino column that nobody named as the baseline is a build under test.
        unnamed = self.judge("tasks-1000000", runtime("fino-main", "fino"), dict(timeout))
        self.assertTrue(scoreboard.is_unexpected(unnamed))
        other = self.judge("tasks-1000000", runtime("lune"), dict(timeout))
        self.assertTrue(scoreboard.is_unexpected(other))

    def test_no_entry_can_name_a_fino_column_under_test(self):
        """The entry from the review: a timeout listed for `fino`."""
        for name in ("fino", "fino-candidate", "fino-main", "fino-*"):
            entries = [{"row": "tasks-1000000", "runtime": name, "status": "timeout", "reason": "x"}]
            for who in (self.BASELINE, self.CANDIDATE):
                self.assertIsNone(scoreboard.expectation_for(entries, "tasks-1000000", who))
            problems = scoreboard.manifest_problems({"runtimes": {"lune": {}}, "expected_failures": entries})
            self.assertEqual(len(problems), 1)
            self.assertIn("never excused", problems[0])

    def test_a_listed_failure_that_did_not_happen_is_a_problem(self):
        cell = self.judge("tasks-1000000", self.BASELINE, ok(3.0))
        self.assertEqual(cell["stale_expectation"], "quadratic scheduler")
        self.assertFalse(scoreboard.is_unexpected(cell))
        self.assertIn("did not happen", scoreboard.cell_problem(cell, self.BASELINE))
        candidate = self.judge("tasks-1000000", self.CANDIDATE, ok(3.0))  # no entry applies to it
        self.assertIsNone(scoreboard.cell_problem(candidate, self.CANDIDATE))

    def test_manifest_problems(self):
        def problems(**entry) -> list[str]:
            return scoreboard.manifest_problems({"runtimes": {"lune": {}}, "expected_failures": [entry]})
        good = {"row": "http-*", "runtime": "lune", "status": "failed", "match": "exit 1", "reason": "why"}
        self.assertEqual(problems(**good), [])
        self.assertEqual(problems(**{**good, "runtime": "baseline-fino"}), [])
        self.assertIn("unknown keys ['intermittent']", problems(**good, intermittent=True)[0])
        self.assertIn("status must be", problems(**{**good, "status": "flaky"})[0])
        self.assertIn("needs row, runtime, status and reason", problems(row="http-*", runtime="lune", reason="why")[0])
        self.assertIn("pinned runtime", problems(**{**good, "runtime": "elsewhere"})[0])
        self.assertIn("not a regular expression", problems(**{**good, "match": "("})[0])

    def test_the_shipped_manifest_is_well_formed(self):
        manifest = json.loads(scoreboard.MANIFEST.read_text())
        self.assertEqual(scoreboard.manifest_problems(manifest), [])
        fino = sorted(entry["row"] for entry in manifest["expected_failures"] if entry["runtime"] == "baseline-fino")
        self.assertEqual(fino, ["tasks-1000000"])  # the baseline's one, and no suite program


def times(seconds: float, runs: int = 3) -> list[float]:
    return [seconds] * runs


class SuiteSummaryTest(unittest.TestCase):
    IDS = ["fino-main", "lune", "luau"]
    PROGRAMS = ["bench/tests/a.lua", "bench/tests/b.lua", "bench/tests/c.lua"]

    def samples(self, fino: tuple[float, float, float]) -> dict:
        per_runtime = {"fino-main": fino, "lune": (1.0, 1.0, 1.0), "luau": (2.0, 2.0, 2.0)}
        return {path: {rid: {"run": times(per_runtime[rid][index])} for rid in self.IDS}
                for index, path in enumerate(self.PROGRAMS)}

    def summary(self, samples, failures=None, not_compared=frozenset(), reference="luau", ids=None):
        failures = failures or {}
        for path, per_runtime in failures.items():
            for rid in per_runtime:
                samples[path].pop(rid, None)
        return suite_summary(ids or self.IDS, reference, self.PROGRAMS, samples, failures, set(not_compared))

    def test_geometric_mean_over_the_same_set(self):
        result = self.summary(self.samples((1.0, 2.0, 4.0)))
        self.assertEqual(result["compared"], self.PROGRAMS)
        self.assertEqual(result["benchmarks_in_mean"], 3)
        self.assertAlmostEqual(result["cells"]["fino-main"]["median"], 2.0)
        self.assertAlmostEqual(result["cells"]["lune"]["median"], 1.0)
        self.assertEqual(result["cells"]["fino-main"]["programs_missed"], 0)

    def test_timeout_on_a_slow_program_removes_the_mean_instead_of_improving_it(self):
        """The reported defect: 400 times slower on one of three programs put
        Fino well behind; letting that program time out put Fino first."""
        slow = self.summary(self.samples((0.5, 0.5, 400.0)))
        self.assertGreater(slow["cells"]["fino-main"]["median"], 4 * slow["cells"]["lune"]["median"])

        timed_out = self.summary(self.samples((0.5, 0.5, 400.0)),
                                 {"bench/tests/c.lua": {"fino-main": {"status": "timeout", "reason": "no result within 300 s"}}})
        cell = timed_out["cells"]["fino-main"]
        self.assertEqual(cell["status"], "timeout")
        self.assertNotIn("median", cell)
        self.assertEqual((cell["programs_missed"], cell["programs_compared"]), (1, 3))
        self.assertIn("bench/tests/c.lua", cell["reason"])
        # The others are still measured over all three programs.
        self.assertEqual(timed_out["benchmarks_in_mean"], 3)
        self.assertEqual(timed_out["cells"]["lune"], slow["cells"]["lune"])
        row = {"better": "lower", "cells": timed_out["cells"]}
        rank(row, RUNTIMES)
        self.assertEqual(row["leaders"], ["lune"])
        self.assertTrue(scoreboard.is_unexpected(cell))

    def test_failure_removes_the_mean(self):
        result = self.summary(self.samples((0.5, 0.5, 0.5)),
                              {"bench/tests/a.lua": {"fino-main": {"status": "failed", "reason": "exit 1"}},
                               "bench/tests/b.lua": {"fino-main": {"status": "timeout", "reason": "slow"}}})
        cell = result["cells"]["fino-main"]
        self.assertEqual(cell["status"], "failed")
        self.assertIn("did not complete 2 of the 3 compared programs (1 timed out, 1 failed)", cell["reason"])
        self.assertEqual(result["cells"]["lune"]["status"], "ok")

    def test_program_the_reference_fails_is_not_standalone(self):
        result = self.summary(self.samples((1.0, 1.0, 1.0)),
                              {"bench/tests/b.lua": {rid: {"status": "failed", "reason": "needs a harness"} for rid in self.IDS}})
        self.assertEqual(result["not_standalone"], {"bench/tests/b.lua": "needs a harness"})
        self.assertEqual(result["benchmarks_in_mean"], 2)
        self.assertEqual(result["cells"]["fino-main"]["status"], "ok")

    def test_reference_timeout_does_not_drop_the_program(self):
        result = self.summary(self.samples((1.0, 1.0, 1.0)),
                              {"bench/tests/b.lua": {"luau": {"status": "timeout", "reason": "busy machine"}}})
        self.assertEqual(result["not_standalone"], {})
        self.assertEqual(result["cells"]["luau"]["status"], "timeout")
        self.assertEqual(result["cells"]["fino-main"]["status"], "ok")
        self.assertEqual(result["benchmarks_in_mean"], 3)

    def test_a_program_left_out_is_left_out_for_everyone(self):
        result = self.summary(self.samples((1.0, 1.0, 400.0)),
                              {"bench/tests/c.lua": {"lune": {"status": "failed", "reason": "no getfenv"}}},
                              {"bench/tests/c.lua"})
        self.assertEqual(result["not_compared"], ["bench/tests/c.lua"])
        self.assertEqual(result["benchmarks_in_mean"], 2)
        self.assertEqual(result["cells"]["lune"]["status"], "ok")  # the listed failure does not cost the mean
        self.assertAlmostEqual(result["cells"]["fino-main"]["median"], 1.0)
        self.assertEqual(result["cells"]["lune"]["programs_failed"], 1)
        self.assertIn("bench/tests/c.lua", result["failed"]["lune"])

    def test_missing_cell(self):
        samples = self.samples((1.0, 1.0, 1.0))
        del samples["bench/tests/a.lua"]["fino-main"]  # never ran, and no failure was recorded
        result = self.summary(samples)
        self.assertEqual(result["cells"]["fino-main"]["status"], "failed")
        self.assertEqual(result["failed"]["fino-main"]["bench/tests/a.lua"]["reason"], "was not run")
        self.assertEqual(result["cells"]["lune"]["status"], "ok")

    def test_different_benchmark_names_are_a_failure(self):
        samples = self.samples((1.0, 1.0, 1.0))
        samples["bench/tests/a.lua"]["fino-main"] = {"other": times(0.001)}
        result = self.summary(samples)
        self.assertEqual(result["cells"]["fino-main"]["status"], "failed")
        self.assertEqual(result["benchmarks_in_mean"], 3)

    def test_without_the_reference(self):
        ids = ["fino-main", "lune"]
        everyone_fails = {"bench/tests/b.lua": {rid: {"status": "failed", "reason": "x"} for rid in ids}}
        result = self.summary(self.samples((1.0, 1.0, 1.0)), everyone_fails, reference=None, ids=ids)
        self.assertEqual(list(result["not_standalone"]), ["bench/tests/b.lua"])
        self.assertEqual(result["cells"]["fino-main"]["status"], "ok")
        one_times_out = {"bench/tests/b.lua": {"fino-main": {"status": "timeout", "reason": "x"},
                                               "lune": {"status": "failed", "reason": "x"}}}
        result = self.summary(self.samples((1.0, 1.0, 1.0)), one_times_out, reference=None, ids=ids)
        self.assertEqual(result["not_standalone"], {})
        self.assertEqual(result["cells"]["fino-main"]["status"], "timeout")
        self.assertEqual(result["cells"]["lune"]["status"], "failed")

    def test_nothing_to_compare(self):
        result = suite_summary(self.IDS, "luau", [], {}, {}, set())
        self.assertEqual({cell["status"] for cell in result["cells"].values()}, {"skipped"})

    def test_geomean_is_the_mean_of_logs(self):
        result = self.summary(self.samples((0.25, 4.0, 8.0)))
        self.assertAlmostEqual(result["cells"]["fino-main"]["median"], math.exp(math.log(0.25 * 4.0 * 8.0) / 3))


SUITE = ["bench/tests/a.lua", "bench/tests/b.lua", "bench/tests/c.lua"]
C = "luau-bench:bench/tests/c.lua"


def suite_entry(who: str, status: str = "failed", match: str = "no getfenv", row: str = C) -> dict:
    return {"row": row, "runtime": who, "status": status, "match": match, "reason": f"{who} cannot run it"}


class SuiteRulesTest(unittest.TestCase):
    """Which programs leave the mean, and what a manifest entry can and cannot do.

    Three programs. Lune takes 1 s on each and the reference 2 s. Fino takes
    1 s on the first two and 250 s on the third, which puts it 6.3 times
    behind Lune on the mean over all three and level with it without the third.
    """

    MAIN = runtime("fino-main", "fino", baseline=True)
    CANDIDATE = runtime("fino-candidate", "fino")
    LUNE, ZUNE, LUAU = runtime("lune"), runtime("zune"), runtime("luau", "reference")

    def run_suite(self, entries: list[dict], failures: dict | None = None, runtimes: list[Runtime] | None = None):
        runtimes = runtimes or [self.CANDIDATE, self.LUNE, self.LUAU]
        seconds = {"fino-candidate": (1.0, 1.0, 250.0), "fino-main": (1.0, 1.0, 250.0), "lune": (1.0, 1.0, 1.0),
                   "zune": (1.5, 1.5, 1.5), "luau": (2.0, 2.0, 2.0)}
        failures = {path: dict((failures or {}).get(path, {})) for path in SUITE}
        samples = {path: {who.id: {"run": times(seconds[who.id][index])} for who in runtimes
                          if who.id not in failures[path]} for index, path in enumerate(SUITE)}
        manifest = {"expected_failures": entries, "data": {"luau-bench": {"url": "https://example.invalid/luau"}}}
        ctx = scoreboard.Context(scoreboard.Settings.full(), runtimes, manifest, Path("/cache"), Path("/work"),
                                 Path("/stage"), True)
        row = ctx.row("vm-luau-bench", "vm", "Luau benchmark suite", "s", "lower", "")
        scoreboard.summarize_upstream(ctx, row, SUITE, runtimes, samples, failures, 64)
        return ctx, row.finish(runtimes, entries)

    def test_fino_is_behind_on_the_whole_suite(self):
        ctx, row = self.run_suite([])
        self.assertEqual(ctx.problems, [])
        self.assertEqual(row["leaders"], ["lune"])
        self.assertAlmostEqual(row["cells"]["fino-candidate"]["vs_first"], 250 ** (1 / 3))
        self.assertEqual(ctx.upstream["programs_compared"], 3)
        self.assertEqual(ctx.upstream["not_compared"], [])

    def test_an_entry_for_fino_removes_nothing_and_excuses_nothing(self):
        """The review's manifest line, in every spelling: the slow program stays
        compared, a slow Fino stays behind, and a Fino that times out is a problem."""
        timeout = {"bench/tests/c.lua": {"fino-candidate": {"status": "timeout", "reason": "no result within 300 s"}}}
        for who in ("fino", "fino-candidate", "baseline-fino"):
            entries = [suite_entry(who, "timeout", "no result")]
            ctx, row = self.run_suite(entries)
            self.assertEqual(ctx.upstream["programs_compared"], 3)
            self.assertEqual(row["leaders"], ["lune"])
            self.assertGreater(row["cells"]["fino-candidate"]["vs_first"], 6.2)

            ctx, row = self.run_suite(entries, timeout)
            cell = row["cells"]["fino-candidate"]
            self.assertEqual(ctx.upstream["programs_compared"], 3)
            self.assertEqual((cell["status"], cell["programs_missed"]), ("timeout", 1))
            self.assertNotIn("median", cell)
            self.assertNotIn("expected", cell)
            self.assertEqual(row["leaders"], ["lune"])
            self.assertIsNotNone(scoreboard.cell_problem(cell, self.CANDIDATE))

    def test_a_hard_failure_of_fino_is_never_a_reason_to_drop_a_program(self):
        failed = {"bench/tests/c.lua": {"fino-main": {"status": "failed", "reason": "no getfenv here"}}}
        ctx, row = self.run_suite([suite_entry("baseline-fino")], failed, [self.MAIN, self.LUNE, self.LUAU])
        cell = row["cells"]["fino-main"]
        self.assertEqual(ctx.upstream["programs_compared"], 3)
        self.assertEqual(cell["status"], "failed")  # no mean, not ranked ...
        self.assertNotIn("median", cell)
        self.assertEqual(cell["expected"], "baseline-fino cannot run it")  # ... but known, for the baseline only
        self.assertIsNone(scoreboard.cell_problem(cell, self.MAIN))
        self.assertEqual(row["leaders"], ["lune"])

    def test_the_baseline_entry_does_not_cover_a_candidate(self):
        failed = {"bench/tests/c.lua": {"fino-candidate": {"status": "failed", "reason": "no getfenv here"}}}
        ctx, row = self.run_suite([suite_entry("baseline-fino")], failed)
        self.assertNotIn("expected", row["cells"]["fino-candidate"])
        self.assertEqual(scoreboard.cell_problem(row["cells"]["fino-candidate"], self.CANDIDATE)[:7], "failed:")

    def test_a_rivals_listed_hard_failure_removes_the_program_for_everyone(self):
        failed = {"bench/tests/c.lua": {"lune": {"status": "failed", "reason": "c.luau:7: no getfenv"}}}
        ctx, row = self.run_suite([suite_entry("lune")], failed)
        self.assertEqual(ctx.problems, [])
        self.assertEqual(ctx.upstream["programs_compared"], 2)
        self.assertEqual(ctx.upstream["not_compared"], [{"program": "bench/tests/c.lua", "causes": [
            {"runtime": "lune", "known": "lune cannot run it", "reason": "c.luau:7: no getfenv"}]}])
        self.assertEqual(row["cells"]["lune"]["status"], "ok")
        self.assertAlmostEqual(row["cells"]["fino-candidate"]["vs_first"], 1.0)
        self.assertEqual(ctx.upstream["failed"]["lune"]["bench/tests/c.lua"]["expected"], "lune cannot run it")

    def test_fino_failing_a_removed_program_is_still_a_problem(self):
        failed = {"bench/tests/c.lua": {"lune": {"status": "failed", "reason": "c.luau:7: no getfenv"},
                                        "fino-candidate": {"status": "failed", "reason": "bit32 is nil"}}}
        ctx, row = self.run_suite([suite_entry("lune")], failed)
        self.assertEqual(ctx.problems, ["luau-bench:bench/tests/c.lua / fino-candidate: failed: bit32 is nil"])
        self.assertEqual(row["cells"]["fino-candidate"]["status"], "ok")  # ranked on the two compared programs

    def test_a_timeout_never_removes_a_program(self):
        timeout = {"bench/tests/c.lua": {"lune": {"status": "timeout", "reason": "no result within 300 s"}}}
        for entries, known in (([suite_entry("lune", "timeout", "no result")], True),  # listed as a timeout
                               ([suite_entry("lune")], False),  # listed as a hard failure: not what happened
                               ([], False)):
            ctx, row = self.run_suite(entries, timeout, [self.CANDIDATE, self.LUNE, self.ZUNE, self.LUAU])
            cell = row["cells"]["lune"]
            self.assertEqual(ctx.upstream["programs_compared"], 3)
            self.assertEqual((cell["status"], cell["programs_missed"], cell["programs_compared"]), ("timeout", 1, 3))
            self.assertEqual("expected" in cell, known)
            self.assertEqual(scoreboard.cell_problem(cell, self.LUNE) is None, known)
            self.assertEqual(row["leaders"], ["zune"])
            self.assertGreater(row["cells"]["fino-candidate"]["vs_first"], 4.0)  # still behind, on all three

    def test_a_failure_with_another_message_removes_nothing(self):
        failed = {"bench/tests/c.lua": {"lune": {"status": "failed", "reason": "segmentation fault"}}}
        ctx, row = self.run_suite([suite_entry("lune")], failed)
        self.assertEqual(ctx.upstream["programs_compared"], 3)
        self.assertEqual(row["cells"]["lune"]["status"], "failed")
        self.assertIsNotNone(scoreboard.cell_problem(row["cells"]["lune"], self.LUNE))
        self.assertEqual(row["leaders"], ["fino-candidate"])  # the only contender with a mean; Lune is red

    def test_a_stale_entry_is_a_problem_and_removes_nothing(self):
        ctx, row = self.run_suite([suite_entry("lune")])  # listed, but Lune completes the program
        self.assertEqual(ctx.upstream["programs_compared"], 3)
        self.assertEqual(ctx.upstream["not_compared"], [])
        self.assertGreater(row["cells"]["fino-candidate"]["vs_first"], 6.2)
        self.assertEqual(len(ctx.problems), 1)
        self.assertIn("luau-bench:bench/tests/c.lua / lune: manifest.json lists a known failure here", ctx.problems[0])
        self.assertIn("did not happen", ctx.problems[0])

    def test_an_entry_for_a_program_that_was_not_run_is_ignored(self):
        ctx, _ = self.run_suite([suite_entry("lune", row="luau-bench:bench/tests/elsewhere.lua")])
        self.assertEqual(ctx.problems, [])

    def test_removed_programs_is_a_pure_function_of_what_happened(self):
        entries = [suite_entry("lune"), suite_entry("baseline-fino")]
        failures = {"bench/tests/c.lua": {"lune": {"status": "failed", "reason": "no getfenv"},
                                          "fino-main": {"status": "failed", "reason": "no getfenv"}}}
        removed = scoreboard.removed_programs(entries, [self.MAIN, self.LUNE], SUITE, failures)
        self.assertEqual([cause["runtime"] for cause in removed["bench/tests/c.lua"]], ["lune"])
        self.assertEqual(scoreboard.removed_programs(entries, [self.MAIN], SUITE, failures), {})
        self.assertEqual(scoreboard.removed_programs(entries, [self.MAIN, self.LUNE], SUITE, {}), {})


def stub_group(cells: dict[str, dict], row_id: str = "tasks-1000000", judge=None):
    """A stand-in for a group: one row with the given outcome per runtime.
    A list is samples; a (status, reason) pair is a failure."""
    def group(ctx: scoreboard.Context) -> None:
        row = ctx.row(row_id, "tasks", "Spawn 1,000,000 tasks", "s", "lower", "stub")
        row.judge = judge
        for runtime_id, outcome in cells.items():
            if isinstance(outcome, tuple):
                row.mark(runtime_id, *outcome)
            else:
                for sample in outcome:
                    row.add(runtime_id, *sample) if isinstance(sample, tuple) else row.add(runtime_id, sample)
    return group


class MainExitTest(unittest.TestCase):
    """The exit status of the whole command, with the runtimes and the measuring stubbed out."""

    ENTRIES = [
        {"row": "tasks-1000000", "runtime": "baseline-fino", "status": "timeout", "match": "no result within",
         "reason": "quadratic scheduler"},
        {"row": "tasks-1000000", "runtime": "lune", "status": "failed", "match": "out of Lua stack",
         "reason": "Lune runs out of stack"},
    ]
    TIMEOUT = ("timeout", "no result within 120 s")
    STACK = ("failed", "out of Lua stack")
    GOOD = {"fino-main": TIMEOUT, "fino-candidate": [1.5, 1.6], "lune": STACK, "zune": [1.4, 1.5]}

    def run_main(self, cells: dict | None, *extra: str, entries: list[dict] | None = None, judge=None, group=None):
        """Returns (exit status, results.json or None, everything logged)."""
        with tempfile.TemporaryDirectory() as scratch:
            scratch = Path(scratch)
            manifest = json.loads(scoreboard.MANIFEST.read_text())
            manifest["expected_failures"] = self.ENTRIES if entries is None else entries
            (scratch / "manifest.json").write_text(json.dumps(manifest))

            def resolve(manifest, args, cache):
                runtimes = [runtime(f"fino-{label}", "fino", baseline=label == args.baseline) for label, _ in args.fino]
                runtimes += [runtime("lune"), runtime("zune")]
                described = [{"id": who.id, "name": who.name, "label": who.id.removeprefix("fino-"), "role": who.role,
                              "family": "luau", "version": "1", "status": "present", "baseline": who.baseline,
                              "source": {"path": "/nonexistent"}} for who in runtimes]
                return runtimes, described

            logged = []
            argv = ["--fino", "main=/nonexistent/a", "--fino", "candidate=/nonexistent/b", "--only", "tasks",
                    "--out", str(scratch / "out"), "--cache", str(scratch / "cache"), *extra]
            with mock.patch.object(scoreboard, "MANIFEST", scratch / "manifest.json"), \
                    mock.patch.object(scoreboard, "resolve_runtimes", resolve), \
                    mock.patch.object(scoreboard, "group_tasks", group or stub_group(cells or {}, judge=judge)), \
                    mock.patch.object(scoreboard, "log", logged.append), \
                    mock.patch.object(scoreboard.signal, "signal"), \
                    mock.patch.object(scoreboard.resource, "setrlimit"), \
                    contextlib.redirect_stdout(io.StringIO()):
                status = scoreboard.main(argv)
            results = scratch / "out" / "results.json"
            written = json.loads(results.read_text()) if results.exists() else None
            if written is not None:
                self.assertIn("<title>Luau runtime scoreboard</title>", (scratch / "out" / "index.html").read_text())
                self.assertEqual(list((scratch / "out").glob("work-*")), [])
            return status, written, "\n".join(logged)

    def test_known_failures_of_the_baseline_and_a_rival_exit_zero(self):
        status, results, _ = self.run_main(self.GOOD, "--baseline", "main")
        self.assertEqual(status, 0)
        self.assertEqual(results["unexpected_failures"], [])
        cells = results["rows"][0]["cells"]
        self.assertEqual(cells["fino-main"]["expected"], "quadratic scheduler")
        self.assertEqual(results["rows"][0]["leaders"], ["zune"])

    def test_without_a_baseline_every_fino_column_is_under_test(self):
        status, results, logged = self.run_main(self.GOOD)
        self.assertEqual(status, 1)
        self.assertEqual(results["unexpected_failures"], ["tasks-1000000 / fino-main: timeout: no result within 120 s"])
        self.assertIn("1 problem", logged)

    def test_a_candidate_is_never_excused(self):
        cells = {**self.GOOD, "fino-candidate": self.TIMEOUT}
        status, results, _ = self.run_main(cells, "--baseline", "main")
        self.assertEqual(status, 1)
        self.assertEqual(results["unexpected_failures"],
                         ["tasks-1000000 / fino-candidate: timeout: no result within 120 s"])
        # ... whatever the manifest says: an entry that names a Fino column under test stops the run.
        entry = {"row": "tasks-1000000", "runtime": "fino", "status": "timeout", "reason": "x"}
        status, results, logged = self.run_main(cells, "--baseline", "main", entries=self.ENTRIES + [entry])
        self.assertEqual((status, results), (2, None))
        self.assertIn("never excused", logged)

    def test_an_unlisted_failure_of_a_rival_exits_one(self):
        status, results, _ = self.run_main({**self.GOOD, "zune": ("failed", "exit 1")}, "--baseline", "main")
        self.assertEqual(status, 1)
        self.assertEqual(results["unexpected_failures"], ["tasks-1000000 / zune: failed: exit 1"])

    def test_a_listed_failure_with_another_outcome_exits_one(self):
        status, _, _ = self.run_main({**self.GOOD, "lune": self.TIMEOUT}, "--baseline", "main")
        self.assertEqual(status, 1)

    def test_a_stale_entry_exits_one(self):
        for cells in ({**self.GOOD, "lune": [2.0, 2.1]}, {**self.GOOD, "fino-main": [9.0, 9.1]}):
            status, results, _ = self.run_main(cells, "--baseline", "main")
            self.assertEqual(status, 1)
            self.assertEqual(len(results["unexpected_failures"]), 1)
            self.assertIn("but it did not happen; remove the entry", results["unexpected_failures"][0])

    def test_socket_errors_over_the_limit(self):
        clean, noisy = [(1000.0, {"socket_errors": 0, "responses": 1000})], [(1000.0, {"socket_errors": 50, "responses": 950})]
        judge = scoreboard.judge_socket_errors
        status, results, _ = self.run_main({"fino-candidate": clean, "lune": noisy}, entries=[], judge=judge)
        self.assertEqual(status, 0)  # a rival's errors cost it the rank, not the run
        self.assertEqual(results["rows"][0]["cells"]["lune"]["status"], "unranked")
        status, results, _ = self.run_main({"fino-candidate": noisy, "lune": clean}, entries=[], judge=judge)
        self.assertEqual(status, 1)
        self.assertIn("tasks-1000000 / fino-candidate: not ranked: 50 socket errors", results["unexpected_failures"][0])

    def test_a_group_that_raises_exits_one(self):
        def broken(ctx):
            raise RuntimeError("wrk went away")
        with mock.patch.object(scoreboard.traceback, "print_exc"):
            status, results, _ = self.run_main(None, entries=[], group=broken)
        self.assertEqual(status, 1)
        self.assertEqual(results["unexpected_failures"], ["group tasks stopped early: RuntimeError: wrk went away"])

    def test_a_fino_binary_replaced_during_the_run_exits_one(self):
        with tempfile.TemporaryDirectory() as scratch:
            binary = Path(scratch) / "fino"
            binary.write_bytes(b"first build")
            fino = runtime("fino-candidate", "fino")
            fino.binary = binary
            fino.info.update(binary_sha256=scoreboard.fetch.sha256_file(binary), source={"path": "target/release/fino"})
            pinned = runtime("lune")
            self.assertEqual(scoreboard.changed_binaries([fino, pinned]), [])
            binary.write_bytes(b"second build")
            self.assertEqual(len(scoreboard.changed_binaries([fino, pinned])), 1)
            self.assertIn("fino-candidate: target/release/fino changed during the run",
                          scoreboard.changed_binaries([fino, pinned])[0])
            binary.unlink()  # mid-build: the file is gone
            self.assertEqual(len(scoreboard.changed_binaries([fino, pinned])), 1)

            def group(ctx):
                stub_group({"fino-candidate": [1.0, 1.1], "lune": [2.0, 2.1]})(ctx)
                ctx.runtimes[1].info.update(binary_sha256="0" * 64, source={"path": "target/release/fino"})
            status, results, _ = self.run_main(None, entries=[], group=group)
            self.assertEqual(status, 1)
            self.assertIn("fino-candidate: target/release/fino changed during the run", results["unexpected_failures"][0])

    def test_usage_errors_exit_two_and_write_nothing(self):
        for extra in (("--baseline", "elsewhere"), ("--only", "nonsense"), ("--runtimes", "nonsense")):
            status, results, _ = self.run_main(self.GOOD, *extra)
            self.assertEqual((status, results), (2, None))

    def test_render_refuses_another_schema(self):
        with tempfile.TemporaryDirectory() as scratch:
            old = Path(scratch) / "results.json"
            old.write_text(json.dumps({"schema": scoreboard.RESULTS_SCHEMA - 1}))
            with mock.patch.object(scoreboard, "log", lambda *_: None):
                self.assertEqual(scoreboard.main(["--render", str(old), "--out", str(Path(scratch) / "out")]), 2)
            self.assertFalse((Path(scratch) / "out" / "index.html").exists())


class Table(HTMLParser):
    """Collects the scoreboard table of a page: per row, per cell, (classes, text)."""

    def __init__(self) -> None:
        super().__init__()
        self.tables: list[list[list[tuple[set[str], str]]]] = []
        self.cell: list | None = None

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.tables.append([])
        elif tag == "tr" and self.tables:
            self.tables[-1].append([])
        elif tag in ("td", "th") and self.tables and self.tables[-1]:
            self.cell = [set((dict(attrs).get("class") or "").split()), ""]
            self.tables[-1][-1].append(self.cell)

    def handle_endtag(self, tag):
        if tag in ("td", "th"):
            self.cell[1] = " ".join(self.cell[1].split())
            self.cell = None

    def handle_data(self, data):
        if self.cell is not None:
            self.cell[1] += data + " "


class PageTest(unittest.TestCase):
    """The page and the text table for a synthetic results.json: who is marked
    first, and how a cell without a rank looks. No snapshot is compared."""

    IDS = ["fino-main", "fino-candidate", "lune", "zune", "luau"]

    def results(self, busy: bool = False) -> dict:
        runtimes = [runtime("fino-main", "fino", baseline=True), runtime("fino-candidate", "fino"), runtime("lune"),
                    runtime("zune"), runtime("luau", "reference")]
        entries = [{"row": "tasks-1000000", "runtime": "baseline-fino", "status": "timeout", "reason": "quadratic scheduler"},
                   {"row": "tasks-16000", "runtime": "zune", "status": "failed", "reason": "zune used to fail this"}]
        rows = []

        def add(row_id, title, unit, better, cells, judge=None, notes=None, load=None):
            row = Row(row_id, "tasks", title, unit, better)
            row.judge = judge
            row.notes = notes or {}
            row.load = load or {}
            for runtime_id, outcome in cells.items():
                if isinstance(outcome, tuple):
                    row.mark(runtime_id, *outcome)
                else:
                    for sample in outcome:
                        row.add(runtime_id, *sample) if isinstance(sample, tuple) else row.add(runtime_id, sample)
            rows.append(row.finish(runtimes, entries))

        seen = {"load_average_max": 9.5, "elapsed": 10.0, "busy": 30.0, "own": 9.0}  # others used 2.1 cores
        add("tasks-16000", "Spawn 16,000 tasks", "s", "lower",
            {"fino-main": [50.0, 51.0], "fino-candidate": [0.030, 0.031], "lune": [0.070, 0.072],
             "zune": [0.020, 0.021], "luau": [0.010, 0.011]},
            notes={"lune": "not zero-delay: a lone task.wait() takes 1.1 ms"}, load={"lune": seen} if busy else None)
        add("tasks-1000000", "Spawn 1,000,000 tasks", "s", "lower",
            {"fino-main": ("timeout", "no result within 120 s"), "fino-candidate": ("timeout", "no result within 120 s"),
             "lune": ("failed", "out of Lua stack"), "zune": [1.5, 1.6]})
        add("vm-fib", "fib(32)", "s", "lower",
            {"fino-main": [0.5, 0.5], "fino-candidate": [0.4, 0.4], "lune": [0.4, 0.4], "zune": [0.6, 0.6]})
        hits = lambda rate, errors: [(rate, {"socket_errors": errors, "responses": 10_000 - errors})]
        add("http-plaintext-1024", "Plaintext, 1,024 connections", "req/s", "higher",
            {"fino-main": hits(1500.0, 0), "fino-candidate": hits(9000.0, 0), "lune": hits(32_000.0, 104),
             "zune": hits(30_000.0, 26)}, judge=scoreboard.judge_socket_errors)
        described = [{"id": who.id, "name": "Fino" if who.role == "fino" else who.id.capitalize(),
                      "label": who.id.removeprefix("fino-"), "role": who.role, "family": "luau", "version": "1",
                      "status": "present", "baseline": who.baseline, "source": {"path": "/nonexistent"}}
                     for who in runtimes]
        by_id = {who.id: who for who in runtimes}
        problems = [f"{row['id']} / {rid}: {problem}" for row in rows for rid, cell in row["cells"].items()
                    if (problem := scoreboard.cell_problem(cell, by_id[rid]))]
        return {
            "schema": scoreboard.RESULTS_SCHEMA, "generated_at": "2026-01-01T00:00:00Z", "duration_seconds": 61,
            "mode": "full", "settings": vars(scoreboard.Settings.full()), "groups_run": ["tasks"],
            "machine": {"kernel": "6", "cores": 4, "load_average_at_start": [0.3, 0.2, 0.1],
                        "load_average_at_end": [0.4, 0.3, 0.2], "load_average_max": 9.5 if busy else 1.2,
                        "load_samples": 40, "others_cores_max": 2.1 if busy else 0.05, "busy_cells": int(busy),
                        "busy_share": scoreboard.BUSY_SHARE, "busy": busy},
            "runtimes": described, "groups": [{"id": "tasks", "title": "Tasks", "about": "about"}], "rows": rows,
            "luau_bench": None, "references": json.loads(scoreboard.MANIFEST.read_text())["references"],
            "held_back_rule": {}, "notes": [], "http_error_limit": scoreboard.HTTP_ERROR_LIMIT,
            "task_yields": {"lune": {"name": "wait", "code": "task.wait()", "zero_delay": False,
                                     "lone_yield_seconds": 0.0011,
                                     "note": "not zero-delay: a lone task.wait() takes 1.1 ms"},
                            "zune": {"name": "wait", "code": "task.wait()", "zero_delay": True,
                                     "lone_yield_seconds": 0.000004, "note": ""}},
            "task_yield_rule": scoreboard.YIELD_RULE,
            "json_strictness": {"twitter.json": {
                "integers": 197, "measured_sha256": "8deb3a97", "accepts": ["lune", "zune"],
                "rejects": {"fino-main": "exit 1: outside the safe JSON integer range stack traceback: [C]: in ?",
                            "fino-candidate": "exit 1: outside the safe JSON integer range"}}},
            "unexpected_failures": problems,
        }

    def table(self, html: str) -> dict[str, dict[str, tuple[set[str], str]]]:
        parser = Table()
        parser.feed(html)
        rows = {}
        for cells in parser.tables[0]:
            if len(cells) == len(self.IDS) + 1:
                rows[cells[0][1]] = dict(zip(self.IDS, cells[1:]))
        return rows

    def cell(self, table: dict, title: str, runtime_id: str) -> tuple[set[str], str]:
        return next(cells for name, cells in table.items() if name.startswith(title))[runtime_id]

    def test_leader_marks(self):
        results = self.results()
        table = self.table(page.render(results))
        for title, leaders in (("Spawn 16,000 tasks", ["zune"]), ("Spawn 1,000,000 tasks", ["zune"]),
                               ("fib(32)", ["fino-candidate", "lune"]), ("Plaintext", ["zune"])):
            for runtime_id in self.IDS:
                classes, text = self.cell(table, title, runtime_id)
                self.assertEqual("first" in classes, runtime_id in leaders, (title, runtime_id))
                badge = re.search(r"(?<!than )1st", text) is not None  # not the "faster than 1st" of a reference
                self.assertEqual(badge, runtime_id in leaders, (title, runtime_id, text))
        self.assertIn("1st (tie)", self.cell(table, "fib(32)", "lune")[1])
        self.assertIn("1st (tie)", self.cell(table, "fib(32)", "fino-candidate")[1])
        # The reference is faster than the leader and is compared, but is not first.
        self.assertIn("faster than 1st", self.cell(table, "Spawn 16,000", "luau")[1])
        self.assertIn("1.49× slower", self.cell(table, "Spawn 16,000", "fino-candidate")[1])

    def test_failure_cells(self):
        table = self.table(page.render(self.results()))
        classes, text = self.cell(table, "Spawn 1,000,000", "fino-candidate")
        self.assertIn("problem", classes)
        self.assertIn("timeout", text)
        self.assertIn("unexpected", text)
        classes, text = self.cell(table, "Spawn 1,000,000", "fino-main")  # the baseline's known timeout
        self.assertIn("known", classes)
        self.assertNotIn("problem", classes)
        self.assertIn("known", text)
        classes, text = self.cell(table, "Spawn 1,000,000", "lune")  # no entry in this test: unexpected
        self.assertIn("problem", classes)
        self.assertIn("failed", text)
        self.assertEqual(self.cell(table, "Spawn 1,000,000", "luau")[1], "n/a")
        for runtime_id in ("fino-main", "fino-candidate", "lune"):
            self.assertNotRegex(self.cell(table, "Spawn 1,000,000", runtime_id)[1], r"\d s\b|slower|1st")

    def test_socket_errors_are_always_shown_and_an_unranked_cell_keeps_its_number(self):
        table = self.table(page.render(self.results()))
        classes, text = self.cell(table, "Plaintext", "lune")  # 1.04%: over the limit
        self.assertIn("unranked", classes)
        self.assertNotIn("first", classes)
        self.assertIn("32,000 req/s", text)
        self.assertIn("not ranked: socket errors 1.04%, above the 1% limit", text)
        self.assertNotRegex(text, r"1st|slower|lower than")
        classes, text = self.cell(table, "Plaintext", "zune")  # 0.26%: ranked, and first
        self.assertIn("first", classes)
        self.assertIn("socket errors 0.26%", text)
        self.assertIn("socket errors 0%", self.cell(table, "Plaintext", "fino-candidate")[1])

    def test_stale_entry_note_and_banner(self):
        results = self.results()
        html = page.render(results)
        self.assertIn("listed as a known failure, but it did not happen", self.cell(self.table(html), "Spawn 16,000", "zune")[1])
        self.assertEqual(len(results["unexpected_failures"]), 3)  # candidate timeout, Lune's failure, the stale entry
        self.assertIn("3 problems.", html)
        self.assertIn("tasks-16000 / zune: manifest.json lists a known failure here", html)

    def test_baseline_column_and_yield_note(self):
        html = page.render(self.results())
        table = self.table(html)
        parser = Table()
        parser.feed(html)
        head = [text for _, text in parser.tables[0][0]]
        self.assertIn("Fino (main, baseline)", head[1])
        self.assertIn("not under test", head[1])
        self.assertNotIn("baseline", head[2])
        self.assertIn("not zero-delay: a lone task.wait() takes 1.1 ms", self.cell(table, "Spawn 16,000", "lune")[1])
        self.assertNotIn("zero-delay", self.cell(table, "Spawn 16,000", "zune")[1])
        self.assertIn("Lune <code>task.wait()</code> (not zero-delay: a lone task.wait() takes 1.1 ms)", html)
        self.assertIn("Zune <code>task.wait()</code>.", html)

    def test_the_page_states_the_yield_rule(self):
        html = page.render(self.results())
        self.assertEqual(html.count("Each runtime uses the fastest yield that lets other tasks and due timers run."), 1)
        self.assertIn("a 5 ms timer", html)
        self.assertNotIn("lets all the other tasks run", html)

    def test_the_page_has_the_strictness_note(self):
        html = page.render(self.results())
        self.assertIn("<code>twitter.json</code> as published has 197 integers above 2^53 − 1", html)
        self.assertIn("Strictness, not ranked: the published file is accepted by Lune, Zune; it is rejected by"
                      " Fino (main, baseline) (exit 1: outside the safe JSON integer range)", html)

    def test_busy_machine(self):
        quiet = page.render(self.results())
        self.assertNotIn("Busy machine.", quiet)
        busy = page.render(self.results(busy=True))
        self.assertIn("Busy machine.", busy)
        self.assertIn("1 cell was measured while other processes used more than 1 core, up to 2.1", busy)
        self.assertIn("the 1-minute load average reached 9.50 on 4 cores", busy)
        self.assertIn("busy machine: others used 2.1 cores", self.cell(self.table(busy), "Spawn 16,000", "lune")[1])
        self.assertNotIn("busy machine", self.cell(self.table(busy), "Spawn 16,000", "zune")[1])

    def test_text_table(self):
        lines = page.text_table(self.results()).splitlines()
        fib = next(line for line in lines if line.startswith("fib(32)"))
        self.assertEqual(fib.count("*"), 2)
        plaintext = next(line for line in lines if line.startswith("Plaintext"))
        self.assertIn("(32,000 req/s, not ranked)", plaintext)
        self.assertRegex(plaintext, r"30,000 req/s \*")
        million = next(line for line in lines if line.startswith("Spawn 1,000,000"))
        self.assertIn("timeout (known)", million)
        self.assertIn("timeout (unexpected)", million)
        self.assertIn("Fino (main, baseline)", lines[0])

    def test_removed_programs_are_listed_with_runtime_and_reason(self):
        results = self.results()
        cell = {"n": 3, "median": 1.0, "low": 1.0, "high": 1.0, "min": 1.0, "max": 1.0}
        results["luau_bench"] = {
            "tag": "0.748", "source": "https://example.invalid", "directories": [], "held_back_files": 64,
            "programs_found": 3, "programs_standalone": 2, "programs_compared": 1,
            "not_compared": [{"program": "bench/tests/c.lua", "causes": [
                {"runtime": "lune", "known": "Lune has no getfenv", "reason": "c.luau:7: attempt to call a nil value"}]}],
            "benchmarks": 2, "benchmarks_in_mean": 1, "launches": 3, "inner_runs": 5, "reference": "luau",
            "runtimes": ["fino-candidate", "lune", "luau"], "not_standalone": {"bench/tests/b.lua": "needs a harness"},
            "failed": {"fino-candidate": {}, "luau": {}, "lune": {"bench/tests/c.lua": {
                "status": "failed", "reason": "c.luau:7: attempt to call a nil value", "expected": "Lune has no getfenv"}}},
            "results": [{"program": "bench/tests/a.lua", "name": "run", "compared": True,
                         "cells": {"fino-candidate": cell, "lune": cell, "luau": cell}},
                        {"program": "bench/tests/c.lua", "name": "run", "compared": False,
                         "cells": {"fino-candidate": cell, "luau": cell}}],
        }
        parser = Table()
        parser.feed(page.render(results))
        removed = next(table for table in parser.tables if table[0][1][1] == "Runtime that cannot run it")
        self.assertEqual([[text for _, text in cells] for cells in removed[1:]],
                         [["bench/tests/c.lua", "Lune", "Lune has no getfenv c.luau:7: attempt to call a nil value"]])


class LoadTest(unittest.TestCase):
    def test_summary(self):
        cores = scoreboard.os.cpu_count() or 1
        quiet = scoreboard.load_summary({"load_average_max": 0.5, "elapsed": 10.0, "busy": 10.4, "own": 10.0})
        self.assertAlmostEqual(quiet["others_cores"], 0.04)
        self.assertFalse(quiet["busy"])
        loud = scoreboard.load_summary({"load_average_max": 3.0, "elapsed": 10.0,
                                        "busy": 10.0 + 10.0 * cores * 0.5, "own": 10.0})
        self.assertAlmostEqual(loud["others_cores"], cores * 0.5)
        self.assertTrue(loud["busy"])
        short = scoreboard.load_summary({"load_average_max": 3.0, "elapsed": 0.05, "busy": 0.4, "own": 0.0})
        self.assertEqual((short["others_cores"], short["busy"]), (None, False))  # too short to tell
        unknown = scoreboard.load_summary({"load_average_max": 3.0, "elapsed": 10.0})  # no /proc/stat
        self.assertEqual((unknown["others_cores"], unknown["busy"], unknown["load_average_max"]), (None, False, 3.0))
        own_more = scoreboard.load_summary({"load_average_max": 1.0, "elapsed": 1.0, "busy": 1.0, "own": 1.02})
        self.assertEqual(own_more["others_cores"], 0.0)

    def test_watch_samples_before_and_after_and_adds_up_per_cell(self):
        loads = iter([0.3, 0.4, 8.4, 2.0, 1.0])
        busy, own, clock = iter([100.0, 103.0, 200.0, 209.0]), iter([10.0, 12.0, 20.0, 21.0]), iter([0.0, 2.0, 5.0, 7.0])
        row, other = Row("a", "tasks", "A", "s", "lower"), Row("b", "tasks", "B", "s", "lower")
        with mock.patch.object(scoreboard.os, "getloadavg", lambda: (next(loads), 0.0, 0.0)), \
                mock.patch.object(scoreboard, "cpu_seconds_busy", lambda: next(busy)), \
                mock.patch.object(scoreboard, "cpu_seconds_own", lambda: next(own)), \
                mock.patch.object(scoreboard.time, "monotonic", lambda: next(clock)):
            load = scoreboard.Load()  # samples 0.3
            with load.watch([row, other], "lune"):  # 0.4 before, 8.4 after: 3 s busy, 2 s own, in 2 s
                pass
            with load.watch([row], "lune"):  # 2.0 before, 1.0 after: 9 s busy, 1 s own, in 2 s
                pass
        self.assertEqual((load.load_average_max, load.samples), (8.4, 5))
        self.assertEqual(row.load["lune"], {"load_average_max": 8.4, "elapsed": 4.0, "busy": 12.0, "own": 3.0})
        self.assertEqual(other.load["lune"], {"load_average_max": 8.4, "elapsed": 2.0, "busy": 3.0, "own": 2.0})
        self.assertAlmostEqual(scoreboard.load_summary(row.load["lune"])["others_cores"], 2.25)

    def test_a_cell_carries_its_load_and_a_failed_cell_none(self):
        row = Row("a", "tasks", "A", "s", "lower")
        row.add("lune", 1.0)
        row.mark("zune", "failed", "exit 1")
        seen = {"load_average_max": 8.4, "elapsed": 4.0, "busy": 12.0, "own": 3.0}
        row.load = {"lune": dict(seen), "zune": dict(seen)}
        cells = row.finish(RUNTIMES, [])["cells"]
        self.assertEqual(cells["lune"]["load"]["load_average_max"], 8.4)
        self.assertAlmostEqual(cells["lune"]["load"]["others_cores"], 2.25)
        self.assertNotIn("load", cells["zune"])

    def test_this_machine_can_be_read(self):
        busy = scoreboard.cpu_seconds_busy()
        self.assertTrue(busy is None or busy > 0)
        self.assertGreaterEqual(scoreboard.cpu_seconds_own(), 0.0)


class TaskYieldTest(unittest.TestCase):
    YIELDS = json.loads((scoreboard.PROGRAMS / "tasks" / "yields.json").read_text())

    def test_interleaved(self):
        good = "a1,a2,a3,b1,b2,b3,c1,c2,c3".split(",")
        self.assertTrue(scoreboard.interleaved(good, 3))
        self.assertTrue(scoreboard.interleaved("a1,a2,a3,b3,b1,b2,c2,c3,c1".split(","), 3))  # any order within a step
        # A yield that returns at once runs every task to its end before the next starts.
        self.assertFalse(scoreboard.interleaved("a1,b1,c1,a2,b2,c2,a3,b3,c3".split(","), 3))
        self.assertFalse(scoreboard.interleaved("a1,a2,a3,b1,c1,b2,b3,c2,c3".split(","), 3))
        self.assertFalse(scoreboard.interleaved(good[:-1], 3))  # a task that never finished
        self.assertFalse(scoreboard.interleaved(good + ["c3"], 3))
        self.assertFalse(scoreboard.interleaved([""], 3))

    def test_the_rule_is_one_sentence_everywhere(self):
        rule = "the fastest yield that lets other tasks and due timers run"
        self.assertEqual(scoreboard.YIELD_RULE, rule)
        self.assertIn(rule, (scoreboard.HERE / "README.md").read_text())
        self.assertIn(rule, self.YIELDS["about"])
        self.assertIn(rule, " ".join(yield_candidates.__doc__.split()))
        self.assertIn(rule, dict((group, about) for group, _, about in scoreboard.GROUPS)["tasks"])

    def test_every_candidate_records_both_probes(self):
        entries = {name: entry for name, entry in self.YIELDS.items() if name != "about"}
        self.assertEqual(set(entries), {"fino", "lune", "lute", "zune", "bun", "node"})
        for name, entry in entries.items():
            for candidate, record in entry["candidates"].items():
                where = (name, candidate)
                self.assertIsInstance(record["code"], str, where)
                self.assertIsInstance(record["interleaves"], bool, where)
                if record["interleaves"]:
                    self.assertIsInstance(record["timer_fires"], bool, where)
                    self.assertGreater(record["lone_yield_seconds"], 0, where)
                    self.assertTrue(record["best_seconds"], where)
                    self.assertEqual(set(record["launches"]), set(record["best_seconds"]), where)
                # The reason is there exactly when a probe failed: nobody excludes by hand.
                self.assertEqual("excluded" in record, not yield_candidates.qualifies(record), where)
                self.assertLessEqual(set(record), {"code", "interleaves", "timer_fires", "lone_yield_seconds",
                                                   "best_seconds", "launches", "excluded"}, where)

    def test_every_chosen_yield_is_the_fastest_that_passes_both_probes(self):
        for name, entry in self.YIELDS.items():
            if name == "about":
                continue
            self.assertEqual(yield_candidates.recorded_beaten(entry), [], name)
            self.assertEqual(entry["chosen"], yield_candidates.recorded_winner(entry), name)

    def test_a_yield_that_starves_timers_never_wins(self):
        launches = {"16000": 15, "1000000": 5}
        entry = {"chosen": "defer_self", "candidates": {
            "defer_self": {"code": "defer", "interleaves": True, "timer_fires": False, "lone_yield_seconds": 1e-7,
                           "best_seconds": {"16000": 0.016, "1000000": 1.44}, "launches": launches,
                           "excluded": "a 5 ms timer did not fire"},
            "delay0": {"code": "task.delay(0)", "interleaves": True, "timer_fires": True, "lone_yield_seconds": 1e-4,
                       "best_seconds": {"16000": 0.026, "1000000": 2.1}, "launches": launches},
            "wait": {"code": "task.wait()", "interleaves": True, "timer_fires": True, "lone_yield_seconds": 1e-4,
                     "best_seconds": {"16000": 0.020, "1000000": 1.75}, "launches": launches},
            "stuck": {"code": "never", "interleaves": False, "excluded": "three tasks never finish"}}}
        self.assertEqual(yield_candidates.recorded_winner(entry), "wait")
        self.assertEqual(yield_candidates.recorded_beaten(entry), ["`defer_self` does not pass both probes"])
        self.assertEqual(yield_candidates.recorded_beaten({**entry, "chosen": "wait"}), [])
        self.assertEqual(yield_candidates.recorded_beaten({**entry, "chosen": "delay0"}),
                         ["`wait` is faster at 16,000 tasks", "`wait` is faster at 1,000,000 tasks"])
        self.assertFalse(yield_candidates.qualifies(entry["candidates"]["defer_self"]))
        self.assertFalse(yield_candidates.qualifies(entry["candidates"]["stuck"]))
        # What the reviewer measured for the pinned runtimes, as recorded: these never qualify.
        for name, candidate in (("zune", "defer_self"), ("bun", "microtask"), ("bun", "next_tick"),
                                ("node", "microtask"), ("node", "next_tick")):
            record = self.YIELDS[name]["candidates"][candidate]
            self.assertEqual((record["interleaves"], record["timer_fires"]), (True, False), (name, candidate))
            self.assertIn("timer", record["excluded"])
            self.assertNotEqual(self.YIELDS[name]["chosen"], candidate)

    def test_timer_verdict(self):
        verdict = scoreboard.timer_verdict
        problem, lone = verdict({"yields": "88164", "loop_seconds": "0.200002", "timer_seconds": "0.007570"})
        self.assertIsNone(problem)
        self.assertAlmostEqual(lone, 0.200002 / 88164)
        # Zune's defer idiom: two million yields, and the timer still waiting.
        problem, lone = verdict({"yields": "2133330", "loop_seconds": "0.200000", "timer_seconds": "none"})
        self.assertIn("did not fire during 2,133,330 yields", problem)
        self.assertAlmostEqual(lone, 0.2 / 2133330)
        self.assertIn("only after the loop", verdict({"yields": "9", "loop_seconds": "0.2", "timer_seconds": "0.31"})[0])
        self.assertEqual(verdict({"done": "3"}), ("the timer probe printed no result", None))
        self.assertEqual(verdict({"yields": "1", "loop_seconds": "0.2", "timer_seconds": "0.005"})[0],
                         "the timer probe did not yield")
        self.assertEqual(verdict({"yields": "9", "loop_seconds": "0.2", "timer_seconds": "soon"})[0],
                         "the timer probe printed no result")

    def tasks_group(self, answers: dict):
        """Run group_tasks with the runtimes stubbed: answers[(runtime id,
        first argument)] is what the tasks program prints. Returns (rows by
        id, the chosen yields, the launches made)."""
        runtimes = [runtime("fino-candidate", "fino"), runtime("lune"), runtime("zune"), runtime("seal")]
        ctx = scoreboard.Context(scoreboard.Settings.smoke(), runtimes, {}, Path("/nonexistent"), Path("/nonexistent"),
                                 Path("/nonexistent"), True)
        launches = []

        def run(who, script, args, timeout, stage):
            launches.append((who.id, *args))
            answer = answers.get((who.id, args[0]), "missing")
            if answer == "timeout":
                return scoreboard.Outcome("timeout", "no result within 30 s")
            if answer == "missing":
                return scoreboard.Outcome("failed", "exit 1")
            return scoreboard.Outcome("ok", values=answer)

        with mock.patch.object(scoreboard, "run_program", run), \
                mock.patch.object(scoreboard, "find_program",
                                  lambda who, stage, program: None if who.id == "seal" else Path("tasks")), \
                mock.patch.object(scoreboard, "measure_program") as measure, \
                mock.patch.object(scoreboard, "log"):
            scoreboard.group_tasks(ctx)
        self.assertEqual(measure.call_count, 2)
        return {row.id: row for row in ctx.rows}, ctx.task_yields, launches

    # What a tasks program prints for a yield that passes both probes.
    PASSES = {(who, probe): values for who in ("fino-candidate", "lune", "zune") for probe, values in (
        (3, {"done": "3", "order": "a1,a2,a3,b1,b2,b3,c1,c2,c3"}),
        ("timer", {"yields": "88164", "loop_seconds": "0.200002", "timer_seconds": "0.007570"}))}

    def test_the_scoreboard_runs_both_probes_for_the_chosen_yield(self):
        rows, chosen, launches = self.tasks_group(self.PASSES)
        self.assertEqual(launches, [("fino-candidate", 3, "wait"), ("fino-candidate", "timer", "wait"),
                                    ("lune", 3, "wait"), ("lune", "timer", "wait"),
                                    ("zune", 3, self.YIELDS["zune"]["chosen"]),
                                    ("zune", "timer", self.YIELDS["zune"]["chosen"])])
        for row in rows.values():
            self.assertEqual(row.cells, {})
            self.assertEqual(row.notes, {})
        self.assertTrue(chosen["fino-candidate"]["zero_delay"])
        self.assertEqual(chosen["fino-candidate"]["code"], "scope.wait()")

    def test_a_chosen_yield_that_starves_the_timer_fails_the_rows(self):
        starved = {"yields": "2133330", "loop_seconds": "0.200000", "timer_seconds": "none"}
        rows, _, _ = self.tasks_group({**self.PASSES, ("zune", "timer"): starved})
        for row in rows.values():
            self.assertEqual(set(row.cells), {"zune"})
            self.assertEqual(row.cells["zune"]["status"], "failed")
            self.assertIn("does not qualify: a 5 ms timer did not fire during 2,133,330 yields",
                          row.cells["zune"]["reason"])

    def test_a_chosen_yield_that_does_not_interleave_fails_the_rows(self):
        straight = {"done": "3", "order": "a1,b1,c1,a2,b2,c2,a3,b3,c3"}
        rows, _, launches = self.tasks_group({**self.PASSES, ("fino-candidate", 3): straight, ("lune", 3): "timeout"})
        self.assertNotIn(("fino-candidate", "timer", "wait"), launches)
        for row in rows.values():
            self.assertEqual(set(row.cells), {"fino-candidate", "lune"})
            self.assertIn("three tasks run in the order a1,b1,c1", row.cells["fino-candidate"]["reason"])
            self.assertIn("the yield does not resume", row.cells["lune"]["reason"])

    def test_a_yield_that_waits_is_annotated_from_the_probe(self):
        slow = {"yields": "185", "loop_seconds": "0.200108", "timer_seconds": "0.005146"}
        rows, chosen, _ = self.tasks_group({**self.PASSES, ("lune", "timer"): slow})
        for row in rows.values():
            self.assertEqual(row.notes, {"lune": "not zero-delay: a lone task.wait() takes 1.1 ms"})
            self.assertEqual(row.cells, {})
        self.assertFalse(chosen["lune"]["zero_delay"])
        self.assertEqual(scoreboard.duration(0.2 / 1831), "109 µs")
        self.assertEqual(scoreboard.duration(0.2 / 88164), "2.3 µs")

    def test_every_program_implements_every_candidate(self):
        files = {"fino": "fino.luau", "lune": "lune.luau", "lute": "lute.luau", "zune": "zune.luau", "bun": "js.mjs",
                 "node": "js.mjs"}
        for name, file in files.items():
            source = (scoreboard.PROGRAMS / "tasks" / file).read_text()
            for candidate in self.YIELDS[name]["candidates"]:
                self.assertRegex(source, rf"(?m)^\s+{candidate}(: | = )", (name, candidate))
            # Both probes: the trace of a few tasks and the timer.
            self.assertRegex(source, r'mode === "timer"|mode == "timer"', name)
            self.assertIn("timer_seconds=", source, name)
            self.assertIn("order=", source, name)

    def test_the_fino_program_yields_the_documented_way(self):
        self.assertEqual(self.YIELDS["fino"]["candidates"][self.YIELDS["fino"]["chosen"]]["code"], "scope.wait()")
        for record in self.YIELDS["fino"]["candidates"].values():
            self.assertTrue(yield_candidates.qualifies(record), record["code"])
        source = (scoreboard.PROGRAMS / "tasks" / "fino.luau").read_text()
        self.assertIn("wait = scope.wait,", source)
        self.assertNotIn("coroutine.yield", source)

    def test_task_yield(self):
        choice = scoreboard.task_yield(self.YIELDS, runtime("fino-candidate", "fino"))
        self.assertEqual(choice, {"name": "wait", "code": "scope.wait()"})
        self.assertEqual(scoreboard.task_yield(self.YIELDS, runtime("lune")), {"name": "wait", "code": "task.wait()"})
        self.assertIsNone(scoreboard.task_yield(self.YIELDS, runtime("seal")))

    def test_fastest(self):
        fastest = yield_candidates.fastest
        self.assertEqual(fastest({"wait": (0.036, 4.7), "defer": (0.023, 2.4)}), "defer")
        # Within 5% at 16,000 tasks: the time at 1,000,000 decides.
        self.assertEqual(fastest({"defer": (0.0232, 2.42), "deferSelf": (0.0242, 2.16), "wait": (0.036, 4.7)}), "deferSelf")
        self.assertEqual(fastest({"a": (0.100, None), "b": (0.104, 3.0)}), "b")  # a did not finish a million
        self.assertEqual(fastest({"a": (0.100, None), "b": (0.102, None)}), "a")
        # Level at both sizes: the first listed wins, whichever is a hair ahead.
        self.assertEqual(fastest({"wait": (0.0223, 1.68), "wait0": (0.0223, 1.69), "delay0": (0.0217, 1.67)}), "wait")
        self.assertEqual(fastest({"delay0": (0.0217, 1.67), "wait": (0.0223, 1.68)}), "delay0")
        self.assertEqual(fastest({"wait": (0.0223, 1.80), "delay0": (0.0217, 1.67)}), "delay0")  # 8% at a million

    def test_too_few_launches_separate_nobody(self):
        standing, fastest = yield_candidates.standing, yield_candidates.fastest
        self.assertEqual(standing(0.25, 15), 0.25)
        self.assertEqual(standing(20.07, 1), math.inf)
        self.assertIsNone(standing(None, 0))
        # One launch each at the large size, 11% apart: level, so the first listed wins.
        times = {"wait": (standing(0.0872, 15), standing(20.07, 1)), "wait0": (standing(0.0882, 15), standing(18.04, 1))}
        self.assertEqual(fastest(times), "wait")
        # A candidate that did not finish the large size is still behind one that did.
        times = {"wait": (standing(0.0872, 15), standing(None, 0)), "wait0": (standing(0.0882, 15), standing(18.04, 1))}
        self.assertEqual(fastest(times), "wait0")
        entry = {"chosen": "wait", "candidates": {
            name: {"code": name, "interleaves": True, "timer_fires": True, "lone_yield_seconds": 1e-6,
                   "best_seconds": {"2000": small, "16000": large}, "launches": {"2000": 15, "16000": 1}}
            for name, small, large in (("wait", 0.0872, 20.07), ("wait0", 0.0882, 18.04))}}
        self.assertEqual(yield_candidates.recorded_winner(entry), "wait")
        self.assertEqual(yield_candidates.recorded_beaten(entry), [])
        self.assertEqual(fastest({"a": (None, None), "b": (0.5, None)}), "b")
        self.assertIsNone(fastest({"a": (None, None)}))
        self.assertIsNone(fastest({}))

    def test_a_choice_is_wrong_only_on_enough_launches(self):
        beaten = yield_candidates.beaten
        self.assertTrue(beaten({"low": 0.036, "n": 7}, {"low": 0.021, "n": 7}))
        self.assertFalse(beaten({"low": 0.0208, "n": 7}, {"low": 0.0200, "n": 7}))  # within 5%
        # One 55 s launch each on a shared machine: 9% apart is not evidence.
        self.assertFalse(beaten({"low": 57.14, "n": 1}, {"low": 52.29, "n": 1}))
        self.assertFalse(beaten({"low": None, "n": 0}, {"low": None, "n": 0}))  # neither finished


class SafeIntegerTest(unittest.TestCase):
    def test_only_integers_no_double_holds_are_cut(self):
        text = (b'{"id": 505874924095815681, "id_str": "505874924095815681", "safe": 9007199254740991,'
                b' "next": 9007199254740992, "negative": -505874924095815681, "real": 505874924095815681.5,'
                b' "power": 5e30, "list": [1,12345678901234567890,3], "quoted \\" 99999999999999999999": 1}')
        cut, count = scoreboard.shorten_integers(text)
        self.assertEqual(count, 4)
        self.assertEqual(json.loads(cut), {
            "id": 505874924095815, "id_str": "505874924095815681", "safe": 9007199254740991, "next": 900719925474099,
            "negative": -505874924095815, "real": 505874924095815681.5, "power": 5e30,
            "list": [1, 123456789012345, 3], 'quoted " 99999999999999999999': 1})
        # Everything that is not one of the four literals is the same bytes.
        self.assertEqual(cut, text.replace(b"505874924095815681,", b"505874924095815,", 1)
                         .replace(b"9007199254740992", b"900719925474099")
                         .replace(b"-505874924095815681,", b"-505874924095815,")
                         .replace(b"12345678901234567890", b"123456789012345"))

    def test_a_document_without_large_integers_is_unchanged(self):
        text = b'{"a": [1.5, -2, 9007199254740991, "18446744073709551616"], "b": null}'
        self.assertEqual(scoreboard.shorten_integers(text), (text, 0))
        # Cutting twice changes nothing more: 15 digits are always safe.
        once, _ = scoreboard.shorten_integers(b"[18446744073709551616]")
        self.assertEqual(scoreboard.shorten_integers(once), (b"[184467440737095]", 0))

    def test_the_manifest_pins_the_measured_copy_and_excuses_no_fino_json_failure(self):
        manifest = json.loads(scoreboard.MANIFEST.read_text())
        pinned = manifest["data"]["twitter.json"]["safe_integers"]
        self.assertEqual(pinned["cut"], 197)
        self.assertRegex(pinned["sha256"], r"^[0-9a-f]{64}$")
        self.assertNotEqual(pinned["sha256"], manifest["data"]["twitter.json"]["sha256"])
        self.assertEqual([entry for entry in manifest["expected_failures"] if entry["row"].startswith("json")], [])
        self.assertEqual([(entry["row"], entry["status"]) for entry in manifest["expected_failures"]
                          if entry["runtime"] == scoreboard.BASELINE], [("tasks-1000000", "timeout")])


class KnownMainTest(unittest.TestCase):
    """The nightly job's verdict: known_main.py against a results.json."""

    KNOWN = [{"row": "tasks-1000000", "status": "timeout", "match": "no result within", "removed_by": "#1"}]
    TIMEOUT = {"row": "tasks-1000000", "runtime": "fino-main", "status": "timeout",
               "problem": "timeout: no result within 120 s"}

    def results(self, *cells: dict, others: tuple[str, ...] = (), baseline: bool = False, rows=None) -> dict:
        texts = [f"{cell['row']} / {cell['runtime']}: {cell['problem']}" for cell in cells]
        return {"runtimes": [{"id": "fino-main", "baseline": baseline}, {"id": "lune"}],
                "rows": rows if rows is not None else [{"id": "tasks-1000000", "cells": {"fino-main": {}, "lune": {}}},
                                                       {"id": "tasks-16000", "cells": {"fino-main": {}, "lune": {}}}],
                "problem_cells": list(cells), "unexpected_failures": texts + list(others)}

    def test_the_committed_list_is_valid_and_is_one_entry(self):
        document = json.loads(known_main.KNOWN.read_text())
        self.assertEqual(known_main.known_problems(document), [])
        self.assertEqual([(entry["row"], entry["status"]) for entry in document["known"]],
                         [("tasks-1000000", "timeout")])

    def test_only_listed_failures_pass(self):
        report, wrong = known_main.judge(self.results(self.TIMEOUT), self.KNOWN, "main", 1)
        self.assertEqual(wrong, [])
        self.assertEqual([(entry["row"], entry["tonight"], entry["fine"]) for entry in report],
                         [("tasks-1000000", "fails as listed", True)])
        self.assertIn("**Passed.**", known_main.summary(report, wrong, "main"))
        self.assertIn("| `tasks-1000000` | timeout: “no result within” | #1 | fails as listed |",
                      known_main.summary(report, wrong, "main"))

    def test_a_new_failure_fails_in_any_column(self):
        for cell in ({"row": "tasks-16000", "runtime": "fino-main", "status": "failed", "problem": "failed: exit 1"},
                     {"row": "tasks-16000", "runtime": "lune", "status": "timeout", "problem": "timeout: 120 s"}):
            _, wrong = known_main.judge(self.results(self.TIMEOUT, cell), self.KNOWN, "main", 1)
            self.assertEqual(wrong, [f"new: tasks-16000 / {cell['runtime']}: {cell['problem']}"])
        # The same row failing for a rival is not main's known failure.
        rival = {**self.TIMEOUT, "runtime": "lune"}
        _, wrong = known_main.judge(self.results(self.TIMEOUT, rival), self.KNOWN, "main", 1)
        self.assertEqual(wrong, ["new: tasks-1000000 / lune: timeout: no result within 120 s"])
        # A rival failing main's listed row does not stand in for main failing it.
        _, wrong = known_main.judge(self.results(rival), self.KNOWN, "main", 1)
        self.assertEqual(wrong, ["tasks-1000000: no longer fails: remove this entry from known-main.json",
                                 "new: tasks-1000000 / lune: timeout: no result within 120 s"])
        _, wrong = known_main.judge(self.results(self.TIMEOUT, others=("group vm stopped early: KeyError",)),
                                    self.KNOWN, "main", 1)
        self.assertEqual(wrong, ["new: group vm stopped early: KeyError"])

    def test_a_listed_failure_that_is_gone_fails_so_the_list_shrinks(self):
        report, wrong = known_main.judge(self.results(), self.KNOWN, "main", 0)
        self.assertEqual(wrong, ["tasks-1000000: no longer fails: remove this entry from known-main.json"])
        self.assertFalse(report[0]["fine"])
        self.assertIn("**Failed.**", known_main.summary(report, wrong, "main"))
        self.assertEqual(known_main.judge(self.results(), [], "main", 0), ([], []))

    def test_a_listed_failure_that_fails_another_way_fails(self):
        crash = {**self.TIMEOUT, "status": "failed", "problem": "failed: exit 139"}
        _, wrong = known_main.judge(self.results(crash), self.KNOWN, "main", 1)
        self.assertEqual(wrong, ["tasks-1000000: fails another way: failed: exit 139"])
        other = {**self.TIMEOUT, "problem": "timeout: the server did not start"}
        self.assertEqual(len(known_main.judge(self.results(other), self.KNOWN, "main", 1)[1]), 1)

    def test_a_run_that_cannot_show_the_list_fails(self):
        _, wrong = known_main.judge(self.results(rows=[]), self.KNOWN, "main", 0)
        self.assertEqual(wrong, ["tasks-1000000: the row was not measured"])
        self.assertEqual(known_main.judge(self.results(self.TIMEOUT), self.KNOWN, "nightly", 1)[1],
                         ["the run has no Fino column labelled nightly"])
        self.assertIn("--baseline", known_main.judge(self.results(baseline=True), [], "main", 0)[1][0])
        self.assertIn("exited 2", known_main.judge(self.results(), [], "main", 2)[1][0])
        self.assertIn("exited 0, but", known_main.judge(self.results(self.TIMEOUT), self.KNOWN, "main", 0)[1][0])
        self.assertIn("exited 1, but", known_main.judge(self.results(), [], "main", 1)[1][0])

    def test_the_list_must_name_what_removes_each_entry(self):
        problems = known_main.known_problems
        self.assertEqual(problems({"known": self.KNOWN}), [])
        self.assertEqual(problems({"known": []}), [])
        self.assertTrue(problems([]))
        self.assertTrue(problems({"known": [{**self.KNOWN[0], "removed_by": " "}]}))
        self.assertTrue(problems({"known": [{key: value for key, value in self.KNOWN[0].items() if key != "removed_by"}]}))
        self.assertTrue(problems({"known": [{**self.KNOWN[0], "runtime": "lune"}]}))
        self.assertTrue(problems({"known": [{**self.KNOWN[0], "status": "unranked"}]}))
        self.assertTrue(problems({"known": self.KNOWN * 2}))

    def run_script(self, results: dict | None, status: int) -> tuple[int, str]:
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "results.json"
            if results is not None:
                path.write_text(json.dumps(results))
            printed = io.StringIO()
            with contextlib.redirect_stdout(printed), contextlib.redirect_stderr(io.StringIO()):
                code = known_main.main([str(path), "--fino", "main", "--exit-status", str(status)])
            return code, printed.getvalue()

    def test_the_command_exits_with_the_verdict_and_prints_the_list(self):
        code, printed = self.run_script(self.results(self.TIMEOUT), 1)
        self.assertEqual(code, 0)
        self.assertIn("Known failures of main (1):", printed)
        self.assertIn("| `tasks-1000000` |", printed)
        code, printed = self.run_script(self.results(), 0)
        self.assertEqual(code, 1)
        self.assertIn("no longer fails", printed)
        code, printed = self.run_script(None, 1)  # the scoreboard left nothing behind
        self.assertEqual(code, 1)
        self.assertIn("left no readable results.json", printed)
        self.assertIn("| `tasks-1000000` |", printed)

    def test_the_list_changes_nothing_about_a_scoreboard_run(self):
        """known-main.json is read by known_main.py alone."""
        for file in ("scoreboard.py", "page.py", "yield_candidates.py", "fetch.py"):
            source = (scoreboard.HERE / file).read_text()
            self.assertNotIn("known-main.json", source, file)
            self.assertNotIn("import known_main", source, file)


class SourceTest(unittest.TestCase):
    def test_every_global_name_a_function_reads_is_defined(self):
        """A function that names something its module does not define fails
        only when it runs, and most of the harness runs only with real runtimes."""
        def unknown(module, code):
            names = {instruction.argval for instruction in dis.get_instructions(code)
                     if instruction.opname in ("LOAD_GLOBAL", "LOAD_NAME")}
            missing = {name for name in names if not hasattr(module, name) and not hasattr(builtins, name)}
            for constant in code.co_consts:
                if isinstance(constant, type(code)):
                    missing |= unknown(module, constant)
            return missing

        for module in (scoreboard, page, yield_candidates, known_main, scoreboard.fetch):
            source = Path(module.__file__).read_text()
            self.assertEqual(unknown(module, compile(source, module.__file__, "exec")), set(), module.__name__)


class WordsTest(unittest.TestCase):
    def test_plural(self):
        self.assertEqual(scoreboard.plural(1, "launch"), "1 launch")
        self.assertEqual(scoreboard.plural(7, "launch"), "7 launches")
        self.assertEqual(scoreboard.plural(5, "pass"), "5 passes")
        self.assertEqual(scoreboard.plural(3, "run"), "3 runs")
        self.assertEqual(scoreboard.plural(1000, "run"), "1,000 runs")


if __name__ == "__main__":
    unittest.main()
