#!/usr/bin/env python3
"""Rehearse a real journaled Fino review on a clean detached subject (POSIX, Python 3.11+)."""

import argparse
import asyncio
from contextlib import closing
import json
import os
from pathlib import Path
import signal
import time
import shutil
import sqlite3
import subprocess
import sys
import tempfile


ENTRY = Path(__file__).with_name("pr-review.luau").resolve()


def kill_session(leader):
    # Fino places each spawned provider in its own process group. POSIX session
    # membership survives reparenting if the consumer has already exited.
    signaled = set()
    while True:
        members = subprocess.check_output(["/bin/ps", "-ax", "-o", "pid="], text=True).split()
        groups = set()
        for member in members:
            try:
                pid = int(member)
                if os.getsid(pid) == leader:
                    groups.add(os.getpgid(pid))
            except ProcessLookupError:
                pass
        new_groups = groups - signaled
        if not new_groups:
            return
        for group in new_groups:
            try:
                os.killpg(group, signal.SIGKILL)
            except ProcessLookupError:
                pass
        signaled.update(new_groups)


def snapshot(file):
    with closing(sqlite3.connect(file.as_uri() + "?mode=ro", uri=True)) as db:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        (thread,), = db.execute("SELECT id FROM session")
        (turn, cursor), = db.execute("SELECT id, cursor FROM runs")
        (checkpoint_run, token, size), = db.execute("SELECT run_id, token, page_size FROM page_checkpoints")
        assert checkpoint_run == turn
        events = db.execute("SELECT run_id, position, item_id, kind, payload FROM events ORDER BY position").fetchall()
        (document,), = db.execute("SELECT document FROM review")
        return thread, turn, cursor, token, size, events, json.loads(document)


def history_only():
    # Used as the provider executable on restart. Reject exec and all RPCs that could start a turn.
    if sys.argv[1:] != ["app-server", "--disable", "plugins"]:
        raise SystemExit("restart attempted to launch a reviewer")
    with subprocess.Popen([os.environ["FINO_AUDIT_CODEX"], *sys.argv[1:]], stdin=subprocess.PIPE) as server:
        try:
            for line in sys.stdin.buffer:
                method = json.loads(line)["method"]
                if method not in {"initialize", "initialized", "thread/turns/list", "thread/items/list"}:
                    raise ValueError(f"unexpected history method: {method}")
                server.stdin.write(line)
                server.stdin.flush()
        finally:
            server.stdin.close()
            if server.wait(timeout=10):
                raise RuntimeError("history server failed")


def initial_reviewer():
    # Delay only transport shutdown. By the time Fino closes stdin, it has committed page one.
    exe = os.environ["FINO_AUDIT_CODEX"]
    if sys.argv[1:2] != ["app-server"]:
        os.execv(exe, [exe, *sys.argv[1:]])
    parent = os.getppid()
    subprocess.run([exe, *sys.argv[1:]], check=True)
    Path(os.environ["FINO_CHECKPOINT_READY"]).touch()
    deadline = time.monotonic() + 20
    while os.getppid() == parent and time.monotonic() < deadline:
        time.sleep(0.05)


async def read_native(codex, cwd, thread, turn):
    # Independent reference: read the completed native turn in one request, without journal cursors.
    proc = await asyncio.create_subprocess_exec(
        codex, "app-server", "--disable", "plugins", cwd=cwd, start_new_session=True, stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL, limit=32 * 1024 * 1024,
    )

    async def request(ident, method, params):
        proc.stdin.write(json.dumps({"id": ident, "method": method, "params": params}).encode() + b"\n")
        await proc.stdin.drain()
        while line := await proc.stdout.readline():
            message = json.loads(line)
            if message.get("id") == ident:
                return message["result"]
        raise RuntimeError(f"history server closed before {method} replied")

    async def drain_output():
        while await proc.stdout.read(64 * 1024):
            pass

    try:
        async with asyncio.timeout(40):
            await request(1, "initialize", {"clientInfo": {"name": "fino_review_audit", "version": "1"},
                                            "capabilities": {"experimentalApi": True}})
            proc.stdin.write(b'{"method":"initialized"}\n')
            result = await request(2, "thread/read", {"threadId": thread, "includeTurns": True})
            assert result["thread"]["id"] == thread
            native, = result["thread"]["turns"]
            assert native["id"] == turn and native["status"] == "completed"
            return native["items"], result["thread"].get("path")
    finally:
        proc.stdin.close()
        draining = asyncio.create_task(drain_output())
        try:
            await asyncio.wait_for(proc.wait(), 5)
        except TimeoutError:
            pass
        finally:
            kill_session(proc.pid)
            await asyncio.wait_for(asyncio.gather(draining, proc.wait()), 5)


def verify_recorded_policy(rollout, thread, turn):
    assert rollout, "Codex did not return a retained thread path for the review"
    saw_turn = saw_settings = False
    with Path(rollout).open(encoding="utf-8") as source:
        for line in source:
            record = json.loads(line)
            data = record["payload"]
            if record["type"] == "turn_context" and data["turn_id"] == turn:
                assert data["approval_policy"] == "never", f"turn approval policy: {data['approval_policy']}"
                assert data["sandbox_policy"]["type"] == "read-only", "review turn was not read-only"
                saw_turn = True
            if (record["type"] == "event_msg" and data.get("type") == "thread_settings_applied"
                    and data["thread_id"] == thread):
                approval = data["thread_settings"]["approval_policy"]
                assert approval == "never", f"applied thread approval policy: {approval}"
                saw_settings = True
    assert saw_turn and saw_settings, "missing retained turn context or applied thread settings"


def verify(args):
    if not __debug__:
        raise SystemExit("Run without Python optimization to execute the acceptance checks.")
    with tempfile.TemporaryDirectory(prefix="fino-review-restart-") as temp:
        work = Path(temp)
        db = work / "review.sqlite3"
        peer = work / "history-reader"
        peer.write_bytes(Path(__file__).read_bytes())
        peer.chmod(0o700)
        env = {**os.environ, "FINO_AUDIT_CODEX": args.codex}

        def run(*command):
            with subprocess.Popen([args.fino, ENTRY, *command], cwd=work, env=env, start_new_session=True,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as consumer:
                try:
                    stdout, stderr = consumer.communicate(timeout=360)
                    assert consumer.returncode == 0, stderr
                    return json.loads(stdout), stderr.strip()
                except BaseException:
                    kill_session(consumer.pid)
                    consumer.communicate(timeout=10)
                    raise

        start = ["--journal", db, args.checkout, str(args.pr), args.base, args.head]
        if args.kill_after_checkpoint:
            first = work / "initial-reviewer"
            first.write_bytes(Path(__file__).read_bytes())
            first.chmod(0o700)
            ready = work / "checkpoint-ready"
            env["FINO_CHECKPOINT_READY"] = str(ready)
            with subprocess.Popen([args.fino, ENTRY, *start, first], cwd=work, env=env, start_new_session=True,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as consumer:
                try:
                    deadline = time.monotonic() + 360
                    while not ready.exists():
                        if consumer.poll() is not None:
                            break
                        if time.monotonic() >= deadline:
                            raise RuntimeError("consumer timed out before its checkpoint")
                        time.sleep(0.05)
                finally:
                    kill_session(consumer.pid)
                    stdout, stderr = consumer.communicate(timeout=10)
                if not ready.exists():
                    raise RuntimeError(f"consumer exited before its checkpoint: {stderr[-2048:]}")
                assert consumer.returncode == -signal.SIGKILL and stdout == "", stderr
                assert len(snapshot(db)[5]) == 1
            report = {"provider": "codex", "pr": args.pr, "base": args.base, "head": args.head, **snapshot(db)[6]}
        else:
            report, _ = run(*start, args.codex)
        before = snapshot(db)
        thread, turn, first, token, size, prefix, document = before
        assert len(prefix) == 1 and first == prefix[0][2] and token and size == 1
        assert (report["pr"], report["base"], report["head"], report["provider"]) == (
            args.pr, args.base, args.head, "codex")
        assert document == {"outcome": report["outcome"], "findings": report["findings"]}

        restored, count = run("--resume", db, args.checkout, peer)
        after = snapshot(db)
        rows = after[5]
        assert after[:2] == (thread, turn) and rows[:1] == prefix and restored == report
        assert count == f"journal: imported {len(rows) - 1} items" and after[2] == rows[-1][2] and after[3] is None
        native, rollout = asyncio.run(read_native(args.codex, work, thread, turn))
        verify_recorded_policy(rollout, thread, turn)
        assert any(item["type"] == "commandExecution" for item in native), "review did not inspect the subject"
        assert [(run_id, pos, ident, kind, json.loads(payload)) for run_id, pos, ident, kind, payload in rows] == [
            (turn, pos, item["id"], item["type"], item) for pos, item in enumerate(native, 1)
        ]
        final = [item for item in native if item["type"] == "agentMessage"][-1]
        assert json.loads(final["text"]) == document
        assert run("--resume", db, args.checkout, peer) == (report, "journal: imported 0 items")
        assert snapshot(db) == after
        print(f"PR {args.pr} at {args.head}: {report['outcome']}, {len(report['findings'])} findings")
        print(f"Thread {thread}, turn {turn}: 1 item checkpointed, {len(rows)-1} recovered; "
              f"all {len(rows)} ordered payloads matched thread/read. Same report, zero additions on retry.")


if __name__ == "__main__":
    if os.environ.get("FINO_CHECKPOINT_READY") and Path(sys.argv[0]).name == "initial-reviewer":
        initial_reviewer()
    elif os.environ.get("FINO_AUDIT_CODEX") and Path(sys.argv[0]).name == "history-reader":
        history_only()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("--fino", required=True, type=lambda name: Path(name).resolve())
        parser.add_argument("--codex", default=shutil.which("codex"))
        parser.add_argument("--checkout", required=True, type=lambda name: Path(name).resolve())
        parser.add_argument("--kill-after-checkpoint", action="store_true", help="SIGKILL the first Fino consumer")
        parser.add_argument("--pr", required=True, type=int)
        parser.add_argument("--base", required=True)
        parser.add_argument("--head", required=True)
        args = parser.parse_args()
        if not args.codex or not (resolved := shutil.which(args.codex)):
            parser.error("pass --codex or put codex on PATH")
        args.codex = str(Path(resolved).absolute())
        verify(args)
