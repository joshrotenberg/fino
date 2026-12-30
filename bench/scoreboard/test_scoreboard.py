"""Self-tests for the scoreboard's ranking, expected failures and suite summary.

    cd bench/scoreboard && python3 -m unittest
    python3 -m unittest discover -s bench/scoreboard      # from the repository root

They need no runtime and no network. test_fetch.py covers the downloads.
"""

from __future__ import annotations

import json
import math
import re
import unittest
from pathlib import Path
from unittest import mock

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
        self.assertEqual(fino, ["json-twitter-*", "tasks-1000000"])  # the baseline's two, and no suite program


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

    def test_every_chosen_yield_is_a_candidate_that_may_win(self):
        entries = {name: entry for name, entry in self.YIELDS.items() if name != "about"}
        self.assertEqual(set(entries), {"fino", "lune", "lute", "zune", "bun", "node"})
        for name, entry in entries.items():
            self.assertIn(entry["chosen"], entry["candidates"], name)
            self.assertNotIn(entry["chosen"], entry.get("excluded", {}), name)
            self.assertLessEqual(set(entry.get("excluded", {})), set(entry["candidates"]), name)
            self.assertEqual("note" in entry, not entry.get("zero_delay", True), name)

    def test_every_program_implements_every_candidate(self):
        files = {"fino": "fino.luau", "lune": "lune.luau", "lute": "lute.luau", "zune": "zune.luau", "bun": "js.mjs",
                 "node": "js.mjs"}
        for name, file in files.items():
            source = (scoreboard.PROGRAMS / "tasks" / file).read_text()
            for candidate in self.YIELDS[name]["candidates"]:
                self.assertRegex(source, rf"(?m)^\s+{candidate}(: | = )", (name, candidate))

    def test_the_fino_program_yields_the_documented_way(self):
        self.assertEqual(self.YIELDS["fino"]["candidates"][self.YIELDS["fino"]["chosen"]], "scope.wait()")
        source = (scoreboard.PROGRAMS / "tasks" / "fino.luau").read_text()
        self.assertIn("wait = scope.wait,", source)
        self.assertNotIn("coroutine.yield", source)

    def test_task_yield(self):
        choice = scoreboard.task_yield(self.YIELDS, runtime("fino-candidate", "fino"))
        self.assertEqual((choice["name"], choice["code"], choice["zero_delay"]), ("wait", "scope.wait()", True))
        lune = scoreboard.task_yield(self.YIELDS, runtime("lune"))
        self.assertFalse(lune["zero_delay"])
        self.assertTrue(lune["note"])
        self.assertIsNone(scoreboard.task_yield(self.YIELDS, runtime("seal")))

    def test_fastest(self):
        fastest = yield_candidates.fastest
        self.assertEqual(fastest({"wait": (0.036, 4.7), "defer": (0.023, 2.4)}), "defer")
        # Within 5% at 16,000 tasks: the time at 1,000,000 decides.
        self.assertEqual(fastest({"defer": (0.0232, 2.42), "deferSelf": (0.0242, 2.16), "wait": (0.036, 4.7)}), "deferSelf")
        self.assertEqual(fastest({"a": (0.100, None), "b": (0.104, 3.0)}), "b")  # a did not finish a million
        self.assertEqual(fastest({"a": (0.100, None), "b": (0.102, None)}), "a")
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


class WordsTest(unittest.TestCase):
    def test_plural(self):
        self.assertEqual(scoreboard.plural(1, "launch"), "1 launch")
        self.assertEqual(scoreboard.plural(7, "launch"), "7 launches")
        self.assertEqual(scoreboard.plural(5, "pass"), "5 passes")
        self.assertEqual(scoreboard.plural(3, "run"), "3 runs")
        self.assertEqual(scoreboard.plural(1000, "run"), "1,000 runs")


if __name__ == "__main__":
    unittest.main()
