#!/usr/bin/env python3
"""Stage the pinned wrapper without rewriting its Lua source."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


REVISION = "4ccf7ad938a636dbbfb4fe2e25c0604e6b06ad89"
FIXTURE = Path(__file__).resolve().parent


def git(checkout, *args):
    return subprocess.check_output(
        ["git", "--no-optional-locks", "-C", checkout, *args], text=True
    ).strip()


def stage(checkout, destination):
    if git(checkout, "rev-parse", "HEAD") != REVISION or git(
        checkout, "status", "--porcelain"
    ):
        raise ValueError(f"Expected a clean Codex wrapper checkout at {REVISION}")

    entries = {}
    for name in git(checkout, "ls-files", "lua").splitlines():
        source = Path(name).relative_to("lua")
        if source.suffix != ".lua":
            continue
        parts = source.with_suffix("").parts
        if parts[-1] == "init":
            parts = parts[:-1]
        key = ".".join(parts)
        if key in entries:
            raise ValueError(f"Duplicate module name: {key}")
        filename = Path("upstream", *parts).with_suffix(".luau")
        entries[key] = filename.with_suffix("").as_posix()
        staged_source = destination / filename
        staged_source.parent.mkdir(parents=True, exist_ok=True)
        # The resolver is a parameter of the enclosing function. Keep the
        # original source bytes, including all of the bare require calls.
        staged_source.write_bytes(
            b"--!nocheck\n--!nolint\nreturn function(require, ...)\n"
            + (checkout / name).read_bytes()
            + b"\nend\n"
        )

    manifest = [
        "--!strict\nlocal modules: {[string]: any} = {",
        *(
            f"    [{json.dumps(key)}] = require(\"./{path}\") :: any,"
            for key, path in entries.items()
        ),
        "}",
        "return modules",
    ]
    (destination / "modules.luau").write_text("\n".join(manifest) + "\n")
    for source in FIXTURE.glob("*.luau"):
        shutil.copyfile(source, destination / source.name)
    for peer in ("fake-cli.py", "fake-resident.py"):
        shutil.copyfile(checkout / "tests" / peer, destination / peer)
    shutil.copyfile(FIXTURE / "interrupt-peer.py", destination / "interrupt-peer.py")


def verify(fino, checkout, embed):
    with tempfile.TemporaryDirectory(prefix="fino-codex-wrapper-") as directory:
        work = Path(directory).resolve()
        stage(checkout, work)
        home = work / "home"
        home.mkdir()
        env = {
            "HOME": str(home),
            "PATH": os.defpath,
            "LC_ALL": "C",
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONUTF8": "1",
        }
        entry = work / "main.luau"
        args = [entry, Path(sys.executable).resolve(), work]
        subprocess.run([fino, "check", entry], cwd=work, env=env, check=True, timeout=20)
        cli_output = subprocess.check_output(
            [fino, *args], cwd=work, env=env, text=True, timeout=40
        )
        if embed is not None:
            host_output = subprocess.check_output(
                [embed, *args], cwd=work, env=env, text=True, timeout=40
            )
            if host_output != cli_output:
                raise AssertionError(f"CLI {cli_output!r} != embedded host {host_output!r}")
        print(cli_output, end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", type=Path, required=True)
    parser.add_argument("--wrapper", type=Path, required=True)
    parser.add_argument("--embed", type=Path)
    args = parser.parse_args()
    verify(
        args.fino.resolve(strict=True),
        args.wrapper.resolve(strict=True),
        args.embed.resolve(strict=True) if args.embed else None,
    )


if __name__ == "__main__":
    main()
