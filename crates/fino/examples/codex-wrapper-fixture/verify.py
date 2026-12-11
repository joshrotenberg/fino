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


FIXTURE = Path(__file__).resolve().parent
REVISIONS = {
    "codex": "4ccf7ad938a636dbbfb4fe2e25c0604e6b06ad89",
    "claude": "f8bc1df520cf20b0f9c9d67174bd0ba6850a31cd",
}
EXPECTED_SUMMARIES = {
    "codex": "codex wrapper fixture passed (10 children reaped)",
    "claude": "claude wrapper fixture passed (7 children reaped)",
}


def git(checkout, *args):
    return subprocess.check_output(
        ["git", "--no-optional-locks", "--no-replace-objects", "-C", checkout, *args]
    )


def read_blob(checkout, revision, name):
    return git(checkout, "cat-file", "blob", f"{revision}:{name}")


def stage(checkout, destination, provider):
    revision = REVISIONS[provider]
    if git(checkout, "rev-parse", "HEAD").decode().strip() != revision or git(
        checkout, "status", "--porcelain"
    ):
        raise ValueError(f"Expected a clean {provider} wrapper checkout at {revision}")

    entries = {}
    tracked = git(checkout, "ls-tree", "-r", "-z", "--name-only", revision, "--", "lua")
    for name in tracked.decode().rstrip("\0").split("\0"):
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
            + read_blob(checkout, revision, name)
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
    for source in ("main.luau", "package.luau", "compat.luau", "support.luau"):
        shutil.copyfile(FIXTURE / source, destination / source)
    exercise = "exercise.luau" if provider == "codex" else "claude-exercise.luau"
    shutil.copyfile(FIXTURE / exercise, destination / "exercise.luau")
    if provider == "codex":
        shutil.copyfile(FIXTURE / "resident-agent.luau", destination / "resident-agent.luau")
    for peer in ("fake-cli.py", "fake-resident.py"):
        (destination / peer).write_bytes(read_blob(checkout, revision, f"tests/{peer}"))
    interrupt_peer = "interrupt-peer.py" if provider == "codex" else "claude-interrupt-peer.py"
    shutil.copyfile(FIXTURE / interrupt_peer, destination / "interrupt-peer.py")


def run_fixture(runner, args, work, env, expected_summary):
    output = subprocess.check_output(
        [runner, *args], cwd=work, env=env, text=True, timeout=40
    )
    if output.splitlines()[-1:] != [expected_summary]:
        raise AssertionError(f"{runner} did not report completed fixture assertions: {output!r}")
    return output


def verify(fino, checkout, embed, provider):
    with tempfile.TemporaryDirectory(prefix=f"fino-{provider}-wrapper-") as directory:
        work = Path(directory).resolve()
        stage(checkout, work, provider)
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
        expected = EXPECTED_SUMMARIES[provider]
        cli_output = run_fixture(fino, args, work, env, expected)
        if embed is not None:
            host_output = run_fixture(embed, args, work, env, expected)
            if host_output != cli_output:
                raise AssertionError(f"CLI {cli_output!r} != embedded host {host_output!r}")
        print(cli_output, end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--provider", choices=REVISIONS, default="codex")
    parser.add_argument("--fino", type=Path, required=True)
    parser.add_argument("--wrapper", type=Path, required=True)
    parser.add_argument("--embed", type=Path)
    args = parser.parse_args()
    verify(
        args.fino.resolve(strict=True),
        args.wrapper.resolve(strict=True),
        args.embed.resolve(strict=True) if args.embed else None,
        args.provider,
    )


if __name__ == "__main__":
    main()
