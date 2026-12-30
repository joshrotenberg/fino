#!/usr/bin/env python3
"""Build the Fino scoreboard: one table of Luau runtimes, measured head to head.

    python3 bench/scoreboard/scoreboard.py --fino main=target/release/fino

downloads the runtimes pinned in manifest.json, runs every row for every
runtime and writes results.json and a self-contained index.html.
See README.md next to this file for how rows are defined.
"""

from __future__ import annotations

import argparse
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
import time
import traceback
from dataclasses import dataclass, field
from pathlib import Path

import fetch
import page

HERE = Path(__file__).resolve().parent
PROGRAMS = HERE / "programs"
SUPPORT = HERE / "support"
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
KEY_VALUE = re.compile(r"(?<!\S)([a-z_]+)=(\S+)")

GROUPS = [
    ("start", "Start", "A script that prints one line, started cold 200 times."),
    ("http", "HTTP", "TechEmpower plaintext and JSON responses under wrk, two client threads, every response checked."),
    ("tasks", "Tasks", "Spawn N tasks that each yield to the scheduler twice."),
    ("vm", "VM", "CPU-bound Luau: three micro loops and upstream Luau's own benchmark suite."),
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
            task_reps=1, task_timeout=20.0, timeout=60.0,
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
        runtimes.append(Runtime(entry["id"], "Fino", label, "fino", "luau", binary, ["{bin}", "{script}"],
                                ["fino", "luau"], info=entry))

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


def run_program(runtime: Runtime, script: Path, args: list, timeout: float, cwd: Path) -> Outcome:
    """Run one program to completion; parse `key=value` tokens from its output."""
    started = time.perf_counter()
    process = subprocess.Popen(runtime.argv(script, args), cwd=cwd, env=child_env(runtime), stdin=subprocess.DEVNULL,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
    try:
        raw, _ = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        kill_group(process)
        process.communicate()
        return Outcome("timeout", f"no result within {timeout:g} s", wall=timeout)
    wall = time.perf_counter() - started
    output = ANSI.sub("", raw.decode("utf-8", "replace"))
    if process.returncode != 0:
        return Outcome("failed", f"exit {process.returncode}: {tail(output)}", wall, output=output)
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

    def add(self, runtime_id: str, value: float, **extra: float) -> None:
        self.samples.setdefault(runtime_id, []).append(value)
        for name, number in extra.items():
            self.extra.setdefault(runtime_id, {}).setdefault(name, []).append(number)

    def mark(self, runtime_id: str, status: str, reason: str) -> None:
        self.cells[runtime_id] = {"status": status, "reason": reason}
        self.samples.pop(runtime_id, None)

    def stopped(self, runtime_id: str) -> bool:
        return runtime_id in self.cells

    def finish(self, runtimes: list[Runtime], expectations: list[dict]) -> dict:
        for runtime_id, samples in self.samples.items():
            cell = {"status": "ok", **summarize(samples), "samples": samples}
            for name, numbers in self.extra.get(runtime_id, {}).items():
                cell[name] = statistics.median(numbers)
            self.cells[runtime_id] = cell
        for runtime in runtimes:
            cell = self.cells.setdefault(runtime.id, {"status": "unsupported", "reason": "not measured"})
            expected = expectation_for(expectations, self.id, runtime)
            if expected is not None:
                if cell["status"] in ("failed", "timeout"):
                    cell["expected"] = expected["reason"]
                elif cell["status"] == "ok":
                    cell["unexpected_pass"] = expected["reason"]
        result = {"id": self.id, "group": self.group, "title": self.title, "unit": self.unit, "better": self.better,
                  "detail": self.detail, "cells": self.cells}
        rank(result, runtimes)
        return result


def expectation_for(expectations: list[dict], row_id: str, runtime: Runtime) -> dict | None:
    names = {runtime.id, "fino" if runtime.role == "fino" else runtime.id}
    for entry in expectations:
        if entry["runtime"] in names and fnmatch.fnmatchcase(row_id, entry["row"]):
            return entry
    return None


def rank(row: dict, runtimes: list[Runtime]) -> None:
    """Compute the leader, each cell's distance from it and the noise flags.

    The leader is the best median among Fino and the contenders; reference
    columns are compared with it but cannot lead. `vs_first` is how many
    times worse than the leader a cell is (1.0 for the leader, below 1.0 for
    a reference column that beats it). Two cells are "within noise" of each
    other when their spreads overlap.
    """
    lower = row["better"] == "lower"
    ok = {rid: cell for rid, cell in row["cells"].items() if cell["status"] == "ok"}
    roles = {runtime.id: runtime.role for runtime in runtimes}

    def best(candidates: list[str]) -> str | None:
        if not candidates:
            return None
        return (min if lower else max)(candidates, key=lambda rid: ok[rid]["median"])

    leader = best([rid for rid in ok if roles.get(rid) in ("fino", "contender")])
    row["leader"] = leader
    row["leader_overall"] = best(list(ok))
    row["within_noise"] = None
    if leader is None:
        return
    first = ok[leader]
    contested = False
    judged = first["n"] >= 2
    for rid, cell in ok.items():
        if first["median"] > 0 and cell["median"] > 0:
            ratio = cell["median"] / first["median"] if lower else first["median"] / cell["median"]
            cell["vs_first"] = ratio
            cell["within_5pct"] = ratio <= 1.05
        if rid == leader:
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
    unsupported: dict = field(default_factory=dict)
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
    return f"{number:,} {noun}" if number == 1 else f"{number:,} {noun}{'es' if noun.endswith('s') else 's'}"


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
                p50_seconds=result["p50_us"] / 1e6, p99_seconds=result["p99_us"] / 1e6,
                socket_errors=float(errors), server_rss_bytes=server.peak_rss() or 0.0)
        return None
    except (OSError, RuntimeError, http.client.HTTPException, subprocess.TimeoutExpired) as error:
        return f"{type(error).__name__}: {error}"
    finally:
        server.stop()


# --------------------------------------------------------------------------
# Tasks, VM micro loops, JSON, files and processes


def group_tasks(ctx: Context) -> None:
    for count, label in ((16_000, "16,000"), (1_000_000, "1,000,000")):
        row = ctx.row(f"tasks-{count}", "tasks", f"Spawn {label} tasks", "s", "lower",
                      f"each task yields twice; in-script time, median of {plural(ctx.settings.task_reps, 'launch')},"
                      f" {ctx.settings.task_timeout:g} s limit")
        measure_program(ctx, "tasks", [count], [Metric(row, "seconds")], {"done": str(count)},
                        ctx.settings.task_reps, ctx.settings.task_timeout)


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
        document = json.loads(document_path.read_bytes())
        size = document_path.stat().st_size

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


def summarize_upstream(ctx: Context, row: Row, programs: list[str], suite_runtimes: list[Runtime],
                       samples: dict, failures: dict, held_back: int) -> None:
    """Turn per-program samples into the suite row and the per-program table.

    A program "runs standalone" when the stock `luau` CLI completes it (when
    that reference is absent: when any runtime does). Only those programs
    count. The suite row is the geometric mean of the per-benchmark medians
    over the benchmarks that every suite runtime completed, so each column
    is a mean over the same set."""
    ids = [runtime.id for runtime in suite_runtimes]
    reference = "luau" if "luau" in ids else None
    standalone, excluded = [], {}
    for path in programs:
        if reference is not None:
            runs = reference in samples[path]
            why = failures[path].get(reference, {}).get("reason", "")
        else:
            runs = bool(samples[path])
            why = "no runtime completed it"
        if runs:
            standalone.append(path)
        else:
            excluded[path] = why

    benchmarks = []  # one entry per (program, description)
    failed: dict[str, dict[str, dict]] = {rid: {} for rid in ids}
    for path in standalone:
        expected = sorted(samples[path][reference]) if reference else sorted(
            {name for per_runtime in samples[path].values() for name in per_runtime})
        for rid in ids:
            if rid in failures[path]:
                failed[rid][path] = failures[path][rid]
            elif rid in samples[path] and sorted(samples[path][rid]) != expected:
                failed[rid][path] = {"status": "failed", "reason": "reported a different set of benchmarks"}
                del samples[path][rid]
        for description in expected:
            cells = {}
            for rid in ids:
                if rid in samples[path] and description in samples[path][rid]:
                    cells[rid] = summarize(samples[path][rid][description])
            benchmarks.append({"program": path, "name": description, "cells": cells})

    common = [entry for entry in benchmarks if all(rid in entry["cells"] for rid in ids)]

    def geomean(rid: str, key: str) -> float:
        return math.exp(sum(math.log(max(entry["cells"][rid][key], 1e-9)) for entry in common) / len(common))

    row.detail = (f"geometric mean over the {len(common)} benchmarks every Luau runtime completed,"
                  f" of {len(benchmarks)} from {len(standalone)} standalone programs;"
                  f" {plural(ctx.settings.bench_launches, 'launch')} of {plural(ctx.settings.bench_inner_runs, 'run')} each")
    for runtime in suite_runtimes:
        rid = runtime.id
        if not common:
            row.mark(rid, "failed" if failed[rid] else "skipped", "no benchmark was completed by every runtime")
            continue
        runs = min(entry["cells"][rid]["n"] for entry in common)
        row.cells[rid] = {"status": "ok", "n": runs, "median": geomean(rid, "median"), "low": geomean(rid, "low"),
                          "high": geomean(rid, "high"), "min": geomean(rid, "min"), "max": geomean(rid, "max"),
                          "programs_passed": len(standalone) - len(failed[rid]), "programs_failed": len(failed[rid])}

    known = [entry for entry in ctx.manifest.get("expected_failures", [])]
    unexpected = {}
    for runtime in suite_runtimes:
        for path, failure in failed[runtime.id].items():
            expected = expectation_for(known, f"luau-bench:{path}", runtime)
            if expected is not None:
                failure["expected"] = expected["reason"]
            elif failure["status"] == "failed":
                unexpected.setdefault(runtime.id, []).append(path)
    for rid, paths in unexpected.items():
        ctx.problems.append(f"{rid} failed {len(paths)} Luau benchmark programs unexpectedly: {', '.join(paths[:5])}"
                            + (" ..." if len(paths) > 5 else ""))
    ctx.upstream = {
        "tag": "0.748", "source": ctx.manifest["data"]["luau-bench"]["url"],
        "directories": list(fetch.UPSTREAM_BENCH_DIRS),
        "held_back_files": held_back, "programs_found": len(programs), "programs_standalone": len(standalone),
        "benchmarks": len(benchmarks), "benchmarks_in_mean": len(common),
        "launches": ctx.settings.bench_launches, "inner_runs": ctx.settings.bench_inner_runs,
        "reference": reference, "runtimes": ids, "not_standalone": excluded,
        "failed": failed, "results": benchmarks,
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


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    if args.render:
        results = json.loads(args.render.read_text())
        args.out.mkdir(parents=True, exist_ok=True)
        (args.out / "index.html").write_text(page.render(results))
        log(f"wrote {args.out / 'index.html'}")
        return 0

    settings = build_settings(args)
    manifest = json.loads((HERE / "manifest.json").read_text())
    machine = machine_info()
    started = datetime.datetime.now(datetime.timezone.utc)
    _, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    limit = 65536 if hard == resource.RLIM_INFINITY else min(hard, 65536)
    resource.setrlimit(resource.RLIMIT_NOFILE, (limit, hard))

    cache = args.cache.resolve()
    runtimes, described = resolve_runtimes(manifest, args, cache)
    if not runtimes:
        log("no runtime is present; nothing to measure")
        return 1
    if not any(runtime.role == "fino" for runtime in runtimes):
        log("no --fino binary given: the scoreboard will have no Fino column")

    args.out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="work-", dir=args.out.resolve()))
    SCRUB.extend([str(work) + "/", str(HERE) + "/"])
    stage = work / "programs"
    shutil.copytree(PROGRAMS, stage)
    aliases = {}
    for entry in described:
        aliases.update(entry.get("aliases", {}))
    (stage / ".luaurc").write_text(json.dumps({"aliases": aliases}, indent=2))

    ctx = Context(settings, runtimes, manifest, cache, work, stage, args.offline)
    ctx.upstream_filter = args.upstream_filter
    ctx.unsupported = json.loads((PROGRAMS / "unsupported.json").read_text())
    for runtime in runtimes:
        # Ask each runtime which language version it embeds.
        script = find_program(runtime, stage, "probe")
        if script is not None:
            probe = run_program(runtime, script, [], settings.timeout, stage)
            runtime.info["embeds"] = probe.values.get("version", "").replace("_", " ")
    selected = args.only.split(",") if args.only else [group[0] for group in GROUPS]
    unknown = set(selected) - {group[0] for group in GROUPS}
    if unknown:
        log(f"unknown group(s): {', '.join(sorted(unknown))}")
        return 2
    runners = {"start": group_start, "http": group_http, "tasks": group_tasks, "vm": group_vm,
               "json": group_json, "io": group_io}
    try:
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
    failures = []
    for row in rows:
        for runtime_id, cell in row["cells"].items():
            if cell["status"] == "failed" and "expected" not in cell:
                failures.append(f"{row['id']} / {runtime_id}: {cell['reason']}")
    failures.extend(ctx.problems)
    finished = datetime.datetime.now(datetime.timezone.utc)
    results = {
        "schema": 1,
        "generated_at": finished.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "duration_seconds": round((finished - started).total_seconds()),
        "mode": "quick" if settings.quick else "full",
        "settings": vars(settings),
        "groups_run": selected,
        "machine": {**machine, "load_average_at_end": list(os.getloadavg())},
        "runtimes": described,
        "groups": [{"id": group_id, "title": title, "about": about} for group_id, title, about in GROUPS
                   if group_id in selected],
        "rows": rows,
        "luau_bench": ctx.upstream,
        "references": manifest["references"],
        "held_back_rule": manifest["held_back"],
        "notes": ctx.notes,
        "unexpected_failures": failures,
    }
    (args.out / "results.json").write_text(json.dumps(results, indent=1, default=str) + "\n")
    (args.out / "index.html").write_text(page.render(results))
    log(f"wrote {args.out / 'results.json'} and {args.out / 'index.html'}")
    print(page.text_table(results))
    if failures:
        log(f"{len(failures)} unexpected failure(s):")
        for failure in failures:
            log(f"  {failure}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
