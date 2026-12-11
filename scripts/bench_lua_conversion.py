"""Measure on-load Lua conversion against already-emitted Luau with a single Fino runner."""

import argparse
from hashlib import file_digest
import json
from pathlib import Path
import platform
import random
import shutil
import statistics
import subprocess
import tempfile
from time import perf_counter

from lua_conversion_compat import FIXTURE, ROCKS, rock_modules, run, stage, write_aot

LAUNCH_PAIRS = 80
HOT_PAIRS = 24
HOT_CALLS = 30_000


def summary(samples):
    ordered = sorted(samples)
    last = len(ordered) - 1
    return {
        "samples": len(ordered),
        "median": statistics.median(ordered),
        "p10": ordered[round(last * 0.1)],
        "p90": ordered[round(last * 0.9)],
    }


def paired_measurement(directories, trial, pairs, rng):
    measurements = {path: [] for path in directories}
    for _ in range(pairs):
        paths = list(directories)
        rng.shuffle(paths)
        for path in paths:
            measurements[path].append(trial(directories[path]))
    differences = [
        on_load - preconverted
        for on_load, preconverted in zip(
            measurements["on_load"], measurements["preconverted"], strict=True
        )
    ]
    return {path: summary(samples) for path, samples in measurements.items()} | {
        "on_load_minus_preconverted": summary(differences)
    }


def measure_cli(runner, directories):
    def launch(directory):
        start = perf_counter()
        output = run(runner, directory, "main.luau", "fr")
        elapsed = (perf_counter() - start) * 1_000
        if output.stdout != "fr:42\n":
            raise ValueError(f"unexpected benchmark output: {output.stdout!r}")
        return elapsed

    def hot_calls(directory):
        output = run(runner, directory, "bench-hot.luau", str(HOT_CALLS))
        elapsed = float(output.stdout)
        if not elapsed > 0:
            raise ValueError(f"invalid elapsed time: {elapsed!r}")
        return elapsed * 1_000_000 / HOT_CALLS

    for directory in directories.values():
        for _ in range(6):
            launch(directory)
        shutil.copyfile(FIXTURE / "bench-hot.luau", directory / "bench-hot.luau")
    rng = random.Random(21)
    return {
        "launch_ms": paired_measurement(directories, launch, LAUNCH_PAIRS, rng),
        "hot_microseconds_per_call": {
            "calls_per_sample": HOT_CALLS,
            **paired_measurement(directories, hot_calls, HOT_PAIRS, rng),
        },
    }


def measure_compilation(binary, source, emitted):
    result = subprocess.run(
        [binary, source, emitted], capture_output=True, text=True, check=True, timeout=120
    )
    return {
        name: {key: summary(value) if isinstance(value, list) else value for key, value in data.items()}
        for name, data in json.loads(result.stdout).items()
    }


def benchmark(runner, archives, revision):
    example = runner.parent / "examples" / f"bench_lua_conversion{runner.suffix}"
    if not example.is_file():
        raise ValueError(
            "build the release example and runner with "
            "cargo build --release --locked -p fino --features lua-conversion "
            "--bin fino --example bench_lua_conversion"
        )
    with runner.open("rb") as file:
        runner_sha256 = file_digest(file, "sha256").hexdigest()
    with tempfile.TemporaryDirectory(prefix="fino conversion benchmark ") as temporary:
        root = Path(temporary)
        source = root / "source"
        emitted = root / "emitted"
        stage(source, rock_modules(archives))
        write_aot(runner, source, emitted)
        return {
            "schema_version": 1,
            "revision": revision,
            "platform": platform.platform(),
            "runner_sha256": runner_sha256,
            "fixture_archives_sha256": ROCKS,
            "compilation": measure_compilation(example, source, emitted),
            "cli": measure_cli(runner, {"preconverted": emitted, "on_load": source}),
        }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runner", type=Path, help="release Fino binary built with lua-conversion")
    parser.add_argument("--archives", type=Path, help="local copies of the two pinned archives")
    parser.add_argument("--revision", help="source revision used to build the runner")
    args = parser.parse_args()
    print(json.dumps(benchmark(args.runner.resolve(), args.archives, args.revision), indent=2))
