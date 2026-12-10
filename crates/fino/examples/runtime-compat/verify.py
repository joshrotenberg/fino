"""Run the compatibility fixtures against the pinned releases."""

import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
VERSIONS = {"lune": "lune 0.11.2", "lute": "1.0.0"}
FILESYSTEM = "filesystem: read, binary, list, recursive selection, missing file"
MUTATION = "filesystem mutation: mkdir, write, replace, metadata, remove"
CAPTURE = "process capture: argv, cwd, env overlay, stdout, stderr, exit status"
INPUT = "process stdin: one-shot input"
LIVE = "process handle: read, write, close, wait"
EXPECTED = {
    "fino": [FILESYSTEM, CAPTURE, INPUT, "process deadline: Fino timeout reported", LIVE],
    "lune": [FILESYSTEM, MUTATION, CAPTURE, INPUT, LIVE],
    "lute": [FILESYSTEM, MUTATION, CAPTURE],
}
MKDIR = {
    "fino": "ok error error ok ok error error error",
    "lune": "ok ok ok ok ok error error error",
    "lute": "ok error error ok ok error ok error",
}
ASYNC = [
    "scheduler: immediate spawn, deferred callback, timer, cancellation",
    "http: loopback POST, bytes, headers, non-success response, server close",
]
FINO_SCHEDULER = [
    "spawn", "body", "defer", "timer", "cancel scope",
    "second timer", "second timer again", "second done",
]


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


def expect(name, result, expected):
    actual = result.stdout.splitlines()
    if actual != expected or result.stderr:
        raise SystemExit(f"{name}: expected {expected!r}, got {actual!r}\nstderr: {result.stderr}")


def check_paths(fino, lune, lute, scratch):
    (scratch / "existing").mkdir()
    (scratch / "path-compat.txt").write_bytes(b"control")
    lune_result = run([lune, "run", HERE / "lune-paths.luau"], cwd=scratch)
    if json.loads(lune_result.stdout) != {
        "direct": "control", "dotted": "control", "hasPath": False, "missing": False,
    } or lune_result.stderr:
        raise SystemExit(f"unexpected Lune path probe: {lune_result!r}")

    entries = {
        "Fino": [fino, HERE / "fino-paths.luau"],
        "Lute": [lute, "run", HERE / "lute-paths.luau"],
    }
    results = {}
    for name, command in entries.items():
        output = run(command, cwd=scratch)
        if output.stderr:
            raise SystemExit(f"{name} path diagnostics: {output.stderr}")
        results[name] = json.loads(output.stdout)

    fino_rows, lute_rows = results["Fino"], results["Lute"]
    if [row[:2] for row in fino_rows] != [row[:2] for row in lute_rows]:
        raise SystemExit(f"Fino and Lute normalization differ: {results!r}")
    differences = {
        f[0]: [f[2:], l[2:]]
        for f, l in zip(fino_rows, lute_rows)
        if f[2:] != l[2:]
    }
    if differences != {
        ".": [[False, "."], [".", "."]],
        "..": [[False, "."], ["..", "."]],
        "a//b/": [["b", "a"], ["b", "a/"]],
        "a/../..": [[False, "a/.."], ["..", "a/.."]],
        "a/.": [["a", "."], [".", "a"]],
    }:
        raise SystemExit(f"unexpected Fino/Lute basename or dirname results: {differences!r}")
    print(f"paths: Fino and Lute agree on {len(fino_rows)} normalizations, with five basename or dirname differences")
    print("paths: Lune reads through an existing parent and reports a missing parent")


def check_async(lune, lute, fino):
    env = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
    # Lune 0.11.2 binds port zero but its handle does not expose the assigned port.
    # Select an ephemeral port and retry only if another socket takes it before Lune.
    for _ in range(3):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        result = subprocess.run(
            [lune, "run", HERE / "lune-async.luau", str(port)],
            capture_output=True, text=True, env=env, timeout=15,
        )
        if result.returncode == 0 or "address already in use" not in result.stderr.lower():
            break
    if result.returncode:
        raise SystemExit(f"lune async exited {result.returncode}\n{result.stdout}{result.stderr}")
    expect("lune async", result, ASYNC)
    expect("lute async", run([lute, "run", HERE / "lute-async.luau"], env=env), ASYNC)
    expect("fino scheduler", run([fino, HERE.parent / "task-scope.luau"]), FINO_SCHEDULER)
    result = subprocess.run(
        [fino, "check", "--lang", "luau", "-e", '--!strict\nreturn require("@fino/net")'],
        capture_output=True, text=True, timeout=15,
    )
    if result.returncode == 0 or "Unknown require" not in result.stderr or "@fino/net" not in result.stderr:
        raise SystemExit(f"expected unavailable import @fino/net\n{result.stdout}{result.stderr}")
    print("scheduler: Fino, Lune and Lute passed; HTTP: Lune and Lute passed")


def check_mkdir(name, command, scratch):
    destination = scratch / f"{name}-mkdir"
    destination.mkdir()
    existing_file = destination / "file"
    existing_file.write_bytes(b"control")
    result = run([*command, HERE / f"{name}-mkdir.luau"], cwd=destination)
    expect(f"{name} mkdir", result, [MKDIR[name]])
    for path in ["leaf", "nested", "nested/child"]:
        if not (destination / path).is_dir():
            raise SystemExit(f"{name} mkdir did not create directory {path}")
    missing = destination / "missing"
    if name == "lune":
        if not (missing / "child").is_dir():
            raise SystemExit("Lune did not create missing parents by default")
    elif missing.exists():
        raise SystemExit(f"{name} mkdir created a parent without a request")
    if existing_file.read_bytes() != b"control":
        raise SystemExit(f"{name} mkdir altered an existing file")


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
        if os.name == "posix":
            path_scratch = scratch / "paths"
            path_scratch.mkdir()
            check_paths(args.fino, args.lune, args.lute, path_scratch)
        env = {**os.environ, "FINO_COMPAT_OVERLAY": "parent value", "FINO_COMPAT_PARENT": "inherited"}
        for name, expected in EXPECTED.items():
            runner = getattr(args, name)
            command = [runner] if name == "fino" else [runner, "run"]
            check_mkdir(name, command, scratch)
            result = run(
                [*command, HERE / f"{name}.luau", root, scratch, sys.executable, HERE / "child.py"],
                env=env,
            )
            expect(name, result, expected)
            if (scratch / "mutation").exists():
                raise SystemExit(f"{name}: mutation fixture did not remove its directory")
            print(f"{name}: {len(expected)} filesystem/process probes and 8 mkdir cases passed")
    check_async(args.lune, args.lute, args.fino)


if __name__ == "__main__":
    main()
