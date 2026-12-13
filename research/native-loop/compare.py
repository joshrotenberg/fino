"""Compare two release builds with the production interrupt hook enabled in both."""
import argparse
import hashlib
import json
import os
from pathlib import Path
from statistics import median

from bench import CHECKSUM, run_case, source


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def compare(before, after, out):
    suffix = ".exe" if os.name == "nt" else ""
    binaries = {}
    for build, root in (("before", before), ("after", after)):
        binaries[build] = {
            "fino": root / ("fino" + suffix),
            "examples/native_loop_probe": root / "examples" / ("native_loop_probe" + suffix),
        }
    digests = {
        build: {name: sha256(path) for name, path in programs.items()}
        for build, programs in binaries.items()
    }
    for name, digest in digests["before"].items():
        if digest == digests["after"][name]:
            raise ValueError(f"before and after {name} are identical; check the release build directories")
    out.mkdir(parents=True, exist_ok=False)
    fixtures = {}
    for name, shape, probed in [
        ("direct", "direct", False),
        ("table", "table", False),
        ("table-probe", "table", True),
    ]:
        path = out / (name + ".luau")
        path.write_text(source(shape, probed))
        fixtures[name] = path

    cases = {"cli/direct": ("direct", []), "cli/table": ("table", [])}
    for jit in ("off", "on"):
        for scope in ("unbounded", "deadline"):
            args = [jit, "fino"] + (["deadline"] if scope == "deadline" else [])
            cases[f"vm/{jit}/{scope}"] = ("table-probe", args)

    pairs = {name: [] for name in cases}
    names = list(cases)
    for pair in range(8):
        offset = pair % len(names)
        # Rotate cases across rounds and run each case in both build orders equally.
        for name in names[offset:] + names[:offset]:
            fixture, args = cases[name]
            probed = bool(args)
            build_order = ("after", "before") if pair % 2 else ("before", "after")
            measurements = {}
            for build in build_order:
                binary = binaries[build]["examples/native_loop_probe" if probed else "fino"]
                ms, frame = run_case([binary, fixtures[fixture], *args], probed)
                if probed and frame != (args[0] == "on"):
                    raise ValueError(f"{name}/{build}: unexpected native frame {frame}")
                measurements[build] = ms
            pairs[name].append(measurements)

    report = {
        "checksum": CHECKSUM,
        "iterations_per_call": 1_000_000,
        "warmups": 3,
        "timed_calls_per_process": 9,
        "source_sha256": {path.name: sha256(path) for path in fixtures.values()},
        "binary_sha256": digests,
        "process_median_pairs_ms": pairs,
    }
    (out / "comparison.json").write_text(json.dumps(report, indent=2) + "\n")
    for name, rows in pairs.items():
        old = median(r["before"] for r in rows)
        new = median(r["after"] for r in rows)
        delta = median(r["after"] - r["before"] for r in rows)
        print(f"{name}: {old:.3f} -> {new:.3f} ms, paired delta {delta:+.3f} ms")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True, help="baseline Cargo release directory")
    parser.add_argument("--after", type=Path, required=True, help="candidate Cargo release directory")
    parser.add_argument("--out", type=Path, required=True, help="new output directory")
    opts = parser.parse_args()
    compare(opts.before.resolve(strict=True), opts.after.resolve(strict=True), opts.out)
