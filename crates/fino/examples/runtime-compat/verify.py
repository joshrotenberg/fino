"""Run the filesystem and subprocess fixtures against the pinned releases."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
VERSIONS = {"lune": "lune 0.11.2", "lute": "1.0.0"}
FILESYSTEM = "filesystem: read, binary, list, recursive selection, missing file"
MUTATION = "filesystem mutation: mkdir, write, replace, metadata, remove"
CAPTURE = "process capture: argv, cwd, env overlay, stdout, stderr, exit status"
INPUT = "process stdin: one-shot input"
EXPECTED = {
    "fino": [FILESYSTEM, CAPTURE, INPUT, "process deadline: Fino timeout reported"],
    "lune": [FILESYSTEM, MUTATION, CAPTURE, INPUT, "process handle: read, write, close, wait"],
    "lute": [FILESYSTEM, MUTATION, CAPTURE],
}


def executable(name):
    found = shutil.which(name)
    if found is None:
        raise argparse.ArgumentTypeError(f"executable not found: {name}")
    return Path(found).absolute()


def run(argv, **options):
    result = subprocess.run(argv, capture_output=True, text=True, timeout=15, **options)
    if result.returncode:
        raise SystemExit(
            f"{subprocess.list2cmdline(list(map(str, argv)))} exited {result.returncode}\n"
            f"{result.stdout}{result.stderr}"
        )
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in EXPECTED:
        parser.add_argument(f"--{name}", required=True, type=executable, metavar="EXECUTABLE")
    args = parser.parse_args()
    for name, expected in VERSIONS.items():
        actual = run([getattr(args, name), "--version"]).stdout.strip()
        if actual != expected:
            parser.error(f"expected {name} version {expected!r}, got {actual!r}")

    with tempfile.TemporaryDirectory(prefix="fino-runtime-compat-") as temporary:
        scratch = Path(temporary).resolve()
        root = scratch / "files"
        (root / "nested").mkdir(parents=True)
        (root / "with space.txt").write_bytes(b"first\r\nsecond\n")
        (root / "binary.bin").write_bytes(b"\x00\xff\n")
        (root / "nested" / "inner.txt").write_text("nested\n")
        (scratch / "cwd.txt").write_text("cwd fixture\n")
        env = {**os.environ, "FINO_COMPAT_OVERLAY": "parent value", "FINO_COMPAT_PARENT": "inherited"}
        for name, expected in EXPECTED.items():
            runner = getattr(args, name)
            command = [runner] if name == "fino" else [runner, "run"]
            result = run(
                [*command, HERE / f"{name}.luau", root, scratch, sys.executable, HERE / "child.py"],
                env=env,
            )
            actual = result.stdout.splitlines()
            if actual != expected or result.stderr:
                raise SystemExit(
                    f"{name}: expected {expected!r}, got {actual!r}\nstderr: {result.stderr}"
                )
            if (scratch / "mutation").exists():
                raise SystemExit(f"{name}: mutation fixture did not remove its directory")
            print(f"{name}: {len(actual)} probes passed")


if __name__ == "__main__":
    main()
