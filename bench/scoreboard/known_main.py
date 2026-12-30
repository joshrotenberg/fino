#!/usr/bin/env python3
"""Decide whether a nightly scoreboard run of main shows anything new.

    python3 bench/scoreboard/known_main.py OUT/results.json --fino LABEL --exit-status N

The nightly job gives scoreboard.py the build of main as a column under
test, so the scoreboard exits 1 for as long as main fails any row. This
script makes that job's status mean something. It compares the problems of
the run with known-main.json and exits

  0  when every problem of the run is a failure of the main column that
     known-main.json lists, and every listed failure happened;
  1  when the run has any other problem (in any column), when a listed
     failure no longer happens (remove its entry), or when the scoreboard's
     own exit status was neither 0 nor 1;
  2  when known-main.json or the arguments are not usable.

It prints a Markdown summary with the list, for the job summary.

known-main.json is separate from manifest.json. It is read only here, after
the run: it changes no cell, no ranking and no exit status of scoreboard.py,
and it never applies to another --fino column.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
KNOWN = HERE / "known-main.json"
KEYS = {"row", "status", "match", "removed_by"}


def known_problems(document) -> list[str]:
    """What is wrong with the content of known-main.json."""
    if not isinstance(document, dict) or not isinstance(document.get("known"), list):
        return ["it must be an object with a `known` list"]
    problems = []
    seen = set()
    for index, entry in enumerate(document["known"], 1):
        where = f"entry {index}"
        if not isinstance(entry, dict) or set(entry) != KEYS:
            problems.append(f"{where}: the keys must be exactly {', '.join(sorted(KEYS))}")
            continue
        if not all(isinstance(entry[key], str) and entry[key].strip() for key in KEYS):
            problems.append(f"{where}: every value must be a non-empty string")
        if entry["status"] not in ("failed", "timeout"):
            problems.append(f"{where}: `status` must be `failed` or `timeout`")
        if entry["row"] in seen:
            problems.append(f"{where}: the row {entry['row']} is listed twice")
        seen.add(entry["row"])
    return problems


def judge(results: dict, known: list[dict], label: str, exit_status: int) -> tuple[list[dict], list[str]]:
    """Compare a run with the list.

    Returns (the known entries, each with `tonight` saying what happened and
    `fine` saying whether that is what the list expects; the reasons the
    nightly job must fail)."""
    runtime_id = f"fino-{label}"
    column = next((runtime for runtime in results.get("runtimes", []) if runtime["id"] == runtime_id), None)
    if column is None:
        return [], [f"the run has no Fino column labelled {label}"]
    wrong = []
    if column.get("baseline"):
        wrong.append(f"the column {label} was run with --baseline, which excuses its failures before this check sees them")
    if exit_status not in (0, 1):
        wrong.append(f"scoreboard.py exited {exit_status}: the run itself did not work")
    cells = {(cell["row"], cell["runtime"]): cell for cell in results.get("problem_cells", [])}
    rows = {row["id"]: row for row in results.get("rows", [])}
    report = []
    for entry in known:
        cell = cells.pop((entry["row"], runtime_id), None)
        if cell is not None and cell["status"] == entry["status"] and entry["match"] in cell["problem"]:
            report.append({**entry, "tonight": "fails as listed", "fine": True})
            continue
        if cell is not None:
            tonight = f"fails another way: {cell['problem']}"
        elif entry["row"] not in rows or runtime_id not in rows[entry["row"]]["cells"]:
            tonight = "the row was not measured"
        else:
            tonight = "no longer fails: remove this entry from known-main.json"
        report.append({**entry, "tonight": tonight, "fine": False})
        wrong.append(f"{entry['row']}: {tonight}")
    for (row, runtime), cell in cells.items():
        wrong.append(f"new: {row} / {runtime}: {cell['problem']}")
    others = [text for text in results.get("unexpected_failures", [])
              if not any(text == f"{cell['row']} / {cell['runtime']}: {cell['problem']}"
                         for cell in results.get("problem_cells", []))]
    wrong.extend(f"new: {text}" for text in others)
    if exit_status == 0 and results.get("unexpected_failures"):
        wrong.append("scoreboard.py exited 0, but results.json records problems")
    if exit_status == 1 and not results.get("unexpected_failures"):
        wrong.append("scoreboard.py exited 1, but results.json records no problem")
    return report, wrong


def cell_text(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ")


def summary(report: list[dict], wrong: list[str], label: str) -> str:
    lines = ["## Scoreboard: main against known-main.json", ""]
    if wrong:
        lines += [f"**Failed.** {len(wrong)} thing{'s' if len(wrong) != 1 else ''} about the run of `{label}`"
                  " that known-main.json does not expect:", ""]
        lines += [f"- {cell_text(text)}" for text in wrong]
    elif report:
        lines.append(f"**Passed.** The only problems of the run of `{label}` are the ones listed below.")
    else:
        lines.append(f"**Passed.** The run of `{label}` has no problem, and known-main.json lists none.")
    lines += ["", f"Known failures of main ({len(report)}):", ""]
    if report:
        lines += ["| Row | Expected failure | Removed by | Tonight |", "| --- | --- | --- | --- |"]
        lines += [f"| `{entry['row']}` | {entry['status']}: “{cell_text(entry['match'])}” | {cell_text(entry['removed_by'])} |"
                  f" {cell_text(entry['tonight'])} |" for entry in report]
    else:
        lines.append("None.")
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("results", type=Path, help="the results.json of the nightly run")
    parser.add_argument("--fino", required=True, metavar="LABEL", help="the label of the column that is main")
    parser.add_argument("--exit-status", required=True, type=int, metavar="N", help="what scoreboard.py exited with")
    args = parser.parse_args(argv)
    try:
        document = json.loads(KNOWN.read_text())
    except (OSError, ValueError) as error:
        print(f"known-main.json is not readable: {error}", file=sys.stderr)
        return 2
    problems = known_problems(document)
    if problems:
        for problem in problems:
            print(f"known-main.json: {problem}", file=sys.stderr)
        return 2
    try:
        results = json.loads(args.results.read_text())
    except (OSError, ValueError) as error:
        report = [{**entry, "tonight": "not known: the run left no results", "fine": False} for entry in document["known"]]
        print(summary(report, [f"scoreboard.py exited {args.exit_status} and left no readable results.json ({error})"],
                      args.fino), end="")
        return 1
    report, wrong = judge(results, document["known"], args.fino, args.exit_status)
    print(summary(report, wrong, args.fino), end="")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
