"""Run the integration tests of the `fino` command against another runner.

The tests start the runner at the path that Cargo compiled into them, which
holds the binary of the profile they were built with. This puts the runner
under test at that path while they run, then puts the first one back.

Cargo tells a test where Cargo is, and the documentation tests build examples
with it. Set CARGO to the absolute path of the toolchain's Cargo, and
RUSTUP_TOOLCHAIN to its name, because that Cargo runs the `rustc` on PATH.
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys


def artifacts(path):
    """Return the runner that the tests start and each integration test."""
    built, tests = None, []
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") != "compiler-artifact" or not message.get("executable"):
            continue
        target = message["target"]
        if target["kind"] == ["bin"] and target["name"] == "fino":
            # The command's unit tests are a second artifact of the same target.
            if not message["profile"]["test"]:
                built = Path(message["executable"])
        elif target["kind"] == ["test"]:
            package = Path(message["manifest_path"]).parent
            tests.append((target["name"], Path(message["executable"]), package))
    if built is None or not tests:
        raise ValueError(f"expected the fino binary and its integration tests in {path}")
    return built, sorted(tests)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", type=Path, required=True, help="the runner to test")
    parser.add_argument(
        "--artifacts", type=Path, required=True,
        help="the output of `cargo test --no-run --message-format=json` with the runner's features",
    )
    parser.add_argument(
        "options", nargs="*", help="options for each test binary, such as `-- --test-threads=1`",
    )
    arguments = parser.parse_args()
    if not os.path.isabs(os.environ.get("CARGO", "")):
        parser.error("set CARGO to the absolute path of Cargo, as `rustup which cargo` prints it")
    built, tests = artifacts(arguments.artifacts)
    saved = built.with_name(built.name + ".built")
    failed = []
    os.replace(built, saved)
    try:
        shutil.copy2(arguments.runner, built)
        for name, executable, package in tests:
            print(f"== {name}", flush=True)
            # Cargo runs a test from its package directory and names that directory.
            environment = {**os.environ, "CARGO_MANIFEST_DIR": str(package)}
            command = [executable, *arguments.options]
            if subprocess.run(command, cwd=package, env=environment, check=False).returncode:
                failed.append(name)
    finally:
        os.replace(saved, built)
    print(f"{len(tests) - len(failed)} of {len(tests)} test targets passed with {arguments.runner}")
    if failed:
        print("failed: " + " ".join(failed), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
