"""Check a pinned StyLua release against Fino's file-summary project."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
HEADERS = {
    "main.luau": b"--!strict\n",
    "report.luau": b"--!strict\n-- fino: script\n",
    "summary.luau": b"#!/usr/bin/env fino\n--!strict\n",
    "types.luau": b"--!strict\n",
}
STYLUA_VERSION = "stylua 2.6.0"


def executable(value):
    path = shutil.which(value)
    if path is None:
        raise argparse.ArgumentTypeError(f"executable not found: {value}")
    return Path(path).absolute()


def run(argv, cwd, status=0):
    try:
        result = subprocess.run(argv, cwd=cwd, capture_output=True, timeout=30)
    except subprocess.TimeoutExpired as error:
        raise SystemExit(f"{argv!r} timed out after {error.timeout} seconds") from None
    if result.returncode != status:
        raise SystemExit(
            f"{argv!r}: expected status {status}, got {result.returncode}\n"
            f"{result.stdout.decode(errors='replace')}{result.stderr.decode(errors='replace')}"
        )
    return result


def snapshot(root):
    return {name: (root / name).read_bytes() for name in HEADERS}


def check_and_run(fino, root):
    result = run([fino, "check", "--json", "summary.luau"], root)
    if json.loads(result.stdout) != {"ok": True, "diagnostics": []} or result.stderr:
        raise SystemExit(f"unexpected Fino diagnostics: {result.stdout!r} {result.stderr!r}")
    result = run([fino, "summary.luau", "sample.txt"], root)
    if result.stdout != b"sample.txt: 17 bytes, 2 lines, 3 words\n" or result.stderr:
        raise SystemExit(f"unexpected file summary: {result.stdout!r} {result.stderr!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", type=executable, required=True)
    parser.add_argument("--stylua", type=executable, required=True)
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(prefix="fino-format-") as temporary:
        root = Path(temporary)
        version = run([args.stylua, "--version"], root).stdout.decode().strip()
        if version != STYLUA_VERSION:
            parser.error(f"expected {STYLUA_VERSION}, got {version}")

        # Use a local config and disposable copies of the authored files.
        (root / "stylua.toml").write_text(
            'syntax = "Luau"\nindent_type = "Spaces"\nindent_width = 4\n',
            encoding="utf-8",
        )
        (root / "sample.txt").write_bytes(b"alpha beta\ngamma\n")
        for name in HEADERS:
            source = (HERE / name).read_bytes()
            if name in ("main.luau", "summary.luau"):
                source = source.replace(b"\nlocal ", b"\nlocal  ", 1)
            (root / name).write_bytes(source)
        check_and_run(args.fino, root)
        original = snapshot(root)

        formatter = [
            args.stylua, "--config-path", "stylua.toml", "--no-editorconfig", "--verify",
        ]
        check = [*formatter, "--check", "--output-format", "unified"]
        json_check = [*formatter, "--check", "--output-format", "json"]
        result = run([*check, "."], root, status=1)
        if b"--- old\n+++ new\n" not in result.stdout or result.stderr:
            raise SystemExit(f"expected unified diff: {result.stdout!r} {result.stderr!r}")
        result = run([*json_check, "."], root, status=1)
        diffs = [json.loads(line) for line in result.stdout.splitlines()]
        changed = {Path(diff["file"]).name for diff in diffs if diff["mismatches"]}
        if not {"main.luau", "summary.luau"} <= changed or result.stderr:
            raise SystemExit(f"expected module and shebang diffs: {diffs!r} {result.stderr!r}")
        if snapshot(root) != original:
            raise SystemExit("StyLua --check modified a source file")

        run([*formatter, "."], root)
        formatted = snapshot(root)
        for name, header in HEADERS.items():
            if not formatted[name].startswith(header):
                raise SystemExit(f"formatting changed the header of {name}")
        check_and_run(args.fino, root)
        clean = run([*check, "."], root)
        if clean.stdout or clean.stderr or snapshot(root) != formatted:
            raise SystemExit("clean StyLua check emitted a diff or changed a source file")

        invalid = root / "invalid.luau"
        malformed = b"--!strict\nlocal =\n"
        invalid.write_bytes(malformed)
        result = run([*check, invalid.name], root, status=2)
        if result.stdout or b"error parsing" not in result.stderr:
            raise SystemExit(f"unexpected StyLua parse-error result: {result.stdout!r} {result.stderr!r}")
        # StyLua 2.6.0 reports JSON parse failures on stderr but exits 0.
        result = run([*json_check, invalid.name], root)
        errors = json.loads(result.stderr)
        has_parse_error = any(
            error["type"] == "parse_error" and error["filename"] == invalid.name
            for error in errors
        )
        if result.stdout or not has_parse_error:
            raise SystemExit(f"unexpected StyLua JSON error result: {result.stdout!r} {result.stderr!r}")
        if invalid.read_bytes() != malformed:
            raise SystemExit("StyLua --check modified the malformed file")

    print("StyLua unified check: dirty diff (1), clean (0), parse error (2), preserved bytes")
    print("StyLua JSON check: malformed file reported parse errors on stderr with status 0")
    print("Fino: strict imports and shebang file-summary passed before and after formatting")


if __name__ == "__main__":
    main()
