#!/usr/bin/env python3
"""Measure every yield a tasks program offers, to choose the one the scoreboard uses.

    python3 bench/scoreboard/yield_candidates.py --fino main=target/release/fino

The tasks rows give each runtime the fastest yield it offers that really goes
through its scheduler. This script is how that is decided, and how to dispute
it. For each runtime it runs every candidate listed in
programs/tasks/yields.json:

1. Three traced tasks must run their steps a1 a2 a3 b1 b2 b3 c1 c2 c3: each
   of a task's two yields let both other tasks run. A candidate that does
   not is out.
2. The remaining candidates are timed in turn at 16,000 and at 1,000,000
   tasks. A candidate is judged by its best time over the launches, which
   other load on the machine disturbs least; the median is printed with it.
3. The fastest is the one with the lowest best time at 16,000 tasks. Among
   candidates within 5% of it, the one with the lowest best time at
   1,000,000 tasks wins.

A candidate that yields.json lists under `excluded` is measured and printed
but cannot win; the entry says why. The script prints the table that
README.md records and exits 1 when a runtime's `chosen` entry is not the
winner, or within 5% of the winner at both sizes. A size at which either of
the two has fewer than three launches is not held against the choice: a
candidate that takes over five seconds is launched once, and one launch on a
shared machine does not separate 5%. `--counts` sets other sizes, for a
runtime that is slow at the default ones.
"""

from __future__ import annotations

import argparse
import json
import statistics
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import scoreboard  # noqa: E402
from scoreboard import find_program, interleaved, log, rotated, run_program  # noqa: E402

COUNTS = (16_000, 1_000_000)
TIE = 1.05  # a candidate within 5% of the fastest counts as equally fast
ENOUGH = 3  # launches a time needs before it can show that the choice is wrong


def seconds(value: float | None) -> str:
    if value is None:
        return ""
    return f"{value * 1000:.1f} ms" if value < 1 else f"{value:.2f} s"


def trace(runtime, script, name: str, stage: Path) -> str | None:
    """Run three traced tasks. Returns None when each yield let the others run."""
    outcome = run_program(runtime, script, [3, name], 10, stage)
    if outcome.status == "timeout":
        return "never resumes"
    if outcome.status != "ok" or outcome.values.get("done") != "3":
        return "no result"
    order = outcome.values.get("order", "").split(",")
    return None if interleaved(order, 3) else f"does not interleave ({outcome.values.get('order')})"


def time_candidates(runtime, script, names: list[str], count: int, runs: int, timeout: float, stage: Path) -> dict:
    """Time the candidates in turn, `runs` launches each; a candidate that
    fails, or whose first launch takes over five seconds, is not run again."""
    samples: dict[str, list[float]] = {name: [] for name in names}
    stopped: dict[str, str] = {}
    for run in range(runs):
        for name in rotated(names, run):
            if name in stopped:
                continue
            outcome = run_program(runtime, script, [count, name], timeout, stage)
            if outcome.status != "ok" or outcome.values.get("done") != str(count):
                stopped[name] = "timeout" if outcome.status == "timeout" else "fails"
                samples[name] = []
                continue
            samples[name].append(float(outcome.values["seconds"]))
            if samples[name][0] > 5:
                stopped[name] = ""
    return {name: {"median": statistics.median(values) if values else None, "n": len(values),
                   "low": min(values, default=None), "high": max(values, default=None),
                   "problem": stopped.get(name, "")} for name, values in samples.items()}


def beaten(chosen: dict, winner: dict) -> bool:
    """True when these two results at one size show that the winner is faster
    than the chosen candidate: both have enough launches, and the chosen
    one's best time is outside the tie margin."""
    if winner["n"] < ENOUGH or chosen["n"] < ENOUGH:
        return False
    return chosen["low"] > winner["low"] * TIE


def fastest(times: dict[str, tuple[float | None, float | None]]) -> str | None:
    """The winner among `{name: (best at the small size, best at the large
    size)}`: the lowest time at the small size, and among those within the tie
    margin of it the lowest at the large size. A candidate without a time at
    the small size cannot win; one without a time at the large size loses to
    one that has it."""
    timed = {name: pair for name, pair in times.items() if pair[0] is not None}
    if not timed:
        return None
    lowest = min(pair[0] for pair in timed.values())
    tied = [name for name, pair in timed.items() if pair[0] <= lowest * TIE]
    return min(tied, key=lambda name: (timed[name][1] is None, timed[name][1] or 0.0, timed[name][0]))


def cell(result: dict) -> str:
    if result["median"] is None:
        return result["problem"] or "not run"
    if result["n"] == 1:
        return f"{seconds(result['median'])} (1 run)"
    return f"{seconds(result['low'])} ({seconds(result['median'])})"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--fino", action="append", default=[], metavar="LABEL=PATH")
    parser.add_argument("--cache", type=Path, default=HERE / ".cache")
    parser.add_argument("--runtimes", metavar="IDS", help="comma-separated pinned runtimes (default: all)")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--counts", default=",".join(str(count) for count in COUNTS), metavar="SMALL,LARGE",
                        help="the two numbers of tasks (default: %(default)s)")
    parser.add_argument("--runs", type=int, default=7, help="launches per candidate at the small size")
    parser.add_argument("--large-runs", type=int, default=3, help="launches per candidate at the large size")
    parser.add_argument("--timeout", type=float, default=120.0)
    args = parser.parse_args(argv)
    args.fino = [tuple(item.split("=", 1)) for item in args.fino]
    small_count, large_count = (int(count) for count in args.counts.split(","))

    manifest = json.loads((HERE / "manifest.json").read_text())
    yields = json.loads((scoreboard.PROGRAMS / "tasks" / "yields.json").read_text())
    runtimes, described = scoreboard.resolve_runtimes(manifest, args, args.cache.resolve())
    wrong = []
    lines = [f"| Runtime | Yield | Code | Three traced tasks | {small_count:,} tasks: best (median) |"
             f" {large_count:,} tasks: best (median) |", "| --- | --- | --- | --- | --- | --- |"]
    with tempfile.TemporaryDirectory(prefix="yield-candidates-") as scratch:
        stage = scoreboard.stage_programs(Path(scratch), described)
        for runtime in runtimes:
            script = find_program(runtime, stage, "tasks")
            entry = yields.get("fino" if runtime.role == "fino" else runtime.id)
            if script is None or entry is None:
                continue
            names = list(entry["candidates"])
            excluded = entry.get("excluded", {})
            log(f"{runtime.id}: {', '.join(names)}")
            problems = {name: trace(runtime, script, name, stage) for name in names}
            sound = [name for name in names if problems[name] is None]
            small = time_candidates(runtime, script, sound, small_count, args.runs, args.timeout, stage)
            large = time_candidates(runtime, script, sound, large_count, args.large_runs, args.timeout, stage)
            winner = fastest({name: (small[name]["low"], large[name]["low"]) for name in sound if name not in excluded})
            title = f"Fino ({runtime.version})" if runtime.role == "fino" else runtime.name
            for name in names:
                mark = " **(chosen)**" if name == entry["chosen"] else ""
                code = entry["candidates"][name]
                if problems[name] is not None:
                    lines.append(f"| {title} | `{name}`{mark} | `{code}` | {problems[name]} | | |")
                    continue
                traced = f"interleave; excluded ({excluded[name]})" if name in excluded else "interleave"
                lines.append(f"| {title} | `{name}`{mark} | `{code}` | {traced} | {cell(small[name])} |"
                             f" {cell(large[name])} |")
            chosen = entry["chosen"]
            if winner is None or chosen not in sound or chosen in excluded or small[chosen]["low"] is None:
                wrong.append(f"{runtime.id}: `{chosen}` is chosen, but it is not a candidate that can win")
            elif chosen != winner and (beaten(small[chosen], small[winner]) or beaten(large[chosen], large[winner])):
                wrong.append(f"{runtime.id}: `{chosen}` is chosen, but `{winner}` is faster")
    print("\n".join(lines))
    for line in wrong:
        log(line)
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
