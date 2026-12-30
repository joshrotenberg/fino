#!/usr/bin/env python3
"""Build the Fino scoreboard: one table of Luau runtimes, measured head to head.

    python3 bench/scoreboard/scoreboard.py --fino main=target/release/fino

downloads the runtimes pinned in manifest.json, runs every row for every
runtime and writes results.json and a self-contained index.html.
See README.md next to this file for how rows are defined.
"""

from __future__ import annotations

import argparse
import contextlib
import datetime
import fnmatch
import hashlib
import http.client
import json
import math
import os
import platform
import re
import resource
import shlex
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))  # so that `python3 -I scoreboard.py` finds the two modules beside it

import fetch  # noqa: E402
import page  # noqa: E402

PROGRAMS = HERE / "programs"
SUPPORT = HERE / "support"
RESULTS_SCHEMA = 4
MANIFEST = HERE / "manifest.json"  # version of results.json; the page reads only its own
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
KEY_VALUE = re.compile(r"(?<!\S)([a-z_]+)=(\S+)")

# An HTTP cell is not ranked when more than this share of the requests of all
# its runs together ended in a socket error (failed connect, read or write, or a
# timeout). Its throughput is still shown.
HTTP_ERROR_LIMIT = 0.01

# A cell is marked as measured on a busy machine when, while it was measured,
# other processes used more than this share of the machine's cores, and the
# page says so at the top. It also says so when the 1-minute load average
# went above the number of cores, which the benchmarks alone never cause.
BUSY_SHARE = 0.25

GROUPS = [
    ("start", "Start", "A script that prints one line, started cold 200 times."),
    ("http", "HTTP", "TechEmpower plaintext and JSON responses under wrk, two client threads, every response checked."
                     f" A cell with socket errors on more than {HTTP_ERROR_LIMIT:.0%} of its requests is not ranked."),
    ("tasks", "Tasks", "Spawn N tasks that each yield to the scheduler twice. Each runtime uses"
                       " the fastest yield that lets other tasks and due timers run."),
    ("vm", "VM", "CPU-bound Luau: three micro loops and upstream Luau's own benchmark suite."
                 " A runtime needs every compared program of the suite to get a mean."),
    ("json", "JSON", "Decode and encode three nativejson-benchmark documents with the built-in JSON module."),
    ("io", "Files and processes", "Whole-file reads and writes, a large directory listing and process spawning."),
]


def log(message: str) -> None:
    print(f"[scoreboard] {message}", file=sys.stderr, flush=True)


# --------------------------------------------------------------------------
# Settings


@dataclass
class Settings:
    quick: bool
    reps: int  # launches per (row, runtime) for single-program rows
    start_rounds: int  # hyperfine is run this many times per runtime, interleaved
    start_runs: int  # --runs per round
    start_warmup: int
    rss_runs: int
    http_seconds: int
    http_warmup_seconds: int
    http_runs: int
    http_connections: list[int]
    http_threads: int
    task_reps: int
    task_timeout: float
    timeout: float
    bench_launches: int  # launches of each upstream program per runtime
    bench_inner_runs: int  # calls of the benchmark body per launch
    bench_timeout: float
    json_iterations: int

    @staticmethod
    def full() -> "Settings":
        return Settings(
            quick=False, reps=7, start_rounds=10, start_runs=20, start_warmup=20, rss_runs=9,
            http_seconds=15, http_warmup_seconds=2, http_runs=5, http_connections=[8, 64, 1024], http_threads=2,
            task_reps=5, task_timeout=120.0, timeout=120.0,
            bench_launches=3, bench_inner_runs=5, bench_timeout=300.0, json_iterations=5,
        )

    @staticmethod
    def smoke() -> "Settings":
        return Settings(
            quick=True, reps=1, start_rounds=1, start_runs=10, start_warmup=3, rss_runs=3,
            http_seconds=2, http_warmup_seconds=0, http_runs=1, http_connections=[8, 64, 1024], http_threads=2,
            task_reps=1, task_timeout=120.0, timeout=60.0,  # the tasks limit is the full run's
            bench_launches=1, bench_inner_runs=1, bench_timeout=30.0, json_iterations=1,
        )


# --------------------------------------------------------------------------
# Runtimes


@dataclass
class Runtime:
    id: str
    name: str
    version: str
    role: str  # "fino", "contender" or "reference"
    family: str  # "luau", "js" or "lua"
    binary: Path
    command: list[str]
    programs: list[str]  # file stems looked up under programs/<row>/, in order
    env: dict[str, str] = field(default_factory=dict)
    info: dict = field(default_factory=dict)
    baseline: bool = False  # the Fino column `--baseline` names: a reference build, not the one under test

    def argv(self, script: Path, args: list[str]) -> list[str]:
        head = [part.format(bin=self.binary, script=script) for part in self.command]
        return head + [str(arg) for arg in args]


def child_env(runtime: Runtime) -> dict[str, str]:
    env = dict(os.environ)
    env["NO_COLOR"] = "1"
    env.update(runtime.env)
    return env


def first_line(text: str) -> str:
    for line in ANSI.sub("", text).splitlines():
        if line.strip():
            return line.strip()
    return ""


def resolve_runtimes(manifest: dict, args, cache: Path) -> tuple[list[Runtime], list[dict]]:
    """Fetch the pinned runtimes and add the Fino binaries; describe all of them."""
    runtimes: list[Runtime] = []
    described: list[dict] = []
    wanted = set(args.runtimes.split(",")) if args.runtimes else None

    for label, path in args.fino:
        binary = Path(path).resolve()
        entry = {"id": f"fino-{label}", "name": "Fino", "label": label, "role": "fino", "family": "luau",
                 "homepage": "https://github.com/joshrotenberg/fino", "source": {"path": path}}
        described.append(entry)
        if not (binary.is_file() and os.access(binary, os.X_OK)):
            entry.update(status="unavailable", reason="not an executable file")
            continue
        version = subprocess.run([binary, "--version"], capture_output=True, text=True, timeout=30)
        entry.update(status="present", version=label, reported_version=first_line(version.stdout + version.stderr),
                     binary_bytes=binary.stat().st_size, binary_sha256=fetch.sha256_file(binary))
        entry["baseline"] = label == getattr(args, "baseline", None)
        runtimes.append(Runtime(entry["id"], "Fino", label, "fino", "luau", binary, ["{bin}", "{script}"],
                                ["fino", "luau"], info=entry, baseline=entry["baseline"]))

    for runtime_id, spec in manifest["runtimes"].items():
        if wanted is not None and runtime_id not in wanted:
            continue
        entry = {"id": runtime_id, "name": spec["name"], "version": spec["version"], "role": spec["role"],
                 "family": spec["family"], "homepage": spec.get("homepage"),
                 "source": {"url": spec.get("asset", {}).get("url"), "sha256": spec.get("asset", {}).get("sha256")}}
        described.append(entry)
        try:
            asset_owner = manifest["runtimes"][spec["same_binary_as"]] if "same_binary_as" in spec else spec
            owner_id = spec.get("same_binary_as", runtime_id)
            entry["source"] = {"url": asset_owner["asset"]["url"], "sha256": asset_owner["asset"]["sha256"]}
            binary = fetch.fetch_runtime(owner_id, asset_owner, cache, args.offline, log)
            root = cache / "runtimes" / owner_id / asset_owner["asset"]["sha256"][:16]
            env = {key: value.format(root=root) for key, value in spec.get("env", {}).items()}
            runtime = Runtime(runtime_id, spec["name"], spec["version"], spec["role"], spec["family"], binary,
                              spec["command"], spec.get("programs", [runtime_id, spec["family"]]), env, entry)
            if "version_command" in spec:
                command = [part.format(bin=binary) for part in spec["version_command"]]
                reported = subprocess.run(command, capture_output=True, text=True, timeout=30, env=child_env(runtime))
                text = ANSI.sub("", reported.stdout + reported.stderr)
                expected = spec.get("version_contains", spec["version"])
                if expected not in text:
                    raise fetch.Unavailable(f"binary reports {first_line(text)!r}, manifest pins {expected!r}")
                entry["reported_version"] = next(
                    (line.strip() for line in text.splitlines() if expected in line), first_line(text))
            entry.update(status="present", binary_bytes=binary.stat().st_size,
                         aliases={name: target.format(root=root) for name, target in spec.get("aliases", {}).items()})
            runtimes.append(runtime)
        except fetch.Unavailable as reason:
            entry.update(status="unavailable", reason=str(reason))
            log(f"{runtime_id} is unavailable: {reason}")
    return runtimes, described


def find_program(runtime: Runtime, stage: Path, row: str) -> Path | None:
    for stem in runtime.programs:
        matches = sorted((stage / row).glob(stem + ".*"))
        if matches:
            return matches[0]
    return None


# --------------------------------------------------------------------------
# Running one program


@dataclass
class Outcome:
    status: str  # "ok", "failed" or "timeout"
    reason: str = ""
    wall: float = 0.0
    values: dict[str, str] = field(default_factory=dict)
    output: str = ""


def kill_group(process: subprocess.Popen) -> None:
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(process.pid, sig)
        except ProcessLookupError:
            return
        try:
            process.wait(timeout=2)
            return
        except subprocess.TimeoutExpired:
            continue


OUTPUT_LIMIT = 4 << 20  # bytes of a program's output that are kept


class Capture(threading.Thread):
    """Read a pipe to its end, keeping the first OUTPUT_LIMIT bytes. A program
    that fails in a loop can print gigabytes; they are read and dropped."""

    def __init__(self, pipe):
        super().__init__(daemon=True)
        self.pipe, self.chunks, self.size = pipe, [], 0
        self.start()

    def run(self) -> None:
        for chunk in iter(lambda: self.pipe.read1(1 << 16), b""):
            room = OUTPUT_LIMIT - self.size
            if room > 0:
                self.chunks.append(chunk[:room])
            self.size += len(chunk)

    def text(self) -> str:
        self.join(timeout=5)
        return ANSI.sub("", b"".join(self.chunks).decode("utf-8", "replace"))

    def said(self, limit: int = 300) -> str:
        """The output as one line for a failure message. When output was
        dropped, the kept part ends mid-stream, so only its start is quoted."""
        if self.size <= OUTPUT_LIMIT:
            return tail(self.text(), limit)
        return f"{tail(self.text()[:limit * 2 // 3], limit)} … ({self.size:,} bytes of output; only the start was kept)"


def run_program(runtime: Runtime, script: Path, args: list, timeout: float, cwd: Path) -> Outcome:
    """Run one program to completion; parse `key=value` tokens from its output."""
    started = time.perf_counter()
    process = subprocess.Popen(runtime.argv(script, args), cwd=cwd, env=child_env(runtime), stdin=subprocess.DEVNULL,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
    capture = Capture(process.stdout)
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        kill_group(process)
        said = capture.said(200)
        return Outcome("timeout", f"no result within {timeout:g} s" + (f"; it printed: {said}" if said else ""),
                       wall=timeout)
    finally:
        if process.poll() is None:  # the harness itself is being stopped
            kill_group(process)
    wall = time.perf_counter() - started
    output = capture.text()
    if process.returncode != 0:
        return Outcome("failed", f"exit {process.returncode}: {capture.said()}", wall, output=output)
    return Outcome("ok", wall=wall, values=dict(KEY_VALUE.findall(output)), output=output)


SCRUB: list[str] = []  # directory prefixes removed from recorded messages


def tail(text: str, limit: int = 300) -> str:
    """One line of a program's output for a failure message: the start, where
    the error usually is, and the end."""
    for prefix in SCRUB:
        text = text.replace(prefix, "")
    text = " ".join(text.split())
    if len(text) <= limit:
        return text
    return text[: limit * 2 // 3] + " … " + text[-limit // 3:]


# --------------------------------------------------------------------------
# Statistics


def quantile(ordered: list[float], q: float) -> float:
    position = (len(ordered) - 1) * q
    low = math.floor(position)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (position - low)


def summarize(samples: list[float]) -> dict:
    """Median and spread. The spread is the interquartile range, or the full
    range when there are fewer than four samples."""
    ordered = sorted(samples)
    summary = {"n": len(ordered), "median": statistics.median(ordered), "min": ordered[0], "max": ordered[-1]}
    if len(ordered) >= 4:
        summary["low"], summary["high"] = quantile(ordered, 0.25), quantile(ordered, 0.75)
    else:
        summary["low"], summary["high"] = ordered[0], ordered[-1]
    return summary


class Row:
    """One line of the scoreboard: a metric, and a cell per runtime."""

    def __init__(self, row_id: str, group: str, title: str, unit: str, better: str, detail: str = ""):
        self.id, self.group, self.title, self.unit, self.better, self.detail = row_id, group, title, unit, better, detail
        self.samples: dict[str, list[float]] = {}
        self.cells: dict[str, dict] = {}
        self.extra: dict[str, dict[str, list[float]]] = {}
        self.totals: dict[str, dict[str, float]] = {}
        self.notes: dict[str, str] = {}  # a caveat shown in the runtime's cell
        self.judge = None  # optional (cell) -> None, applied to each cell that has a result
        self.load: dict[str, dict[str, float]] = {}  # what Load.watch saw while the cell was measured

    def add(self, runtime_id: str, value: float, totals: dict[str, float] | None = None, **extra: float) -> None:
        """Record one sample. `extra` values are summarized by their median,
        `totals` by their sum over the samples."""
        self.samples.setdefault(runtime_id, []).append(value)
        for name, number in extra.items():
            self.extra.setdefault(runtime_id, {}).setdefault(name, []).append(number)
        for name, number in (totals or {}).items():
            sums = self.totals.setdefault(runtime_id, {})
            sums[name] = sums.get(name, 0) + number

    def mark(self, runtime_id: str, status: str, reason: str) -> None:
        """Give the runtime no result on this row. Samples it already has are
        dropped: a row is the median of a complete set of runs or nothing."""
        self.cells[runtime_id] = {"status": status, "reason": reason}
        self.samples.pop(runtime_id, None)

    def stopped(self, runtime_id: str) -> bool:
        return runtime_id in self.cells

    def finish(self, runtimes: list[Runtime], expectations: list[dict]) -> dict:
        for runtime_id, samples in self.samples.items():
            cell = {"status": "ok", **summarize(samples), "samples": samples}
            for name, numbers in self.extra.get(runtime_id, {}).items():
                cell[name] = statistics.median(numbers)
            cell.update(self.totals.get(runtime_id, {}))
            if self.judge is not None:
                self.judge(cell)
            self.cells[runtime_id] = cell
        for runtime in runtimes:
            cell = self.cells.setdefault(runtime.id, {"status": "unsupported", "reason": "not measured"})
            if runtime.id in self.notes and cell["status"] != "unsupported":
                cell["note"] = self.notes[runtime.id]
            if runtime.id in self.load and "median" in cell:
                cell["load"] = load_summary(self.load[runtime.id])
            judge_expectation(cell, expectation_for(expectations, self.id, runtime))
        result = {"id": self.id, "group": self.group, "title": self.title, "unit": self.unit, "better": self.better,
                  "detail": self.detail, "cells": self.cells}
        rank(result, runtimes)
        return result


BASELINE = "baseline-fino"  # the name an expected-failure entry uses for the `--baseline` column


def expectation_for(expectations: list[dict], row_id: str, runtime: Runtime) -> dict | None:
    """The manifest's expected-failure entry for this row and runtime, if any.

    A pinned runtime is found by its id. A Fino column has no entry and is
    never excused, with one exception: the column `--baseline` names, a
    reference build that is not the one under test, gets the entries written
    for `baseline-fino`."""
    name = runtime.id
    if runtime.role == "fino":
        name = BASELINE if runtime.baseline else None
    for entry in expectations:
        if entry["runtime"] == name and fnmatch.fnmatchcase(row_id, entry["row"]):
            return entry
    return None


def manifest_problems(manifest: dict) -> list[str]:
    """What is wrong with the manifest's expected-failure entries."""
    problems = []
    allowed = set(manifest["runtimes"]) | {BASELINE}
    for entry in manifest.get("expected_failures", []):
        where = f"expected_failures entry for {entry.get('row')} / {entry.get('runtime')}"
        if not {"row", "runtime", "status", "reason"} <= set(entry):
            problems.append(f"{where}: needs row, runtime, status and reason")
        elif entry["runtime"] not in allowed:
            problems.append(f"{where}: the runtime must be a pinned runtime or `{BASELINE}`; a Fino column under test"
                            " is never excused")
        elif entry["status"] not in ("failed", "timeout"):
            problems.append(f"{where}: status must be `failed` or `timeout`")
        elif set(entry) - {"row", "runtime", "status", "match", "reason"}:
            problems.append(f"{where}: unknown keys {sorted(set(entry) - {'row', 'runtime', 'status', 'match', 'reason'})}")
        else:
            try:
                re.compile(entry.get("match", ""))
            except re.error as error:
                problems.append(f"{where}: `match` is not a regular expression: {error}")
    return problems


def expectation_matches(entry: dict, status: str, reason: str) -> bool:
    """True when a failure is the one the entry describes: the same outcome
    and a reason that contains the entry's `match` regular expression (when
    it has one)."""
    if entry["status"] != status:
        return False
    return "match" not in entry or re.search(entry["match"], reason) is not None


def judge_expectation(cell: dict, entry: dict | None) -> None:
    """Label a cell against its expected-failure entry.

    `expected`: it failed the way the entry says. `expected_differs`: it
    failed, but not that way, so the failure counts as unexpected.
    `stale_expectation`: the entry is there and the cell has a result. A
    listed failure that does not happen is a problem of its own: the entry
    would otherwise stay and excuse a later regression."""
    if entry is None:
        return
    if cell["status"] in ("failed", "timeout"):
        known = expectation_matches(entry, cell["status"], cell.get("reason", ""))
        cell["expected" if known else "expected_differs"] = entry["reason"]
    elif cell["status"] in ("ok", "unranked"):
        cell["stale_expectation"] = entry["reason"]


def is_unexpected(cell: dict) -> bool:
    """A failure or a timeout that the manifest does not list as known."""
    return cell["status"] in ("failed", "timeout") and "expected" not in cell


def cell_problem(cell: dict, runtime: Runtime | None) -> str | None:
    """Why this cell makes the run exit non-zero, or None.

    An unlisted failure or timeout does, for every runtime. So does a listed
    failure that did not happen. A cell that is not ranked for its socket
    errors does when it is a Fino column: a rival's dropped connections are
    the rival's, Fino's are a defect."""
    if is_unexpected(cell):
        return f"{cell['status']}: {cell['reason']}"
    if "stale_expectation" in cell:
        return (f"manifest.json lists a known failure here ({cell['stale_expectation']}), but it did not happen;"
                " remove the entry")
    if cell["status"] == "unranked" and runtime is not None and runtime.role == "fino":
        return f"not ranked: {cell['reason']}"
    return None


def rank(row: dict, runtimes: list[Runtime]) -> None:
    """Compute the leader, each cell's distance from it and the noise flags.

    Only `ok` cells are ranked. A cell that failed or timed out has no
    median, and an `unranked` cell has one that is not comparable; neither is
    ever the leader or gets a distance, and nothing about them changes how
    the other cells are ranked against each other.

    The leader is the best median among Fino and the contenders; reference
    columns are compared with it but cannot lead. `leaders` lists every Fino
    or contender column whose median equals the best one, so a tie shows more
    than one first place; `leader` is the first of them in column order.
    `vs_first` is how many times worse than the leader a cell is (1.0 for
    the leader, below 1.0 for a reference column that beats it). Two cells
    are "within noise" of each other when their spreads overlap.
    """
    lower = row["better"] == "lower"
    order = [runtime.id for runtime in runtimes]
    ok = {rid: row["cells"][rid] for rid in order + sorted(set(row["cells"]) - set(order))
          if rid in row["cells"] and row["cells"][rid]["status"] == "ok"}
    roles = {runtime.id: runtime.role for runtime in runtimes}

    def best(candidates: list[str]) -> str | None:
        if not candidates:
            return None
        return (min if lower else max)(candidates, key=lambda rid: ok[rid]["median"])

    contenders = [rid for rid in ok if roles.get(rid) in ("fino", "contender")]
    leader = best(contenders)
    row["leader"] = leader
    row["leaders"] = []
    row["leader_overall"] = best(list(ok))
    row["within_noise"] = None
    if leader is None:
        return
    first = ok[leader]
    row["leaders"] = [rid for rid in contenders if ok[rid]["median"] == first["median"]]
    contested = False
    judged = first["n"] >= 2
    for rid, cell in ok.items():
        if first["median"] > 0 and cell["median"] > 0:
            ratio = cell["median"] / first["median"] if lower else first["median"] / cell["median"]
            cell["vs_first"] = ratio
            cell["within_5pct"] = ratio <= 1.05
        if rid in row["leaders"]:
            continue
        if cell["n"] >= 2 and first["n"] >= 2:
            overlap = cell["low"] <= first["high"] and first["low"] <= cell["high"]
            cell["within_noise_of_first"] = overlap
            if overlap and roles.get(rid) in ("fino", "contender"):
                contested = True
        else:
            cell["within_noise_of_first"] = None
    row["within_noise"] = contested if judged else None


# --------------------------------------------------------------------------
# Context shared by the row groups


def cpu_seconds_busy() -> float | None:
    """CPU seconds the whole machine has spent not idle, or None where
    /proc/stat is not available."""
    try:
        with open("/proc/stat") as stat:
            fields = [int(value) for value in stat.readline().split()[1:9]]
    except (OSError, ValueError):
        return None
    if len(fields) < 8:
        return None
    return (sum(fields) - fields[3] - fields[4]) / os.sysconf("SC_CLK_TCK")  # all but idle and iowait


def cpu_seconds_own() -> float:
    """CPU seconds of the child processes this process has waited for."""
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def load_summary(seen: dict[str, float]) -> dict:
    """Turn what Load.watch added up for a cell into the cell's `load` entry:
    the highest 1-minute load average sampled around its measurements, and
    the cores other processes used during them on average (None when that is
    unknown, or the cell was measured for too short a time to tell)."""
    cores = os.cpu_count() or 1
    others = None
    if "busy" in seen and seen["elapsed"] >= 0.2:
        others = max(0.0, seen["busy"] - seen["own"]) / seen["elapsed"]
    return {"load_average_max": seen["load_average_max"], "others_cores": others,
            "busy": others is not None and others > BUSY_SHARE * cores}


class Load:
    """Watches the machine while cells are measured.

    `watch(rows, runtime_id)` wraps one measurement: a block that starts the
    processes it measures and waits for all of them. The 1-minute load
    average is sampled before and after. The CPU time of the whole machine
    during the block, less that of the block's own processes, is what other
    processes used; it is added up per cell."""

    def __init__(self) -> None:
        self.load_average_max = os.getloadavg()[0]
        self.samples = 1

    def sample(self) -> float:
        load = os.getloadavg()[0]
        self.load_average_max = max(self.load_average_max, load)
        self.samples += 1
        return load

    @contextlib.contextmanager
    def watch(self, rows: list[Row], runtime_id: str):
        load = self.sample()
        busy, own, began = cpu_seconds_busy(), cpu_seconds_own(), time.monotonic()
        try:
            yield
        finally:
            elapsed = time.monotonic() - began
            load = max(load, self.sample())
            if busy is not None:
                busy, own = cpu_seconds_busy() - busy, cpu_seconds_own() - own
            for row in rows:
                seen = row.load.setdefault(runtime_id, {"load_average_max": 0.0, "elapsed": 0.0})
                seen["load_average_max"] = max(seen["load_average_max"], load)
                seen["elapsed"] += elapsed
                if busy is not None:
                    seen["busy"] = seen.get("busy", 0.0) + busy
                    seen["own"] = seen.get("own", 0.0) + own


@dataclass
class Context:
    settings: Settings
    runtimes: list[Runtime]
    manifest: dict
    cache: Path
    work: Path
    stage: Path
    offline: bool
    rows: list[Row] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    problems: list[str] = field(default_factory=list)
    load: Load = field(default_factory=Load)
    unsupported: dict = field(default_factory=dict)
    task_yields: dict = field(default_factory=dict)
    json_strictness: dict = field(default_factory=dict)
    upstream: dict | None = None
    upstream_filter: str | None = None

    def row(self, *args, **kwargs) -> Row:
        row = Row(*args, **kwargs)
        self.rows.append(row)
        return row

    def no_program(self, row: Row, runtime: Runtime, program: str) -> None:
        reason = self.unsupported.get(program, {}).get(runtime.id, "no equivalent program")
        row.mark(runtime.id, "unsupported", reason)


def plural(number: int, noun: str) -> str:
    """`1 run`, `3 runs`, `7 launches`, `5 passes`."""
    if number == 1:
        return f"{number:,} {noun}"
    return f"{number:,} {noun}{'es' if noun.endswith(('s', 'x', 'z', 'ch', 'sh')) else 's'}"


def rotated(items: list, by: int) -> list:
    if not items:
        return items
    by %= len(items)
    return items[by:] + items[:by]


@dataclass
class Metric:
    row: Row
    key: str
    convert: object = None  # (value, values) -> float


def measure_program(ctx: Context, program: str, args_for, metrics: list[Metric], expect: dict[str, str],
                    reps: int, timeout: float, check=None) -> None:
    """Run `program` `reps` times per runtime, one runtime after another within
    each repetition, and feed the metrics. A wrong answer, a crash or a
    timeout stops that runtime for these rows and is recorded instead of a time."""
    scripts = {}
    for runtime in ctx.runtimes:
        script = find_program(runtime, ctx.stage, program)
        if script is None:
            for metric in metrics:
                ctx.no_program(metric.row, runtime, program)
        else:
            scripts[runtime.id] = script
    for rep in range(reps):
        for runtime in rotated(ctx.runtimes, rep):
            if runtime.id not in scripts or metrics[0].row.stopped(runtime.id):
                continue
            args = args_for(runtime) if callable(args_for) else args_for
            with ctx.load.watch([metric.row for metric in metrics], runtime.id):
                outcome = run_program(runtime, scripts[runtime.id], args, timeout, ctx.stage)
            if outcome.status == "ok":
                for key, wanted in expect.items():
                    if outcome.values.get(key) != wanted:
                        outcome = Outcome("failed", f"expected {key}={wanted}, got {key}={outcome.values.get(key)}"
                                                    f" ({tail(outcome.output, 120)})")
                        break
            if outcome.status == "ok" and check is not None:
                problem = check(runtime, outcome)
                if problem:
                    outcome = Outcome("failed", problem)
            if outcome.status == "ok":
                for metric in metrics:
                    if metric.key not in outcome.values:
                        outcome = Outcome("failed", f"program did not print {metric.key}= ({tail(outcome.output, 120)})")
                        break
            if outcome.status != "ok":
                log(f"  {metrics[0].row.id} {runtime.id}: {outcome.status}: {outcome.reason}")
                for metric in metrics:
                    metric.row.mark(runtime.id, outcome.status, outcome.reason)
                continue
            for metric in metrics:
                value = float(outcome.values[metric.key])
                if metric.convert is not None:
                    value = metric.convert(value, outcome.values)
                metric.row.add(runtime.id, value)


# --------------------------------------------------------------------------
# Start


def group_start(ctx: Context) -> None:
    settings = ctx.settings
    total = settings.start_rounds * settings.start_runs
    start = ctx.row("start-hello", "start", "Start a hello script", "s", "lower",
                    f"hyperfine -N --warmup {settings.start_warmup}, {total} runs"
                    f" in {plural(settings.start_rounds, 'interleaved round')} of {settings.start_runs}")
    rss = ctx.row("start-rss", "start", "Peak memory of the hello script", "bytes", "lower",
                  f"maximum resident set size from GNU time, median of {plural(settings.rss_runs, 'run')}")
    size = ctx.row("start-binary", "start", "Executable size", "bytes", "lower", "size of the runtime's executable file")
    commands = {}
    for runtime in ctx.runtimes:
        size.add(runtime.id, float(runtime.info["binary_bytes"]))
        script = find_program(runtime, ctx.stage, "hello")
        if script is None:
            for row in (start, rss):
                ctx.no_program(row, runtime, "hello")
            continue
        argv = runtime.argv(script, [])
        said = subprocess.run(argv, cwd=ctx.stage, env=child_env(runtime), capture_output=True, timeout=settings.timeout)
        if said.returncode != 0 or said.stdout != b"Hello, World!\n":
            reason = f"expected 'Hello, World!' on standard output, got exit {said.returncode} and {said.stdout[:80]!r}"
            for row in (start, rss):
                row.mark(runtime.id, "failed", reason)
            continue
        commands[runtime.id] = argv

    hyperfine = shutil.which("hyperfine")
    if hyperfine is None:
        ctx.problems.append("hyperfine is not installed: the start row was not measured")
        for runtime in ctx.runtimes:
            if runtime.id in commands:
                start.mark(runtime.id, "skipped", "hyperfine is not installed")
    else:
        export = ctx.work / "hyperfine.json"
        for round_index in range(settings.start_rounds):
            for runtime in rotated(ctx.runtimes, round_index):
                if runtime.id not in commands or start.stopped(runtime.id):
                    continue
                with ctx.load.watch([start], runtime.id):
                    run = subprocess.run(
                        [hyperfine, "-N", "--warmup", str(settings.start_warmup), "--runs", str(settings.start_runs),
                         "--export-json", str(export), shlex.join(commands[runtime.id])],
                        cwd=ctx.stage, env=child_env(runtime), capture_output=True, text=True)
                if run.returncode != 0:
                    start.mark(runtime.id, "failed", f"hyperfine: {tail(run.stderr)}")
                    continue
                for seconds in json.loads(export.read_text())["results"][0]["times"]:
                    start.add(runtime.id, seconds)

    gnu_time = "/usr/bin/time"
    if not os.access(gnu_time, os.X_OK):
        # wait4() from this process would report at least Python's own
        # resident size (the high-water mark survives fork and exec), so a
        # small helper is required for an honest number.
        ctx.notes.append("Peak memory was not measured: GNU time (/usr/bin/time) is not installed.")
        for runtime in ctx.runtimes:
            if runtime.id in commands:
                rss.mark(runtime.id, "skipped", "GNU time (/usr/bin/time) is not installed")
        return
    for rep in range(settings.rss_runs):
        for runtime in rotated(ctx.runtimes, rep):
            if runtime.id not in commands or rss.stopped(runtime.id):
                continue
            report = ctx.work / "time.txt"
            with ctx.load.watch([rss], runtime.id):
                run = subprocess.run([gnu_time, "-f", "%M", "-o", str(report)] + commands[runtime.id], cwd=ctx.stage,
                                     env=child_env(runtime), capture_output=True)
            if run.returncode != 0:
                rss.mark(runtime.id, "failed", f"exit {run.returncode}")
                continue
            rss.add(runtime.id, float(report.read_text().split()[-1]) * 1024)


# --------------------------------------------------------------------------
# HTTP

HTTP_TESTS = {
    "plaintext": ("Plaintext", "text/plain"),
    "json": ("JSON", "application/json"),
}

def socket_error_rate(responses: float, errors: float) -> float:
    """Socket errors as a share of the requests wrk attempted."""
    attempted = responses + errors
    return errors / attempted if attempted else 0.0


def judge_socket_errors(cell: dict) -> None:
    """Decide once per cell, from the socket errors of all its runs pooled,
    whether its throughput is ranked. The rate is always recorded. Above
    HTTP_ERROR_LIMIT the cell keeps its numbers and becomes `unranked`."""
    cell["socket_error_rate"] = socket_error_rate(cell["responses"], cell["socket_errors"])
    if cell["socket_error_rate"] > HTTP_ERROR_LIMIT:
        cell["status"] = "unranked"
        cell["reason"] = (f"{cell['socket_errors']:,} socket errors against {cell['responses']:,} responses over"
                          f" {plural(cell['n'], 'run')}: {cell['socket_error_rate']:.2%} of the requests, above the"
                          f" {HTTP_ERROR_LIMIT:.0%} limit")


def free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def check_response(port: int, test: str) -> tuple[str | None, bytes]:
    """One GET, checked against the TechEmpower requirements for the test type.
    Returns (problem or None, body)."""
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        connection.request("GET", "/" + test)
        response = connection.getresponse()
        body = response.read()
    finally:
        connection.close()
    if response.status != 200:
        return f"status {response.status}", body
    content_type = (response.getheader("content-type") or "").lower()
    if not content_type.startswith(HTTP_TESTS[test][1]):
        return f"content-type is {content_type!r}", body
    for required in ("server", "date"):
        if response.getheader(required) is None:
            return f"no {required} header", body
    if response.getheader("content-length") is None and response.getheader("transfer-encoding") is None:
        return "neither content-length nor transfer-encoding", body
    if test == "plaintext":
        if body != b"Hello, World!":
            return f"body is {body[:60]!r}", body
    else:
        try:
            if json.loads(body) != {"message": "Hello, World!"}:
                return f"body is {body[:60]!r}", body
        except ValueError:
            return f"body is not JSON: {body[:60]!r}", body
    return None, body


class Server:
    def __init__(self, ctx: Context, runtime: Runtime, script: Path):
        self.port = free_port()
        self.log_path = ctx.work / f"http-{runtime.id}.log"
        self.log = open(self.log_path, "wb")
        self.process = subprocess.Popen(runtime.argv(script, [self.port]), cwd=ctx.stage, env=child_env(runtime),
                                        stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT,
                                        start_new_session=True)

    def wait_ready(self, seconds: float = 10.0) -> str | None:
        """Wait until the server answers a request. A complete GET is used
        rather than a bare connection: a probe that connects and hangs up is
        enough to bring some servers down."""
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                return f"server exited with {self.process.returncode}: {tail(self.output())}"
            connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=2)
            try:
                connection.request("GET", "/plaintext")
                connection.getresponse().read()
                return None
            except (OSError, http.client.HTTPException):
                time.sleep(0.02)
            finally:
                connection.close()
        return f"server did not answer on 127.0.0.1:{self.port} within {seconds:g} s"

    def output(self) -> str:
        self.log.flush()
        return ANSI.sub("", self.log_path.read_text(errors="replace"))

    def peak_rss(self) -> float | None:
        try:
            status = Path(f"/proc/{self.process.pid}/status").read_text()
        except OSError:
            return None
        match = re.search(r"VmHWM:\s+(\d+) kB", status)
        return float(match.group(1)) * 1024 if match else None

    def stop(self) -> None:
        kill_group(self.process)
        self.log.close()


def wrk_once(wrk: str, port: int, test: str, connections: int, seconds: int, threads: int, expected: Path) -> dict:
    command = [wrk, f"-t{threads}", f"-c{connections}", f"-d{seconds}s", "--timeout", "2s",
               "-s", str(SUPPORT / "wrk_check.lua"), f"http://127.0.0.1:{port}/{test}", "--", str(expected)]
    run = subprocess.run(command, capture_output=True, text=True, timeout=seconds + 60)
    match = re.search(r"^SCOREBOARD (\{.*\})$", run.stdout, re.MULTILINE)
    if run.returncode != 0 or match is None:
        raise RuntimeError(f"wrk failed: {tail(run.stdout + run.stderr)}")
    return json.loads(match.group(1))


def group_http(ctx: Context) -> None:
    settings = ctx.settings
    wrk = shutil.which("wrk")
    rows = {}
    for test, (title, _) in HTTP_TESTS.items():
        for connections in settings.http_connections:
            rows[test, connections] = ctx.row(
                f"http-{test}-{connections}", "http", f"{title}, {connections:,} connections", "req/s", "higher",
                f"wrk -t{settings.http_threads} -c{connections} -d{settings.http_seconds}s,"
                f" median of {plural(settings.http_runs, 'run')}; p50 and p99 latency below")
            rows[test, connections].judge = judge_socket_errors
    scripts = {}
    for runtime in ctx.runtimes:
        script = find_program(runtime, ctx.stage, "http")
        if script is None:
            for row in rows.values():
                ctx.no_program(row, runtime, "http")
        else:
            scripts[runtime.id] = script
    if wrk is None:
        ctx.problems.append("wrk is not installed: the HTTP rows were not measured")
        for row in rows.values():
            for runtime_id in scripts:
                row.mark(runtime_id, "skipped", "wrk is not installed")
        return
    soft, _ = resource.getrlimit(resource.RLIMIT_NOFILE)
    for (test, connections), row in rows.items():
        if soft < connections + 64:
            for runtime_id in scripts:
                row.mark(runtime_id, "skipped", f"open-file limit {soft} is too low for {connections} connections")
            continue
        for rep in range(settings.http_runs):
            for runtime in rotated(ctx.runtimes, rep):
                if runtime.id not in scripts or row.stopped(runtime.id):
                    continue
                with ctx.load.watch([row], runtime.id):  # the server is started and reaped inside
                    problem = http_once(ctx, wrk, runtime, scripts[runtime.id], test, connections, row)
                if problem:
                    log(f"  {row.id} {runtime.id}: failed: {problem}")
                    row.mark(runtime.id, "failed", problem)


def http_once(ctx: Context, wrk: str, runtime: Runtime, script: Path, test: str, connections: int, row: Row) -> str | None:
    settings = ctx.settings
    server = Server(ctx, runtime, script)
    try:
        problem = server.wait_ready()
        if problem:
            return problem
        problem, body = check_response(server.port, test)
        if problem:
            return f"before the run: {problem}"
        expected = ctx.work / "expected-body"
        expected.write_bytes(body)
        if settings.http_warmup_seconds:
            wrk_once(wrk, server.port, test, connections, settings.http_warmup_seconds, settings.http_threads, expected)
        result = wrk_once(wrk, server.port, test, connections, settings.http_seconds, settings.http_threads, expected)
        if server.process.poll() is not None:
            return f"server exited during the run (exit {server.process.returncode}) {tail(server.output())}".rstrip()
        wrong = result["wrong_status"] + result["wrong_body"]
        if wrong:
            return (f"{wrong:,} of {result['responses']:,} responses were wrong"
                    f" ({result['wrong_status']:,} by status, {result['wrong_body']:,} by body)")
        if result["responses"] == 0:
            return "no responses"
        problem, _ = check_response(server.port, test)
        if problem:
            return f"after the run: {problem}"
        errors = result["connect_errors"] + result["read_errors"] + result["write_errors"] + result["timeouts"]
        row.add(runtime.id, result["responses"] / (result["duration_us"] / 1e6),
                totals={"socket_errors": errors, "responses": result["responses"]},
                p50_seconds=result["p50_us"] / 1e6, p99_seconds=result["p99_us"] / 1e6,
                server_rss_bytes=server.peak_rss() or 0.0)
        return None
    except (OSError, RuntimeError, http.client.HTTPException, subprocess.TimeoutExpired) as error:
        return f"{type(error).__name__}: {error}"
    finally:
        server.stop()


# --------------------------------------------------------------------------
# Tasks, VM micro loops, JSON, files and processes


def interleaved(order: list[str], count: int) -> bool:
    """True when `order` is the trace of COUNT tasks that each made the steps
    a, b and c, with every first step before any second one and every second
    before any third. That is what a yield through the scheduler gives: at
    each of its two yields a task lets all the others run."""
    steps = sorted(f"{step}{index}" for step in "abc" for index in range(1, count + 1))
    return sorted(order) == steps and [name[0] for name in order] == sorted(name[0] for name in order)


YIELD_RULE = "the fastest yield that lets other tasks and due timers run"

# A lone task that does nothing but yield gets through one yield in a few
# microseconds when the yield only passes control on. From this many seconds
# per yield on, the yield waits for something, and the cell says so.
ZERO_DELAY = 50e-6


def trace_probe(runtime: Runtime, script: Path, name: str, stage: Path) -> str | None:
    """The first probe of a yield: three traced tasks. Returns None when each
    of a task's two yields let both other tasks run, else what happened."""
    outcome = run_program(runtime, script, [3, name], 30, stage)
    if outcome.status == "timeout":
        return "three tasks never finish: the yield does not resume"
    if outcome.status != "ok" or outcome.values.get("done") != "3":
        return f"three tasks give no result ({outcome.reason or tail(outcome.output, 120)})"
    order = outcome.values.get("order", "")
    return None if interleaved(order.split(","), 3) else f"three tasks run in the order {order or '(none printed)'}"


def timer_verdict(values: dict[str, str]) -> tuple[str | None, float | None]:
    """Judge the output of `tasks timer YIELD`: one task set a 5 ms timer and
    then only yielded for 0.2 s. Returns (problem, seconds per yield). The
    problem is None when the timer fired during the loop: the yield lets due
    timers run."""
    try:
        turns, loop = int(values["yields"]), float(values["loop_seconds"])
    except (KeyError, ValueError):
        return "the timer probe printed no result", None
    if turns < 2 or loop <= 0:
        return "the timer probe did not yield", None
    lone = loop / turns
    fired = values.get("timer_seconds", "none")
    if fired == "none":
        return f"a 5 ms timer did not fire during {turns:,} yields over {loop:.1f} s", lone
    try:
        return (None if float(fired) < loop else f"a 5 ms timer fired only after the loop, at {float(fired):.3f} s"), lone
    except ValueError:
        return "the timer probe printed no result", None


def timer_probe(runtime: Runtime, script: Path, name: str, stage: Path) -> tuple[str | None, float | None]:
    """The second probe of a yield: does a due timer run while a task keeps yielding?"""
    outcome = run_program(runtime, script, ["timer", name], 30, stage)
    if outcome.status != "ok":
        return f"the timer probe gives no result ({outcome.reason})", None
    return timer_verdict(outcome.values)


def duration(seconds: float) -> str:
    """`1.1 ms`, `109 µs`: a duration for a sentence."""
    if seconds >= 1e-3:
        return f"{seconds * 1e3:.1f} ms"
    return f"{seconds * 1e6:.0f} µs" if seconds >= 1e-5 else f"{seconds * 1e6:.1f} µs"


def task_yield(yields: dict, runtime: Runtime) -> dict | None:
    """The yield yields.json chooses for a runtime: {"name", "code"}."""
    entry = yields.get("fino" if runtime.role == "fino" else runtime.id)
    if entry is None:
        return None
    return {"name": entry["chosen"], "code": entry["candidates"][entry["chosen"]]["code"]}


def group_tasks(ctx: Context) -> None:
    yields = json.loads((PROGRAMS / "tasks" / "yields.json").read_text())
    rows = [ctx.row(f"tasks-{count}", "tasks", f"Spawn {count:,} tasks", "s", "lower",
                    f"each task yields twice; in-script time, median of {plural(ctx.settings.task_reps, 'launch')},"
                    f" {ctx.settings.task_timeout:g} s limit") for count in (16_000, 1_000_000)]
    chosen = {}
    for runtime in ctx.runtimes:
        script = find_program(runtime, ctx.stage, "tasks")
        if script is None:
            continue  # measure_program records why
        choice = task_yield(yields, runtime)
        if choice is None:
            for row in rows:
                row.mark(runtime.id, "failed", "programs/tasks/yields.json chooses no yield for this runtime")
            continue
        chosen[runtime.id] = choice["name"]
        ctx.task_yields[runtime.id] = choice
        # Both probes, again, on this machine and this binary: a row is a time
        # only if the chosen yield lets other tasks and due timers run.
        problem = trace_probe(runtime, script, choice["name"], ctx.stage)
        lone = None
        if problem is None:
            problem, lone = timer_probe(runtime, script, choice["name"], ctx.stage)
        choice.update(lone_yield_seconds=lone, zero_delay=lone is not None and lone < ZERO_DELAY, note="")
        if problem is not None:
            log(f"  tasks {runtime.id}: the yield `{choice['code']}` does not qualify: {problem}")
            for row in rows:
                row.mark(runtime.id, "failed", f"the yield `{choice['code']}` does not qualify: {problem}")
        elif not choice["zero_delay"]:
            choice["note"] = f"not zero-delay: a lone {choice['code']} takes {duration(lone)}"
            for row in rows:
                row.notes[runtime.id] = choice["note"]
    for row, count in zip(rows, (16_000, 1_000_000)):
        measure_program(ctx, "tasks", lambda runtime: [count, chosen[runtime.id]], [Metric(row, "seconds")],
                        {"done": str(count)}, ctx.settings.task_reps, ctx.settings.task_timeout)


def group_vm(ctx: Context) -> None:
    reps = ctx.settings.reps
    micro = [
        ("fib", "fib(32)", "naive recursion", {"result": "2178309"}),
        ("loop", "30,000,000-iteration loop", "a modulo, a multiply and an add per iteration", {"result": "44999998.5"}),
        ("floor", "10,000,000 math.floor calls", "one builtin call per iteration", {"result": "16666665000000"}),
    ]
    for program, title, about, expect in micro:
        row = ctx.row(f"vm-{program}", "vm", title, "s", "lower", f"{about}; in-script time, median of {plural(reps, 'launch')}")
        measure_program(ctx, program, [], [Metric(row, "seconds")], expect, reps, ctx.settings.timeout)
    group_upstream(ctx)


def megabytes_per_second(iterations: int):
    return lambda seconds, values: float(values["bytes"]) * iterations / 1e6 / max(seconds, 1e-9)


def json_equal(original, produced) -> bool:
    """Compare a re-encoded document with the original, allowing what Lua
    tables cannot express: an empty array may come back as an empty object,
    and an object member whose value is null may be dropped."""
    if isinstance(original, dict):
        if isinstance(produced, list) and not produced and not original:
            return True
        if not isinstance(produced, dict):
            return False
        for key, value in original.items():
            if value is None and key not in produced:
                continue
            if key not in produced or not json_equal(value, produced[key]):
                return False
        return all(key in original for key in produced)
    if isinstance(original, list):
        if isinstance(produced, dict) and not produced and not original:
            return True
        return (isinstance(produced, list) and len(original) == len(produced)
                and all(json_equal(a, b) for a, b in zip(original, produced)))
    if isinstance(original, bool) or isinstance(produced, bool) or original is None or produced is None:
        return original is produced
    if isinstance(original, (int, float)) and isinstance(produced, (int, float)):
        return math.isclose(float(original), float(produced), rel_tol=1e-12, abs_tol=0.0)
    return original == produced


SAFE_INTEGER = 2 ** 53 - 1  # the largest integer a double holds exactly, with every smaller one
JSON_TOKEN = re.compile(rb'"(?:[^"\\]|\\.)*"|-?[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?')


def shorten_integers(document: bytes) -> tuple[bytes, int]:
    """Cut every integer literal beyond ±(2^53 − 1) to its first 15 digits.

    Returns the new text and how many literals were cut. Nothing else in the
    text changes: strings, including strings of digits, are skipped, and
    numbers with a fraction or an exponent are left as they are. The result
    is a document every runtime can hold exactly, whichever way it stores
    numbers, so the row measures the same work for all of them."""
    cut = 0

    def replace(match: re.Match) -> bytes:
        nonlocal cut
        token = match.group(0)
        digits = token.lstrip(b"-")
        if not digits.isdigit() or int(digits) <= SAFE_INTEGER:
            return token  # a string, a fraction, an exponent, or an integer that is safe
        cut += 1
        return token[:len(token) - len(digits)] + digits[:15]

    return JSON_TOKEN.sub(replace, document), cut


def group_json(ctx: Context) -> None:
    iterations = ctx.settings.json_iterations
    outputs = ctx.work / "json"
    outputs.mkdir()
    for name in ("canada.json", "citm_catalog.json", "twitter.json"):
        stem = name.removesuffix(".json")
        detail = (f"{plural(iterations, 'pass')} per launch, median of {plural(ctx.settings.reps, 'launch')};"
                  " MB of input per second")
        decode = ctx.row(f"json-{stem}-decode", "json", f"Decode {name}", "MB/s", "higher", detail)
        encode = ctx.row(f"json-{stem}-encode", "json", f"Encode {name}", "MB/s", "higher", detail)
        try:
            document_path = fetch.fetch_data(name, ctx.manifest["data"][name], ctx.cache, ctx.offline, log)
        except fetch.Unavailable as reason:
            ctx.problems.append(f"{name} is unavailable: {reason}")
            for runtime in ctx.runtimes:
                decode.mark(runtime.id, "skipped", str(reason))
                encode.mark(runtime.id, "skipped", str(reason))
            continue
        original_path, original = document_path, document_path.read_bytes()
        measured, cut = shorten_integers(original)
        if cut:
            # Every runtime gets the same copy with the integers no double holds
            # exactly cut short; the manifest pins what that copy must be.
            pinned = ctx.manifest["data"][name].get("safe_integers", {})
            wanted = {"cut": pinned.get("cut"), "sha256": pinned.get("sha256")}
            found = {"cut": cut, "sha256": hashlib.sha256(measured).hexdigest()}
            if found != wanted:
                reason = f"the copy of {name} with its large integers cut short is {found}, and manifest.json pins {wanted}"
                ctx.problems.append(reason)
                for runtime in ctx.runtimes:
                    decode.mark(runtime.id, "skipped", reason)
                    encode.mark(runtime.id, "skipped", reason)
                continue
            document_path = outputs / f"safe-integers-{name}"
            document_path.write_bytes(measured)
            for row in (decode, encode):
                row.detail = f"{cut} integers above 2^53 − 1 cut to 15 digits; " + row.detail
        document = json.loads(measured)
        size = len(measured)

        def check(runtime: Runtime, outcome: Outcome) -> str | None:
            try:
                produced = json.loads((outputs / f"{runtime.id}-{name}").read_bytes())
            except (OSError, ValueError) as error:
                return f"re-encoded output is not readable JSON: {error}"
            if not json_equal(document, produced):
                return "re-encoded output differs from the input document"
            return None

        measure_program(
            ctx, "json", lambda runtime: [document_path, outputs / f"{runtime.id}-{name}", iterations],
            [Metric(decode, "decode_seconds", megabytes_per_second(iterations)),
             Metric(encode, "encode_seconds", megabytes_per_second(iterations))],
            {"bytes": str(size)}, ctx.settings.reps, ctx.settings.timeout, check)
        if cut:
            ctx.json_strictness[name] = json_strictness(ctx, name, original_path, cut, found["sha256"], outputs)


def json_strictness(ctx: Context, name: str, original: Path, cut: int, measured_sha256: str, outputs: Path) -> dict:
    """Which runtimes take the document as published, large integers and all.
    This is a note, not a row: nothing here is timed, ranked or counted as a
    failure. A runtime may refuse an integer it cannot hold exactly, or read
    it as the nearest double; both are defensible."""
    accepts, rejects = [], {}
    for runtime in ctx.runtimes:
        script = find_program(runtime, ctx.stage, "json")
        if script is None:
            continue
        outcome = run_program(runtime, script, [original, outputs / f"{runtime.id}-original-{name}", 1],
                              ctx.settings.timeout, ctx.stage)
        if outcome.status == "ok":
            accepts.append(runtime.id)
        else:
            rejects[runtime.id] = outcome.reason
    return {"integers": cut, "measured_sha256": measured_sha256, "accepts": accepts, "rejects": rejects}


def group_io(ctx: Context) -> None:
    reps, timeout = ctx.settings.reps, ctx.settings.timeout
    size = 100 * 1024 * 1024
    block = b"0123456789abcdef" * 4096
    digest = hashlib.sha256()
    for _ in range(size // len(block)):
        digest.update(block)
    wanted = digest.hexdigest()
    target = ctx.work / "io.bin"

    def check_file(runtime: Runtime, outcome: Outcome) -> str | None:
        if not target.exists() or target.stat().st_size != size:
            return "the written file does not have 104,857,600 bytes"
        if fetch.sha256_file(target) != wanted:
            return "the written file has the wrong contents"
        target.unlink()
        return None

    detail = f"one call for the whole file; in-script time, median of {plural(reps, 'launch')}"
    write = ctx.row("io-write", "io", "Write a 100 MiB file", "s", "lower", detail)
    read = ctx.row("io-read", "io", "Read a 100 MiB file", "s", "lower", detail)
    measure_program(ctx, "fileio", [target], [Metric(write, "write_seconds"), Metric(read, "read_seconds")],
                    {"bytes": str(size), "same": "true"}, reps, timeout, check_file)
    target.unlink(missing_ok=True)

    directory = ctx.work / "ten-thousand-files"
    directory.mkdir()
    for index in range(10_000):
        (directory / f"file-{index:05d}.txt").touch()
    listing = ctx.row("io-list", "io", "List a 10,000-file directory", "s", "lower",
                      f"time per listing over 20 listings, median of {plural(reps, 'launch')}")
    measure_program(ctx, "listdir", [directory], [Metric(listing, "seconds")], {"entries": "10000"}, reps, timeout)
    shutil.rmtree(directory)

    spawn = ctx.row("io-spawn", "io", "Spawn 200 processes", "s", "lower",
                    f"/bin/true, one at a time; in-script time, median of {plural(reps, 'launch')}")
    measure_program(ctx, "spawn", [], [Metric(spawn, "seconds")], {"ok": "200"}, reps, timeout)


# --------------------------------------------------------------------------
# Upstream Luau benchmark suite

BENCH_IMPORT = re.compile(
    r'local bench = script and require\(script\.Parent\.bench_support\)'
    r'(?:\s*or prequire\("bench_support"\))?(?:\s*or require\("((?:\.\./)+)bench_support"\))?')
BENCH_LINE = re.compile(r"\|><\|(.*?)((?:\|><\|[-+0-9.e]+)+)\|\|_\|\|")


def stage_upstream(ctx: Context, tree: Path, index: dict) -> list[str]:
    """Copy upstream's bench tree into the work directory, ready to run.

    Three mechanical changes make the programs portable across runtimes and
    are applied for every runtime alike: each file is staged as `.luau`
    (Fino runs a `.lua` entry as a module, not a script), the three-way
    `script and require(script.Parent.bench_support) or ...` import becomes a
    plain relative `require` (some runtimes define a `script` global), and
    bench_support itself is the scoreboard's stand-in so the run count is
    under the harness's control. Returns the staged programs, as upstream
    paths."""
    root = ctx.work / "luau-bench"
    kept = set(index["kept"])
    resource_dirs = {str(Path(path).parent) for path in kept if path.endswith("/bench_resource_directory")}
    programs = []
    for path in sorted(kept):
        if not path.endswith((".lua", ".luau")) or path == "bench/bench_support.lua":
            continue
        source = (tree / path).read_text(encoding="utf-8", errors="surrogateescape")
        depth = len(Path(path).parts) - 2
        relative = "../" * depth if depth else "./"
        source, imports = BENCH_IMPORT.subn(f'local bench = require("{relative}bench_support")', source)
        destination = (root / path).with_suffix(".luau")
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(source, encoding="utf-8", errors="surrogateescape")
        in_suite = path.startswith(tuple(directory + "/" for directory in fetch.UPSTREAM_BENCH_DIRS))
        if in_suite and imports and str(Path(path).parent) not in resource_dirs:
            programs.append(path)
    shim = (SUPPORT / "bench_support.luau").read_text().replace("__RUNS__", str(ctx.settings.bench_inner_runs))
    (root / "bench" / "bench_support.luau").write_text(shim)
    return programs


def group_upstream(ctx: Context) -> None:
    settings = ctx.settings
    spec = ctx.manifest["data"]["luau-bench"]
    row = ctx.row("vm-luau-bench", "vm", "Luau benchmark suite", "s", "lower", "")
    suite_runtimes = [runtime for runtime in ctx.runtimes if runtime.family == "luau"]
    for runtime in ctx.runtimes:
        if runtime not in suite_runtimes:
            row.mark(runtime.id, "unsupported", "the suite is Luau source")
    try:
        tree, index = fetch.fetch_upstream_bench(spec, ctx.manifest["held_back"], ctx.cache, ctx.offline, log)
    except fetch.Unavailable as reason:
        ctx.problems.append(f"the Luau benchmark suite is unavailable: {reason}")
        for runtime in suite_runtimes:
            row.mark(runtime.id, "skipped", str(reason))
        return
    programs = stage_upstream(ctx, tree, index)
    if ctx.upstream_filter:
        programs = [path for path in programs if re.search(ctx.upstream_filter, path)]
    root = ctx.work / "luau-bench" / "bench"
    log(f"luau-bench: {len(programs)} programs, {index['held_back']} files held back,"
        f" {settings.bench_launches} launches x {settings.bench_inner_runs} runs")

    # samples[program][runtime][description] -> [ms, ...]; failures[program][runtime] -> reason
    samples: dict[str, dict[str, dict[str, list[float]]]] = {path: {} for path in programs}
    failures: dict[str, dict[str, dict]] = {path: {} for path in programs}
    for number, path in enumerate(programs):
        script = (root.parent / path).with_suffix(".luau")
        for launch in range(settings.bench_launches):
            for runtime in rotated(suite_runtimes, number + launch):
                if runtime.id in failures[path]:
                    continue
                with ctx.load.watch([row], runtime.id):
                    outcome = run_program(runtime, script, [], settings.bench_timeout, root)
                found = BENCH_LINE.findall(outcome.output) if outcome.status == "ok" else []
                if outcome.status == "ok" and not found:
                    outcome = Outcome("failed", f"no benchmark result in the output ({tail(outcome.output, 120)})")
                if outcome.status != "ok":
                    failures[path][runtime.id] = {"status": outcome.status, "reason": outcome.reason}
                    samples[path].pop(runtime.id, None)
                    continue
                per_runtime = samples[path].setdefault(runtime.id, {})
                for description, times in found:
                    per_runtime.setdefault(description, []).extend(float(t) / 1000 for t in times.split("|><|")[1:])
    summarize_upstream(ctx, row, programs, suite_runtimes, samples, failures, index["held_back"])


SUITE_ROW = "luau-bench:"  # prefix of a suite program in an expected-failure entry


def removed_programs(known: list[dict], runtimes: list[Runtime], programs: list[str], failures: dict) -> dict:
    """The programs left out of the mean, each with the runtimes that cause it.

    A program is left out, for every runtime alike, only when a pinned
    runtime failed it in this run with the failure the manifest lists for
    that runtime: a `failed` entry whose `match` is found in the reason. That
    is a program the rival cannot run at all, and comparing the others on it
    would say nothing about the rival.

    Nothing else removes a program. A timeout does not, listed or not: the
    runtime that timed out simply has no mean. A Fino column never does,
    whatever the manifest says about the baseline. A listed failure that did
    not happen does not either; `summarize_upstream` reports that entry as
    stale.
    """
    removed: dict[str, list[dict]] = {}
    for path in programs:
        for runtime in runtimes:
            failure = failures.get(path, {}).get(runtime.id)
            if runtime.role == "fino" or failure is None or failure["status"] != "failed":
                continue
            entry = expectation_for(known, SUITE_ROW + path, runtime)
            if entry is not None and expectation_matches(entry, failure["status"], failure["reason"]):
                removed.setdefault(path, []).append({"runtime": runtime.id, "known": entry["reason"],
                                                     "reason": failure["reason"]})
    return removed


def suite_summary(ids: list[str], reference: str | None, programs: list[str], samples: dict, failures: dict,
                  not_compared: set[str]) -> dict:
    """Turn per-program samples into the suite cells and the per-benchmark table.

    `samples[program][runtime][benchmark]` is a list of seconds for a runtime
    that completed the program; `failures[program][runtime]` is
    `{"status": "failed" | "timeout", "reason": ...}` for one that did not.

    - A program "runs standalone" unless the stock `luau` CLI fails it. A
      timeout of the reference is not evidence that the program needs a
      harness, so such a program stays in and the reference has a timeout.
      Without the reference, a program is dropped only when every runtime
      failed it and none merely timed out.
    - `not_compared` holds the standalone programs that `removed_programs`
      takes out. They are run and reported, and left out of the mean for
      every runtime alike.

    A runtime is ranked only if it completed every compared program, with the
    same benchmarks as the reference. Its cell is then the geometric mean of
    its per-benchmark medians over all compared benchmarks, so every ranked
    column is a mean over the same set. A runtime that failed or timed out
    on any compared program gets no mean: its cell says how many programs it
    did not complete. Failing can therefore never improve a column's place.
    """
    standalone, not_standalone = [], {}
    for path in programs:
        outcomes = failures.get(path, {})
        if reference is not None:
            dropped = outcomes.get(reference, {}).get("status") == "failed"
            why = outcomes.get(reference, {}).get("reason", "")
        else:
            dropped = bool(ids) and all(outcomes.get(rid, {}).get("status") == "failed" for rid in ids)
            why = "every runtime failed it"
        if dropped:
            not_standalone[path] = why
        else:
            standalone.append(path)
    compared = [path for path in standalone if path not in not_compared]

    benchmarks = []  # one entry per (program, benchmark name)
    failed: dict[str, dict[str, dict]] = {rid: {} for rid in ids}
    for path in standalone:
        done = {rid: per for rid, per in samples.get(path, {}).items() if rid in ids and rid not in failures.get(path, {})}
        if reference in done:
            names = sorted(done[reference])
        else:
            names = sorted({name for per_runtime in done.values() for name in per_runtime})
        for rid in ids:
            if rid in failures.get(path, {}):
                failed[rid][path] = dict(failures[path][rid])
            elif rid not in done:
                failed[rid][path] = {"status": "failed", "reason": "was not run"}
            elif sorted(done[rid]) != names:
                failed[rid][path] = {"status": "failed", "reason": "reported a different set of benchmarks"}
                del done[rid]
        for name in names:
            cells = {rid: summarize(done[rid][name]) for rid in ids if rid in done}
            benchmarks.append({"program": path, "name": name, "compared": path in compared, "cells": cells})

    in_mean = [entry for entry in benchmarks if entry["compared"]]
    cells = {}
    for rid in ids:
        missed = [path for path in compared if path in failed[rid]]
        counts = {"programs_compared": len(compared), "programs_missed": len(missed),
                  "programs_passed": len(standalone) - len(failed[rid]), "programs_failed": len(failed[rid])}
        if missed:
            timeouts = sum(1 for path in missed if failed[rid][path]["status"] == "timeout")
            parts = [text for text in (f"{timeouts} timed out" if timeouts else "",
                                       f"{len(missed) - timeouts} failed" if len(missed) - timeouts else "") if text]
            listed = ", ".join(missed[:5]) + (" ..." if len(missed) > 5 else "")
            cells[rid] = {"status": "timeout" if timeouts == len(missed) else "failed",
                          "reason": f"did not complete {len(missed)} of the {len(compared)} compared programs"
                                    f" ({', '.join(parts)}), so it has no mean: {listed}",
                          "missed": missed, **counts}
        elif not in_mean:
            cells[rid] = {"status": "skipped", "reason": "no program to compare", **counts}
        else:
            def geomean(key: str) -> float:
                return math.exp(sum(math.log(max(entry["cells"][rid][key], 1e-9)) for entry in in_mean) / len(in_mean))
            cells[rid] = {"status": "ok", "n": min(entry["cells"][rid]["n"] for entry in in_mean),
                          "median": geomean("median"), "low": geomean("low"), "high": geomean("high"),
                          "min": geomean("min"), "max": geomean("max"), **counts}
    return {"standalone": standalone, "not_standalone": not_standalone, "compared": compared,
            "not_compared": [path for path in standalone if path in not_compared],
            "benchmarks": benchmarks, "benchmarks_in_mean": len(in_mean), "failed": failed, "cells": cells}


def summarize_upstream(ctx: Context, row: Row, programs: list[str], suite_runtimes: list[Runtime],
                       samples: dict, failures: dict, held_back: int) -> None:
    """Fill the suite row and the page's per-program tables from the samples,
    and report every failure the manifest does not list as known."""
    ids = [runtime.id for runtime in suite_runtimes]
    reference = "luau" if "luau" in ids else None
    known = [entry for entry in ctx.manifest.get("expected_failures", []) if entry["row"].startswith(SUITE_ROW)]
    removed = removed_programs(known, suite_runtimes, programs, failures)
    summary = suite_summary(ids, reference, programs, samples, failures, set(removed))
    if reference is None:
        ctx.notes.append("The stock luau CLI was not in this run, so the programs that run standalone were taken to"
                         " be those at least one runtime did not fail.")

    row.detail = (f"geometric mean over {summary['benchmarks_in_mean']} benchmarks from the {len(summary['compared'])}"
                  f" compared programs; {plural(ctx.settings.bench_launches, 'launch')} of"
                  f" {plural(ctx.settings.bench_inner_runs, 'run')} each")

    # Judge every standalone program against the manifest, runtime by runtime.
    for runtime in suite_runtimes:
        failed = summary["failed"][runtime.id]
        for path in summary["standalone"]:
            entry = expectation_for(known, SUITE_ROW + path, runtime)
            failure = failed.get(path)
            if failure is None:
                if entry is not None:
                    ctx.problems.append(f"{SUITE_ROW}{path} / {runtime.id}: manifest.json lists a known failure here"
                                        f" ({entry['reason']}), but it did not happen; remove the entry")
                continue
            judge_expectation(failure, entry)
            # A failure on a compared program is reported through the suite cell below.
            if path in removed and is_unexpected(failure):
                ctx.problems.append(f"{SUITE_ROW}{path} / {runtime.id}: {failure['status']}: {failure['reason']}")
        cell = summary["cells"][runtime.id]
        missed = cell.pop("missed", [])
        if missed and all("expected" in failed[path] for path in missed):
            # Every program this runtime missed is a listed timeout (or, for the
            # baseline, a listed failure): it has no mean, and that is known.
            cell["expected"] = "; ".join(sorted({failed[path]["expected"] for path in missed}))
        row.cells[runtime.id] = cell
    not_compared = [{"program": path, "causes": removed[path]} for path in summary["not_compared"]]
    ctx.upstream = {
        "tag": "0.748", "source": ctx.manifest["data"]["luau-bench"]["url"],
        "directories": list(fetch.UPSTREAM_BENCH_DIRS),
        "held_back_files": held_back, "programs_found": len(programs),
        "programs_standalone": len(summary["standalone"]), "programs_compared": len(summary["compared"]),
        "not_compared": not_compared,
        "benchmarks": len(summary["benchmarks"]), "benchmarks_in_mean": summary["benchmarks_in_mean"],
        "launches": ctx.settings.bench_launches, "inner_runs": ctx.settings.bench_inner_runs,
        "reference": reference, "runtimes": ids, "not_standalone": summary["not_standalone"],
        "failed": summary["failed"], "results": summary["benchmarks"],
    }


# --------------------------------------------------------------------------
# Machine


def machine_info() -> dict:
    info = {"kernel": platform.release(), "system": platform.platform(), "architecture": platform.machine(),
            "cores": os.cpu_count(), "load_average_at_start": list(os.getloadavg()), "python": platform.python_version()}
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                info["cpu"] = line.split(":", 1)[1].strip()
                break
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal"):
                info["memory_bytes"] = int(line.split()[1]) * 1024
                break
    except OSError:
        pass
    for tool, flag in (("hyperfine", "--version"), ("wrk", "-v")):
        path = shutil.which(tool)
        if path:
            out = subprocess.run([path, flag], capture_output=True, text=True)
            info[tool] = first_line(out.stdout + out.stderr)
    return info


# --------------------------------------------------------------------------
# Main


def parse_args(argv: list[str]):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--fino", action="append", default=[], metavar="LABEL=PATH",
                        help="a Fino binary to measure; repeat to compare builds")
    parser.add_argument("--baseline", metavar="LABEL",
                        help="the --fino column that is a reference build, not the build under test; only this"
                             " column gets the known failures manifest.json lists for `baseline-fino`")
    parser.add_argument("--out", type=Path, default=HERE / "out", help="directory for results.json and index.html")
    parser.add_argument("--cache", type=Path, default=HERE / ".cache", help="where downloads are kept between runs")
    parser.add_argument("--quick", action="store_true", help="smoke test: one short run per cell")
    parser.add_argument("--only", metavar="GROUPS", help="comma-separated groups: " + ",".join(g[0] for g in GROUPS))
    parser.add_argument("--runtimes", metavar="IDS", help="comma-separated pinned runtimes to include (default: all)")
    parser.add_argument("--offline", action="store_true", help="use the cache only; never download")
    parser.add_argument("--render", type=Path, metavar="RESULTS", help="only rebuild index.html from a results.json")
    parser.add_argument("--keep-work", action="store_true", help="keep the scratch directory (logs, staged programs)")
    parser.add_argument("--upstream-filter", metavar="REGEX", help="only run upstream bench programs whose path matches")
    tuning = parser.add_argument_group("run counts and durations (defaults: the full run; --quick lowers them)")
    tuning.add_argument("--reps", type=int, help="launches per cell for single-program rows")
    tuning.add_argument("--start-rounds", type=int)
    tuning.add_argument("--start-runs", type=int)
    tuning.add_argument("--start-warmup", type=int)
    tuning.add_argument("--http-seconds", type=int)
    tuning.add_argument("--http-warmup-seconds", type=int)
    tuning.add_argument("--http-runs", type=int)
    tuning.add_argument("--http-connections", type=lambda text: [int(part) for part in text.split(",")])
    tuning.add_argument("--task-reps", type=int)
    tuning.add_argument("--task-timeout", type=float)
    tuning.add_argument("--timeout", type=float)
    tuning.add_argument("--bench-launches", type=int)
    tuning.add_argument("--bench-inner-runs", type=int)
    tuning.add_argument("--bench-timeout", type=float)
    tuning.add_argument("--json-iterations", type=int)
    args = parser.parse_args(argv)
    labelled = []
    for item in args.fino:
        label, separator, path = item.partition("=")
        if not separator or not re.fullmatch(r"[A-Za-z0-9._-]+", label):
            parser.error(f"--fino wants LABEL=PATH with a label of letters, digits, '.', '_' or '-': {item!r}")
        labelled.append((label, path))
    if len({label for label, _ in labelled}) != len(labelled):
        parser.error("--fino labels must be distinct")
    args.fino = labelled
    return args


def build_settings(args) -> Settings:
    settings = Settings.smoke() if args.quick else Settings.full()
    for name in vars(settings):
        override = getattr(args, name, None)
        if name != "quick" and override is not None:
            setattr(settings, name, override)
    return settings


def changed_binaries(runtimes: list[Runtime]) -> list[str]:
    """The Fino binaries that are not the file they were when the run started.
    A build that replaces one during the run would leave a column that mixes
    two builds; that is a problem, not a result."""
    changed = []
    for runtime in runtimes:
        if runtime.role != "fino" or "binary_sha256" not in runtime.info:
            continue
        try:
            same = fetch.sha256_file(runtime.binary) == runtime.info["binary_sha256"]
        except OSError:
            same = False
        if not same:
            changed.append(f"{runtime.id}: {runtime.info['source']['path']} changed during the run, so its column mixes"
                           " two builds; measure again with a binary that stays put")
    return changed


def stage_programs(work: Path, described: list[dict]) -> Path:
    """Copy the programs into the work directory, with a `.luaurc` that holds
    the aliases the runtimes need, and return the copy."""
    SCRUB.extend([str(work) + "/", str(HERE) + "/"])
    stage = work / "programs"
    shutil.copytree(PROGRAMS, stage)
    aliases = {}
    for entry in described:
        aliases.update(entry.get("aliases", {}))
    (stage / ".luaurc").write_text(json.dumps({"aliases": aliases}, indent=2))
    return stage


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    if args.render:
        results = json.loads(args.render.read_text())
        if results.get("schema") != RESULTS_SCHEMA:
            log(f"{args.render} has schema {results.get('schema')}; this version reads schema {RESULTS_SCHEMA}."
                " Measure again to get a page.")
            return 2
        args.out.mkdir(parents=True, exist_ok=True)
        (args.out / "index.html").write_text(page.render(results))
        log(f"wrote {args.out / 'index.html'}")
        return 0

    settings = build_settings(args)
    manifest = json.loads(MANIFEST.read_text())
    selected = args.only.split(",") if args.only else [group[0] for group in GROUPS]
    unknown = set(selected) - {group[0] for group in GROUPS}
    if unknown:
        log(f"unknown group(s): {', '.join(sorted(unknown))}")
        return 2
    unknown = set(args.runtimes.split(",") if args.runtimes else []) - set(manifest["runtimes"])
    if unknown:
        log(f"unknown runtime(s): {', '.join(sorted(unknown))}")
        return 2
    if args.baseline is not None and args.baseline not in [label for label, _ in args.fino]:
        log(f"--baseline {args.baseline}: no --fino column has that label")
        return 2
    wrong = manifest_problems(manifest)
    if wrong:
        for line in wrong:
            log(f"manifest.json: {line}")
        return 2
    # Leave through the `finally` blocks when asked to stop, so that partial
    # downloads, the work directory and running servers are cleaned up.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    machine = machine_info()
    started = datetime.datetime.now(datetime.timezone.utc)
    _, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    limit = 65536 if hard == resource.RLIM_INFINITY else min(hard, 65536)
    resource.setrlimit(resource.RLIMIT_NOFILE, (limit, hard))

    cache = args.cache.resolve()
    stale = fetch.clean_stale(cache)
    if stale:
        log(f"removed {plural(stale, 'leftover')} of an interrupted run from the cache")
    runtimes, described = resolve_runtimes(manifest, args, cache)
    if not runtimes:
        log("no runtime is present; nothing to measure")
        return 1
    if not any(runtime.role == "fino" for runtime in runtimes):
        log("no --fino binary given: the scoreboard will have no Fino column")

    args.out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="work-", dir=args.out.resolve()))
    try:
        stage = stage_programs(work, described)
        ctx = Context(settings, runtimes, manifest, cache, work, stage, args.offline)
        ctx.upstream_filter = args.upstream_filter
        ctx.unsupported = json.loads((PROGRAMS / "unsupported.json").read_text())
        for runtime in runtimes:
            # Ask each runtime which language version it embeds.
            script = find_program(runtime, stage, "probe")
            if script is not None:
                probe = run_program(runtime, script, [], settings.timeout, stage)
                runtime.info["embeds"] = probe.values.get("version", "").replace("_", " ")
        runners = {"start": group_start, "http": group_http, "tasks": group_tasks, "vm": group_vm,
                   "json": group_json, "io": group_io}
        for group_id, title, _ in GROUPS:
            if group_id in selected:
                log(f"group {group_id}: {title}")
                group_began = time.monotonic()
                try:
                    runners[group_id](ctx)
                except Exception as error:  # keep the groups already measured
                    traceback.print_exc()
                    ctx.problems.append(f"group {group_id} stopped early: {type(error).__name__}: {error}")
                log(f"group {group_id} took {time.monotonic() - group_began:.0f} s")
    finally:
        if not args.keep_work:
            shutil.rmtree(work, ignore_errors=True)

    expectations = manifest.get("expected_failures", [])
    rows = [row.finish(runtimes, expectations) for row in ctx.rows]
    by_id = {runtime.id: runtime for runtime in runtimes}
    failures = []
    problem_cells = []  # the problems that are one cell, for known_main.py
    busy_cells = 0
    others_max = None
    for row in rows:
        for runtime_id, cell in row["cells"].items():
            problem = cell_problem(cell, by_id.get(runtime_id))
            if problem:
                failures.append(f"{row['id']} / {runtime_id}: {problem}")
                problem_cells.append({"row": row["id"], "runtime": runtime_id, "status": cell["status"],
                                      "problem": problem})
            load = cell.get("load", {})
            busy_cells += bool(load.get("busy"))
            if load.get("others_cores") is not None:
                others_max = max(others_max or 0.0, load["others_cores"])
    failures.extend(ctx.problems)
    failures.extend(changed_binaries(runtimes))
    ctx.load.sample()
    cores = os.cpu_count() or 1
    machine.update(load_average_at_end=list(os.getloadavg()), load_average_max=ctx.load.load_average_max,
                   load_samples=ctx.load.samples, others_cores_max=others_max, busy_cells=busy_cells,
                   busy_share=BUSY_SHARE,
                   busy=busy_cells > 0 or ctx.load.load_average_max > cores)
    finished = datetime.datetime.now(datetime.timezone.utc)
    results = {
        "schema": RESULTS_SCHEMA,
        "generated_at": finished.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "duration_seconds": round((finished - started).total_seconds()),
        "mode": "quick" if settings.quick else "full",
        "settings": vars(settings),
        "groups_run": selected,
        "machine": machine,
        "runtimes": described,
        "groups": [{"id": group_id, "title": title, "about": about} for group_id, title, about in GROUPS
                   if group_id in selected],
        "rows": rows,
        "luau_bench": ctx.upstream,
        "references": manifest["references"],
        "held_back_rule": manifest["held_back"],
        "notes": ctx.notes,
        "task_yields": ctx.task_yields,
        "task_yield_rule": YIELD_RULE,
        "json_strictness": ctx.json_strictness,
        "http_error_limit": HTTP_ERROR_LIMIT,
        "unexpected_failures": failures,
        "problem_cells": problem_cells,
    }
    (args.out / "results.json").write_text(json.dumps(results, indent=1, default=str) + "\n")
    (args.out / "index.html").write_text(page.render(results))
    log(f"wrote {args.out / 'results.json'} and {args.out / 'index.html'}")
    print(page.text_table(results))
    if failures:
        log(f"{plural(len(failures), 'problem')} (failures and timeouts that manifest.json does not list for a pinned"
            " runtime or the baseline, and listed failures that did not happen):")
        for failure in failures:
            log(f"  {failure}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
