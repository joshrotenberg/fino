#!/usr/bin/env python3
"""Measure every yield a tasks program offers, to choose the one the scoreboard uses.

    python3 bench/scoreboard/yield_candidates.py --fino main=target/release/fino

The tasks rows give each runtime the fastest yield that lets other tasks and
due timers run. This script is how that is decided, and how to dispute it.
For each runtime it takes every candidate listed in
programs/tasks/yields.json through the same steps:

1. Three traced tasks must run their steps a1 a2 a3 b1 b2 b3 c1 c2 c3: each
   of a task's two yields let both other tasks run.
2. One task sets a 5 ms timer and then only yields for 0.2 s. The timer must
   fire during that loop. A yield that keeps the timer waiting until the
   yields stop does not go through the whole scheduler.
3. A candidate that fails either probe does not qualify. It is still timed
   where it runs, and printed with the reason.
4. The candidates are timed in turn at 16,000 and at 1,000,000 tasks. A
   candidate is judged by its best time over the launches, which other load
   on the machine disturbs least; the median is printed with it.
5. Among the qualifying candidates, those within 5% of the lowest best time
   at 16,000 tasks are level there. Of these the one with the lowest best
   time at 1,000,000 tasks is the fastest, and the ones within 5% of it at
   that size are level with it. The first of the level candidates in the
   order yields.json lists them is the winner; the list starts with the
   yield the runtime documents for the purpose.

A size at which the candidates have fewer than three launches separates
nobody: one launch on a shared machine does not show 5%. At such a size the
candidates that finished are level, and ahead of those that did not.

The script prints the table that README.md records and exits 1 when a
runtime's `chosen` entry does not qualify, or is more than 5% behind the
winner at a size where both have three launches. `--counts` sets other
sizes, for a runtime that is slow at the default ones. `--record` writes what was measured into yields.json, with
the winner as `chosen`.
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import scoreboard  # noqa: E402
from scoreboard import duration, find_program, log, rotated, run_program, timer_probe, trace_probe  # noqa: E402

COUNTS = (16_000, 1_000_000)
TIE = 1.05  # a candidate within 5% of the fastest counts as equally fast
ENOUGH = 3  # launches a time needs before it can show that the choice is wrong
YIELDS = scoreboard.PROGRAMS / "tasks" / "yields.json"


def seconds(value: float | None) -> str:
    if value is None:
        return ""
    return f"{value * 1000:.1f} ms" if value < 1 else f"{value:.2f} s"


def time_candidates(runtime, script, names: list[str], count: int, runs: int, timeout: float, stage: Path) -> dict:
    """Time the candidates in turn, `runs` launches each. A candidate that
    fails or times out is not run again and has no time."""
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


def standing(low: float | None, launches: int) -> float | None:
    """The time a candidate enters the choice with at one size: its best
    time; nothing when it did not finish; and the same for every candidate
    that finished when there are too few launches to tell them apart."""
    if low is None or launches == 0:
        return None
    return low if launches >= ENOUGH else math.inf


def fastest(times: dict[str, tuple[float | None, float | None]]) -> str | None:
    """The winner among `{name: (best at the small size, best at the large
    size)}`. The candidates within the tie margin of the lowest time at the
    small size are level there; of these the one with the lowest time at the
    large size is the fastest, and those within the margin of it at that size
    are level with it. The first of them in the order given wins. A candidate
    without a time at the small size cannot win; one without a time at the
    large size loses to one that has it."""
    timed = {name: pair for name, pair in times.items() if pair[0] is not None}
    if not timed:
        return None
    lowest = min(pair[0] for pair in timed.values())
    tied = [name for name, pair in timed.items() if pair[0] <= lowest * TIE]
    large = min((timed[name][1] for name in tied if timed[name][1] is not None), default=None)
    level = [name for name in tied
             if large is None or (timed[name][1] is not None and timed[name][1] <= large * TIE)]
    return level[0]


def qualifies(candidate: dict) -> bool:
    """A candidate record of yields.json qualifies when both probes passed."""
    return candidate.get("interleaves") is True and candidate.get("timer_fires") is True


def recorded_winner(entry: dict) -> str | None:
    """The winner by the rule, from the times recorded in a yields.json entry.
    The sizes are the ones any candidate has a time for: the small one, and
    the large one unless no candidate finished it."""
    counts = sorted({count for candidate in entry["candidates"].values() for count in candidate.get("best_seconds", {})},
                    key=int)
    if not 1 <= len(counts) <= 2:
        return None
    counts += [None] * (2 - len(counts))
    return fastest({name: tuple(standing(candidate["best_seconds"].get(count), candidate["launches"].get(count, 0))
                                for count in counts)
                    for name, candidate in entry["candidates"].items() if qualifies(candidate)})


def recorded_beaten(entry: dict) -> list[str]:
    """Why the `chosen` yield of a yields.json entry is not the one its own
    records call for: it fails a probe, or the recorded winner is more than
    the tie margin ahead at a size where both have enough launches."""
    chosen = entry["candidates"][entry["chosen"]]
    if not qualifies(chosen):
        return [f"`{entry['chosen']}` does not pass both probes"]
    winner = recorded_winner(entry)
    if winner is None:
        return ["no candidate that passes both probes has a time"]
    ahead = entry["candidates"][winner]
    return [f"`{winner}` is faster at {int(count):,} tasks" for count in ahead["best_seconds"]
            if beaten({"low": chosen["best_seconds"].get(count, float("inf")), "n": chosen["launches"].get(count, ENOUGH)},
                      {"low": ahead["best_seconds"][count], "n": ahead["launches"][count]})]


def cell(result: dict | None) -> str:
    if result is None:
        return ""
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
    parser.add_argument("--record", action="store_true",
                        help="write the probes, the best times and the winner as `chosen` into yields.json"
                             " (for Fino: those of the first --fino)")
    args = parser.parse_args(argv)
    args.fino = [tuple(item.split("=", 1)) for item in args.fino]
    small_count, large_count = (int(count) for count in args.counts.split(","))

    manifest = json.loads(scoreboard.MANIFEST.read_text())
    yields = json.loads(YIELDS.read_text())
    runtimes, described = scoreboard.resolve_runtimes(manifest, args, args.cache.resolve())
    wrong = []
    recorded = set()
    lines = [f"| Runtime | Yield | Other tasks run | Due timer runs | A lone yield takes | {small_count:,} tasks: best (median) |"
             f" {large_count:,} tasks: best (median) | Verdict |", "| --- | --- | --- | --- | --- | --- | --- | --- |"]
    with tempfile.TemporaryDirectory(prefix="yield-candidates-") as scratch:
        stage = scoreboard.stage_programs(Path(scratch), described)
        for runtime in runtimes:
            script = find_program(runtime, stage, "tasks")
            key = "fino" if runtime.role == "fino" else runtime.id
            entry = yields.get(key)
            if script is None or entry is None:
                continue
            names = list(entry["candidates"])
            log(f"{runtime.id}: {', '.join(names)}")
            probes = {}
            for name in names:
                trace_problem = trace_probe(runtime, script, name, stage)
                timer_problem, lone = (None, None) if trace_problem else timer_probe(runtime, script, name, stage)
                probes[name] = {"trace": trace_problem, "timer": timer_problem, "lone": lone}
            runnable = [name for name in names if probes[name]["trace"] is None]
            sound = [name for name in runnable if probes[name]["timer"] is None]
            small = time_candidates(runtime, script, runnable, small_count, args.runs, args.timeout, stage)
            large = time_candidates(runtime, script, runnable, large_count, args.large_runs, args.timeout, stage)
            winner = fastest({name: (standing(small[name]["low"], small[name]["n"]),
                                     standing(large[name]["low"], large[name]["n"])) for name in sound})
            if args.record and key not in recorded and winner is not None:
                entry["chosen"] = winner  # nobody picks by hand: the record and the choice are one measurement
            chosen = entry["chosen"]
            title = f"Fino ({runtime.version})" if runtime.role == "fino" else runtime.name
            for name in names:
                probe = probes[name]
                excluded = probe["trace"] or probe["timer"]
                verdict = "**chosen**" if name == chosen else "qualifies"
                if excluded:
                    verdict = f"excluded: {excluded}" + (", but **chosen**" if name == chosen else "")
                lines.append(
                    f"| {title} | `{entry['candidates'][name]['code']}` | {'no' if probe['trace'] else 'yes'} |"
                    f" {'' if probe['trace'] else 'no' if probe['timer'] else 'yes'} |"
                    f" {duration(probe['lone']) if probe['lone'] else ''} | {cell(small.get(name))} |"
                    f" {cell(large.get(name))} | {verdict} |")
                if args.record and key not in recorded:
                    record = {"code": entry["candidates"][name]["code"], "interleaves": probe["trace"] is None}
                    if probe["trace"] is None:
                        record["timer_fires"] = probe["timer"] is None
                        record["lone_yield_seconds"] = probe["lone"]
                        sizes = [(str(small_count), small[name]), (str(large_count), large[name])]
                        record["best_seconds"] = {count: result["low"] for count, result in sizes if result["n"]}
                        record["launches"] = {count: result["n"] for count, result in sizes if result["n"]}
                    if excluded:
                        record["excluded"] = excluded
                    entry["candidates"][name] = record
            recorded.add(key)
            if winner is None or chosen not in sound or small[chosen]["low"] is None:
                wrong.append(f"{runtime.id}: `{chosen}` is chosen, but it does not qualify")
            elif chosen != winner and (beaten(small[chosen], small[winner]) or beaten(large[chosen], large[winner])):
                wrong.append(f"{runtime.id}: `{chosen}` is chosen, but `{winner}` is faster")
    print("\n".join(lines))
    if args.record:
        YIELDS.write_text(json.dumps(yields, indent=2) + "\n")
        log(f"recorded in {YIELDS}")
    for line in wrong:
        log(line)
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
