#!/usr/bin/env python3
"""Run the pinned wrapper fixtures with a file-backed host."""

import argparse
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile


PROOF = Path(__file__).resolve().parent
FIXTURE = PROOF.with_name("codex-wrapper-fixture")
HARNESS = runpy.run_path(str(FIXTURE / "verify.py"))


def prepare(work, checkouts):
    HARNESS["prepare"](work, checkouts)
    (work / "main.luau").rename(work / "fixture-main.luau")
    shutil.copyfile(PROOF / "main.luau", work / "main.luau")


def verify(fino, embed, checkouts):
    with tempfile.TemporaryDirectory(prefix="fino-file-backed-wrapper-host-") as directory:
        work = Path(directory).resolve()
        prepare(work, checkouts)
        home = work / "home"
        home.mkdir()
        env = {
            "HOME": str(home),
            "PATH": os.defpath,
            "LC_ALL": "C",
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONUTF8": "1",
        }
        sources = [*work.glob("*.luau"), *(work / "lua-wrapper-host").glob("*.luau")]
        for path in sorted(sources):
            subprocess.run(
                [fino, "check", path], cwd=work, env=env, check=True, timeout=20
            )

        peers = work if len(checkouts) == 2 else work / next(iter(checkouts))
        args = [work / "main.luau", Path(sys.executable).resolve(), peers]
        expected = [HARNESS["EXPECTED_SUMMARIES"][provider] for provider in checkouts]
        run_fixture = HARNESS["run_fixture"]
        cli_output = run_fixture(fino, args, work, env, expected)
        host_output = run_fixture(embed, args, work, env, expected)
        if host_output != cli_output:
            raise AssertionError(f"CLI {cli_output!r} != embedded host {host_output!r}")
        if "file-backed wrapper host aliases share one instance" not in cli_output.splitlines():
            raise AssertionError("The fixture did not report the alias identity proof")
        print(cli_output, end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--provider", choices=("codex", "claude", "both"), required=True)
    parser.add_argument("--fino", type=Path, required=True)
    parser.add_argument("--embed", type=Path, required=True)
    parser.add_argument("--wrapper", type=Path, required=True)
    parser.add_argument("--claude-wrapper", type=Path)
    args = parser.parse_args()

    wrapper = args.wrapper.resolve(strict=True)
    if args.provider == "both":
        if args.claude_wrapper is None:
            parser.error("--provider both requires --claude-wrapper")
        checkouts = {"codex": wrapper, "claude": args.claude_wrapper.resolve(strict=True)}
    else:
        if args.claude_wrapper is not None:
            parser.error("--claude-wrapper requires --provider both")
        checkouts = {args.provider: wrapper}

    verify(args.fino.resolve(strict=True), args.embed.resolve(strict=True), checkouts)


if __name__ == "__main__":
    main()
