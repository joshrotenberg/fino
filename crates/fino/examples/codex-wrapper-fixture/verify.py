#!/usr/bin/env python3
"""Verify pinned, unchanged Lua wrapper dependencies in the checker, CLI and Rust host."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


FIXTURE = Path(__file__).resolve().parent
AGENT_TYPES = FIXTURE.parent / "agent-runner" / "agent.luau"
WRAPPER_HOST = FIXTURE.parents[3] / "lib" / "lua-wrapper-host"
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

    tracked = git(checkout, "ls-tree", "-r", "-z", "--name-only", revision, "--", "lua")
    for name in tracked.decode().rstrip("\0").split("\0"):
        if Path(name).suffix == ".lua":
            staged_source = destination / name
            staged_source.parent.mkdir(parents=True, exist_ok=True)
            staged_source.write_bytes(read_blob(checkout, revision, name))

    for peer in ("fake-cli.py", "fake-resident.py"):
        (destination / peer).write_bytes(read_blob(checkout, revision, f"tests/{peer}"))
    interrupt_peer = "interrupt-peer.py" if provider == "codex" else "claude-interrupt-peer.py"
    shutil.copyfile(FIXTURE / interrupt_peer, destination / "interrupt-peer.py")


def prepare(work, checkouts):
    shutil.copytree(WRAPPER_HOST, work / "lua-wrapper-host")
    for provider, checkout in checkouts.items():
        stage(checkout, work / provider, provider)
    manifest = [
        "[packages]",
        *(f'{provider}_wrapper = {{ root = "{provider}/lua", untyped = true }}' for provider in checkouts),
        "",
        "[aliases]",
        'wrapper_host = "./lua-wrapper-host/host.luau"',
        'luv = "./lua-wrapper-host/luv.luau"',
        'dkjson = "./lua-wrapper-host/dkjson.luau"',
        '"codex_wrapper.posix_stdin" = "./lua-wrapper-host/posix-stdin.luau"',
        '"claude_wrapper.posix_stdin" = "./lua-wrapper-host/posix-stdin.luau"',
    ]
    (work / "fino.modules.toml").write_text("\n".join(manifest) + "\n")
    shutil.copyfile(FIXTURE / "support.luau", work / "support.luau")

    if len(checkouts) == 2:
        shutil.copyfile(FIXTURE / "both.luau", work / "main.luau")
        shutil.copyfile(FIXTURE / "exercise.luau", work / "codex-exercise.luau")
        shutil.copyfile(FIXTURE / "claude-exercise.luau", work / "claude-exercise.luau")
    else:
        exercise = "exercise.luau" if "codex" in checkouts else "claude-exercise.luau"
        shutil.copyfile(FIXTURE / "main.luau", work / "main.luau")
        shutil.copyfile(FIXTURE / exercise, work / "exercise.luau")

    if "codex" in checkouts:
        shutil.copyfile(FIXTURE / "resident-agent.luau", work / "resident-agent.luau")
        shutil.copyfile(AGENT_TYPES, work / "agent.luau")


def run_fixture(runner, args, work, env, expected_summaries):
    output = subprocess.check_output(
        [runner, *args], cwd=work, env=env, text=True, timeout=40
    )
    complete = [line for line in output.splitlines() if "wrapper fixture passed" in line]
    if complete != expected_summaries:
        raise AssertionError(f"{runner} did not report completed fixture assertions: {output!r}")
    return output


def verify(fino, checkouts, embed):
    with tempfile.TemporaryDirectory(prefix="fino-lua-wrappers-") as directory:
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
        entry = work / "main.luau"
        peers = work if len(checkouts) == 2 else work / next(iter(checkouts))
        args = [entry, Path(sys.executable).resolve(), peers]
        subprocess.run([fino, "check", entry], cwd=work, env=env, check=True, timeout=20)
        expected = [EXPECTED_SUMMARIES[provider] for provider in checkouts]
        cli_output = run_fixture(fino, args, work, env, expected)
        if embed is not None:
            host_output = run_fixture(embed, args, work, env, expected)
            if host_output != cli_output:
                raise AssertionError(f"CLI {cli_output!r} != embedded host {host_output!r}")
        print(cli_output, end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--provider", choices=(*REVISIONS, "both"), default="codex")
    parser.add_argument("--fino", type=Path, required=True)
    parser.add_argument("--wrapper", type=Path, required=True)
    parser.add_argument("--embed", type=Path)
    parser.add_argument(
        "--claude-wrapper", type=Path, help="Claude checkout when --provider both (pass Codex to --wrapper)"
    )
    args = parser.parse_args()
    if args.provider == "both":
        if args.claude_wrapper is None:
            parser.error("--provider both requires --claude-wrapper")
        checkouts = {
            "codex": args.wrapper.resolve(strict=True),
            "claude": args.claude_wrapper.resolve(strict=True),
        }
    else:
        if args.claude_wrapper is not None:
            parser.error("--claude-wrapper requires --provider both")
        checkouts = {args.provider: args.wrapper.resolve(strict=True)}
    verify(
        args.fino.resolve(strict=True),
        checkouts,
        args.embed.resolve(strict=True) if args.embed else None,
    )


if __name__ == "__main__":
    main()
