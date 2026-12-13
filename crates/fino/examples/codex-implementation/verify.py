"""Run the real Fino CLI with a credential-free Codex peer on PATH."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


ENTRY = Path(__file__).with_name("main.luau").resolve()
PROMPT = b"Implement the scoped change.\r\n\nPreserve spacing and this final line.  "


def peer():
    root = str(Path.cwd())
    assert sys.argv[1:] == [
        "--ask-for-approval", "never", "exec", "-c", 'approval_policy="never"',
        "--ignore-rules", "--strict-config", "-c", 'default_permissions="fixture-profile"',
        "-c", 'web_search="disabled"', "--disable", "multi_agent", "--disable", "multi_agent_v2",
        "--disable", "apps", "--disable", "plugins", "--disable", "hooks", "--cd", root, "--json", "--color", "never", "-",
    ]
    assert root == os.environ["FIXTURE_CHECKOUT"]
    mode = os.environ["FIXTURE_MODE"]
    if mode != "short-read":
        assert sys.stdin.buffer.read() == PROMPT
    if mode == "deadline":
        time.sleep(30)
    for event in (
        {"type": "thread.started", "thread_id": "fixture-thread"},
        {"type": "turn.started"},
        {"type": "turn.completed"},
    ):
        if event["type"] == "turn.completed":
            if mode == "unfinished":
                break
            if mode == "failed":
                print(json.dumps({"type": "turn.failed", "error": {"message": "failed"}}))
                break
            if mode == "retry":
                print(json.dumps({"type": "error", "message": "reconnecting"}))
        print(json.dumps(event))
    if mode == "nonzero":
        sys.exit(19)


def verify(fino):
    with tempfile.TemporaryDirectory(prefix="fino-implementation-") as directory:
        scratch = Path(directory).resolve()
        repo, checkout = scratch / "repo", scratch / "work tree"
        home = scratch / "home"
        home.mkdir()
        env = {
            "PATH": os.pathsep.join([str(scratch), os.defpath, os.environ["PATH"]]),
            "HOME": str(home), "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
            "FIXTURE_CHECKOUT": str(checkout),
        }

        def git(*args):
            subprocess.run(["git", *args], cwd=scratch, env=env, check=True, capture_output=True)

        git("init", str(repo))
        git("-C", str(repo), "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
            "commit", "--allow-empty", "-m", "test: initialize fixture")
        git("-C", str(repo), "worktree", "add", "--detach", str(checkout), "HEAD")
        executable = scratch / "codex"
        executable.write_bytes(b"#!/usr/bin/env python3\n" + Path(__file__).read_bytes())
        executable.chmod(0o700)
        prompt_file = scratch / "prompt.txt"
        prompt_file.write_bytes(PROMPT)
        subprocess.run([fino, "check", ENTRY], env=env, check=True)

        def run(mode, source="-", prompt=PROMPT, timeout="5000", path=env["PATH"]):
            return subprocess.run(
                [fino, ENTRY, checkout, "fixture-profile", source, timeout],
                cwd=scratch, env={**env, "FIXTURE_MODE": mode, "PATH": path},
                input=prompt, capture_output=True, timeout=10,
            )

        expected = {"checkout": str(checkout), "requested_profile": "fixture-profile",
                    "thread_id": "fixture-thread", "status": "completed"}
        for source in ("-", prompt_file.name):
            result = run("success", source)
            assert result.returncode == 0, result.stderr
            assert json.loads(result.stdout) == expected, result.stdout

        retried = run("retry")
        assert retried.returncode == 0 and json.loads(retried.stdout) == expected, retried
        for mode, prompt, timeout, diagnostic in (
            ("nonzero", PROMPT, "5000", b"status 19"),
            ("short-read", b"x" * (1024 * 1024), "5000", b"incomplete Codex prompt transfer"),
            ("failed", PROMPT, "5000", b"Codex did not report exactly one successful turn"),
            ("unfinished", PROMPT, "5000", b"Codex turn did not complete"),
            ("deadline", PROMPT, "500", b"exceeded 500 ms deadline"),
        ):
            result = run(mode, prompt=prompt, timeout=timeout)
            assert result.returncode != 0 and not result.stdout and diagnostic in result.stderr, result

        for relative in ("", "."):
            result = run("success", path=relative + os.pathsep + env["PATH"])
            assert result.returncode != 0 and not result.stdout, result
            assert b"PATH must contain only absolute directories" in result.stderr, result

        (checkout / "untracked.txt").touch()
        result = run("success", prompt=b"")
        assert result.returncode != 0 and b"prompt must contain text" in result.stderr, result
        result = run("success")
        assert result.returncode != 0 and not result.stdout, result
        assert b"implementation checkout must be clean" in result.stderr, result
        (checkout / "untracked.txt").unlink()
        git("-C", str(checkout), "-c", "protocol.file.allow=always", "submodule", "add", str(repo), "nested")
        git("-C", str(checkout), "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
            "commit", "-m", "test: add fixture submodule")
        git("-C", str(checkout), "config", "submodule.nested.ignore", "all")
        (checkout / "nested" / "untracked.txt").touch()
        result = run("success")
        assert result.returncode != 0 and not result.stdout, result
        assert b"implementation checkout must be clean" in result.stderr, result
    print("Codex implementation fixture passed")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without Python optimization to enable assertions.")
    if Path(sys.argv[0]).name == "codex":
        peer()
    else:
        verify(Path(sys.argv[1]).resolve(strict=True))
