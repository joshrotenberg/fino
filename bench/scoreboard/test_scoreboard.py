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

import scoreboard
from scoreboard import Row, Runtime, rank, suite_summary


def runtime(runtime_id: str, role: str = "contender") -> Runtime:
    return Runtime(runtime_id, runtime_id, "1", role, "luau", Path("/nonexistent"), ["{bin}", "{script}"], [runtime_id])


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
        row.add("lune", 1000.0, totals={"socket_errors": 1, "responses": 99}, p50_seconds=0.1)
        row.add("lune", 3000.0, totals={"socket_errors": 3, "responses": 297}, p50_seconds=0.3)
        cell = row.finish(RUNTIMES, [])["cells"]["lune"]
        self.assertEqual((cell["socket_errors"], cell["responses"]), (4, 396))
        self.assertAlmostEqual(cell["socket_error_rate"], 0.01)
        self.assertAlmostEqual(cell["p50_seconds"], 0.2)
        self.assertEqual(scoreboard.socket_error_rate(0, 0), 0.0)


class SocketErrorTest(unittest.TestCase):
    def run_with(self, responses: int, **errors: int) -> dict:
        counts = {"connect_errors": 0, "read_errors": 0, "write_errors": 0, "timeouts": 0, **errors}
        return {"responses": responses, "duration_us": 2_000_000, **counts}

    def test_few_errors_are_counted_and_the_run_stands(self):
        self.assertEqual(scoreboard.socket_errors(self.run_with(100_000, connect_errors=140, timeouts=7)), (147, None))
        self.assertEqual(scoreboard.socket_errors(self.run_with(99, read_errors=1)), (1, None))  # exactly 1%
        self.assertEqual(scoreboard.socket_errors(self.run_with(100)), (0, None))

    def test_many_errors_fail_the_run(self):
        errors, problem = scoreboard.socket_errors(self.run_with(9_800, read_errors=150, timeouts=50))
        self.assertEqual(errors, 200)
        self.assertEqual(problem, "200 socket errors (150 read, 50 timeout) against 9,800 responses: 2.0% of the"
                                  " requests, above the 1% limit; the 4,900 req/s it reached is not ranked")
        row = Row("http-plaintext-1024", "http", "Plaintext", "req/s", "higher")
        row.add("lune", 50_000.0)  # an earlier clean run does not rescue the cell
        row.mark("lune", "failed", problem)
        row.add("zune", 10.0)
        result = row.finish(RUNTIMES, [])
        self.assertEqual(result["leaders"], ["zune"])
        self.assertTrue(scoreboard.is_unexpected(result["cells"]["lune"]))


class ExpectationTest(unittest.TestCase):
    ENTRIES = [
        {"row": "http-*", "runtime": "seal", "status": "failed", "match": r"\(exit 101\)", "reason": "seal exits"},
        {"row": "tasks-1000000", "runtime": "fino", "status": "timeout", "reason": "quadratic scheduler"},
    ]

    def judge(self, row_id: str, who: Runtime, cell: dict) -> dict:
        scoreboard.judge_expectation(cell, scoreboard.expectation_for(self.ENTRIES, row_id, who))
        return cell

    def test_matching_failure_is_known(self):
        cell = self.judge("http-json-64", runtime("seal"), {"status": "failed", "reason": "server exited (exit 101)"})
        self.assertEqual(cell["expected"], "seal exits")
        self.assertFalse(scoreboard.is_unexpected(cell))

    def test_a_different_failure_on_a_listed_cell_is_unexpected(self):
        cell = self.judge("http-json-64", runtime("seal"), {"status": "failed", "reason": "3 of 9 responses were wrong"})
        self.assertNotIn("expected", cell)
        self.assertEqual(cell["expected_differs"], "seal exits")
        self.assertTrue(scoreboard.is_unexpected(cell))
        timed_out = self.judge("http-json-64", runtime("seal"), {"status": "timeout", "reason": "(exit 101)"})
        self.assertTrue(scoreboard.is_unexpected(timed_out))

    def test_unlisted_timeout_is_unexpected(self):
        cell = self.judge("tasks-16000", runtime("fino-main", "fino"), {"status": "timeout", "reason": "no result"})
        self.assertTrue(scoreboard.is_unexpected(cell))

    def test_fino_entry_covers_every_fino_column(self):
        cell = self.judge("tasks-1000000", runtime("fino-candidate", "fino"), {"status": "timeout", "reason": "no result"})
        self.assertEqual(cell["expected"], "quadratic scheduler")
        other = self.judge("tasks-1000000", runtime("lune"), {"status": "timeout", "reason": "no result"})
        self.assertTrue(scoreboard.is_unexpected(other))

    def test_unexpected_pass_is_recorded(self):
        cell = self.judge("tasks-1000000", runtime("fino-main", "fino"), ok(3.0))
        self.assertEqual(cell["unexpected_pass"], "quadratic scheduler")
        self.assertFalse(scoreboard.is_unexpected(cell))

    def test_intermittent_entry_expects_the_failure_but_not_every_time(self):
        entries = [{"row": "http-*-1024", "runtime": "lune", "status": "failed", "match": "socket errors",
                    "intermittent": True, "reason": "resets connections"}]
        over = {"status": "failed", "reason": "565 socket errors (565 read) against 53,858 responses"}
        scoreboard.judge_expectation(over, scoreboard.expectation_for(entries, "http-json-1024", runtime("lune")))
        self.assertEqual(over["expected"], "resets connections")
        under = ok(28_000.0)
        scoreboard.judge_expectation(under, scoreboard.expectation_for(entries, "http-json-1024", runtime("lune")))
        self.assertNotIn("unexpected_pass", under)
        self.assertIsNone(scoreboard.expectation_for(entries, "http-json-64", runtime("lune")))

    def test_manifest_entries_are_well_formed(self):
        manifest = json.loads((scoreboard.HERE / "manifest.json").read_text())
        for entry in manifest["expected_failures"]:
            self.assertLessEqual({"row", "runtime", "reason"}, set(entry))
            self.assertLessEqual(set(entry), {"row", "runtime", "reason", "status", "match", "intermittent"})
            self.assertIn(entry.get("status", "failed"), ("failed", "timeout"))
            re.compile(entry.get("match", ""))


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

    def test_listed_program_is_left_out_for_everyone(self):
        listed = {"bench/tests/c.lua"}
        result = self.summary(self.samples((1.0, 1.0, 400.0)),
                              {"bench/tests/c.lua": {"lune": {"status": "failed", "reason": "no getfenv"}}}, listed)
        self.assertEqual(result["not_compared"], ["bench/tests/c.lua"])
        self.assertEqual(result["benchmarks_in_mean"], 2)
        self.assertEqual(result["cells"]["lune"]["status"], "ok")  # the listed failure does not cost the mean
        self.assertAlmostEqual(result["cells"]["fino-main"]["median"], 1.0)
        self.assertEqual(result["cells"]["lune"]["programs_failed"], 1)
        self.assertIn("bench/tests/c.lua", result["failed"]["lune"])
        # The set is the same whether or not anything failed on the listed program.
        clean = self.summary(self.samples((1.0, 1.0, 400.0)), None, listed)
        self.assertEqual(clean["benchmarks_in_mean"], 2)
        self.assertEqual(clean["cells"]["fino-main"]["median"], result["cells"]["fino-main"]["median"])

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


class WordsTest(unittest.TestCase):
    def test_plural(self):
        self.assertEqual(scoreboard.plural(1, "launch"), "1 launch")
        self.assertEqual(scoreboard.plural(7, "launch"), "7 launches")
        self.assertEqual(scoreboard.plural(5, "pass"), "5 passes")
        self.assertEqual(scoreboard.plural(3, "run"), "3 runs")
        self.assertEqual(scoreboard.plural(1000, "run"), "1,000 runs")


if __name__ == "__main__":
    unittest.main()
