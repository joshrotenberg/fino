"""Run the #17 comparison on a codegen-capable release build. Writes fixtures and JSON."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess

CHECKSUM = 1_000_001_000_000
SHAPES = ("direct", "table", "annotated-caller")


def source(shape, probe):
    result_type = "(number, boolean, boolean)" if probe else "number"
    results = "total, before, after" if probe else "total"
    reference = "local compute = kernel"
    if shape == "table":
        reference = "local compute = ({kernel = kernel}).kernel"
    elif shape == "annotated-caller":
        reference = f"""@native
local function run(count: number): {result_type}
    local {results} = kernel(count)
    return {results}
end
local compute = ({{run = run}}).run"""
    return f"""--!strict
-- fino: script
{'local probe = native_probe' if probe else ''}
@native
local function kernel(count: number): {result_type}
    {'local before = probe()' if probe else ''}
    local total = 0
    for i = 1, count do
        total += i * 2
    end
    return total{', before, probe()' if probe else ''}
end

{reference}
for sample = 1, 12 do
    local start = os.clock()
    local {results} = compute(1000000)
    local elapsed = os.clock() - start
    assert(total == {CHECKSUM})
    print(sample, total, elapsed * 1000{', before, after' if probe else ''})
end
"""


def run_case(argv, probe):
    result = subprocess.run(argv, text=True, capture_output=True, check=True, timeout=30)
    lines = result.stdout.splitlines()
    if result.stderr or len(lines) != 12:
        raise ValueError(f"unexpected output from {argv}: {result}")
    samples, frames = [], set()
    for i, line in enumerate(lines, 1):
        row = line.split("\t")
        if len(row) != (5 if probe else 3) or int(row[0]) != i or int(row[1]) != CHECKSUM:
            raise ValueError(f"invalid sample: {line}")
        if probe:
            if row[3] != row[4] or row[3] not in ("false", "true"):
                raise ValueError(f"unexpected VM frame pair: {line}")
            frames.add(row[3] == "true")
        elapsed = float(row[2])
        if not math.isfinite(elapsed) or elapsed <= 0:
            raise ValueError(f"invalid elapsed time: {line}")
        if i > 3:
            samples.append(elapsed)
    if probe and len(frames) != 1:
        raise ValueError(f"execution mode changed between calls: {frames}")
    return statistics.median(samples), next(iter(frames), None)


def benchmark(opts):
    # Preserve previous measurements and never replace files in an existing directory.
    opts.out.mkdir(parents=True, exist_ok=False)
    cases = {}
    expected_table_frames = {}
    digests = {}
    for shape in SHAPES:
        for probe in (False, True):
            path = opts.out / f"{shape}{'-probe' if probe else ''}.luau"
            path.write_text(source(shape, probe))
            digests[path.name] = hashlib.sha256(path.read_bytes()).hexdigest()
            if opts.compiler:
                dump = subprocess.run([opts.compiler, "--text", "-O1", "-g1", "-t1", path],
                                      check=True, text=True, capture_output=True, timeout=30)
                path.with_suffix(".bytecode.txt").write_text(dump.stdout)
            if not probe:
                cases[f"cli/{shape}"] = ([opts.fino, path], False)
            elif shape == "table":
                for jit in ("off", "on"):
                    for hook in ("none", "noop", "fino"):
                        label = f"vm/table/{jit}/{hook}"
                        cases[label] = ([opts.probe, path, jit, hook], True)
                        expected_table_frames[label] = jit == "on"
            else:
                cases[f"vm/{shape}/on/fino"] = ([opts.probe, path, "on", "fino"], True)
    report = {name: {"process_medians_ms": []} for name in cases}
    labels = list(cases)
    for round_index in range(7):
        # Rotate the starting condition. Each measurement gets a fresh process and VM.
        offset = round_index * 3 % len(labels)
        for label in labels[offset:] + labels[:offset]:
            ms, native = run_case(*cases[label])
            if label in expected_table_frames and native != expected_table_frames[label]:
                raise ValueError(
                    f"{label}: expected native frame {expected_table_frames[label]}, observed {native}"
                )
            row = report[label]
            if native is not None:
                if "native_before_and_after" in row and row["native_before_and_after"] != native:
                    raise ValueError(f"{label}: execution mode changed between processes")
                row["native_before_and_after"] = native
            row["process_medians_ms"].append(ms)
    for row in report.values():
        row["median_ms"] = statistics.median(row["process_medians_ms"])
    binaries = {"fino": opts.fino, "probe": opts.probe}
    if opts.compiler:
        binaries["luau-compile"] = opts.compiler
    result = {
        "iterations_per_call": 1_000_000,
        "checksum": CHECKSUM,
        "calls_per_process": 12,
        "warmup_calls": 3,
        "source_sha256": digests,
        "binary_sha256": {name: hashlib.sha256(path.read_bytes()).hexdigest()
                          for name, path in binaries.items()},
        "cases": report,
    }
    (opts.out / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    for name, row in report.items():
        print(name, f'{row["median_ms"]:.3f} ms', row.get("native_before_and_after", "CLI"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for opt in ("fino", "probe", "out"):
        parser.add_argument("--" + opt, type=Path, required=True)
    parser.add_argument("--compiler", type=Path, help="optional upstream Luau 0.748 luau-compile")
    opts = parser.parse_args()
    opts.fino = opts.fino.resolve(strict=True)
    opts.probe = opts.probe.resolve(strict=True)
    if opts.compiler:
        opts.compiler = opts.compiler.resolve(strict=True)
    benchmark(opts)
