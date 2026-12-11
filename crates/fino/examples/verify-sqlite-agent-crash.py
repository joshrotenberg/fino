"""Opt-in live smoke for the SQLite journal. Uses an authenticated Codex CLI."""

import argparse
from contextlib import ExitStack, closing
import json
import os
from pathlib import Path
import re
import selectors
import shutil
import signal
import socket
import sqlite3
import subprocess
import tempfile
import time
import tomllib


FIXTURE = Path(__file__).with_name("sqlite-agent-journal-live.luau").resolve()


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def disable_user_mcp():
    config_home = Path(os.environ.get("CODEX_HOME", Path.home() / ".codex"))
    path = config_home / "config.toml"
    if not path.is_file():
        return []
    with path.open("rb") as file:
        names = tomllib.load(file).get("mcp_servers", {})
    assert all(re.fullmatch(r"[A-Za-z0-9_-]+", name) for name in names), "unsupported MCP config key"
    return [arg for name in names for arg in ("-c", f"mcp_servers.{name}.enabled=false")]


def wait_for_socket(server, port, log):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline and server.poll() is None:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.025)
    raise RuntimeError(f"Codex did not start listening: {log.read_text()[-2000:]}")


def wait_for_line(process, label, log, timeout):
    with selectors.DefaultSelector() as selector:
        selector.register(process.stdout, selectors.EVENT_READ)
        if not selector.select(timeout=timeout):
            raise RuntimeError(f"timed out waiting for {label}: {log.read_text()[-2000:]}")
        fields = process.stdout.readline().rstrip("\n").split("\t")
    assert fields[0] == label, (fields, log.read_text()[-2000:])
    return fields[1:]


def read_db(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        (thread,), = db.execute("SELECT id FROM session")
        (turn, cursor), = db.execute("SELECT id, cursor FROM runs")
        events = db.execute("""
            SELECT run_id, item_id, position, kind, payload FROM events ORDER BY position
        """).fetchall()
        checkpoints = []
        if db.execute("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='page_checkpoints'").fetchone():
            checkpoints = db.execute("SELECT run_id, token, page_size FROM page_checkpoints ORDER BY run_id").fetchall()
        return thread, turn, cursor, events, checkpoints


def verify(fino, codex, before_first_checkpoint=False):
    if not __debug__:
        raise SystemExit("Run this verifier without Python optimization so acceptance checks execute.")
    subprocess.run([fino, "check", FIXTURE], check=True, timeout=30)
    with tempfile.TemporaryDirectory(prefix="fino-agent-crash-") as temporary, ExitStack() as cleanup:
        work = Path(temporary)
        db = work / "journal.sqlite3"
        gate = work / "allow-finish"
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        endpoint = f"ws://127.0.0.1:{port}"
        server_log = work / "codex.stderr"
        with server_log.open("w") as stderr:
            server = subprocess.Popen(
                [codex, "app-server", "--listen", endpoint, "--disable", "plugins",
                 "--disable", "multi_agent", "--enable", "shell_tool",
                 "-c", 'web_search="disabled"', *disable_user_mcp()],
                cwd=work, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=stderr,
            )
        cleanup.callback(stop, server)
        wait_for_socket(server, port, server_log)
        # Release an active read-only command before tearing down the server on failure.
        cleanup.callback(gate.touch)

        def command(mode, journal=db):
            return [fino, FIXTURE, mode, journal, work, endpoint]

        def launch(mode):
            log = work / f"{mode}.stderr"
            with log.open("w") as stderr:
                runner = subprocess.Popen(command(mode), cwd=work, text=True,
                                          stdout=subprocess.PIPE, stderr=stderr)
            cleanup.callback(runner.stdout.close)
            cleanup.callback(stop, runner)
            return runner, log

        def run(mode, journal=db):
            output = subprocess.run(command(mode, journal), cwd=work, text=True, capture_output=True, timeout=30)
            assert output.returncode == 0, (mode, output.stderr)
            return output.stdout.splitlines()

        first, first_log = launch("arm-before-checkpoint" if before_first_checkpoint else "arm-crash")
        thread, turn, anchor = wait_for_line(first, "armed", first_log, 55)
        before = read_db(db)
        prefix = before[3]
        assert before[:3] == (thread, turn, anchor or None), before
        if before_first_checkpoint:
            assert anchor == "" and prefix == [] and before[4] == [], before
        else:
            assert len(before[4]) == 1 and before[4][0][0] == turn and before[4][0][2] == 1, before
            assert anchor and len(prefix) == 1 and prefix[0][:4] == (turn, anchor, 1, "userMessage"), before
        assert not gate.exists()
        first.kill()
        assert first.wait(timeout=5) == -signal.SIGKILL
        assert read_db(db) == before and server.poll() is None
        print(f"SIGKILL: saved turn survived with {len(prefix)} journal items", flush=True)

        # Reuse the killed process's journal to test a turn that settles during downtime.
        saved = work / "before-checkpoint.sqlite3"
        if before_first_checkpoint:
            with closing(sqlite3.connect(db)) as source, closing(sqlite3.connect(saved)) as copy:
                source.backup(copy)

        second, second_log = launch("recover")
        resumed = wait_for_line(second, "reconnected", second_log, 12)
        assert resumed == [thread, turn, "inProgress", anchor], resumed
        assert second.pid != first.pid and server.poll() is None
        print("Restart: same Codex server, thread, active turn, and saved journal state", flush=True)
        gate.touch()
        stdout, _ = second.communicate(timeout=40)
        assert second.returncode == 0, second_log.read_text()[-2000:]
        catch_up = stdout.strip().split("\t")
        assert catch_up[:4] == ["catch-up", thread, turn, anchor], catch_up
        count, cursor = catch_up[4:]

        after = read_db(db)
        rows = after[3]
        assert after[:3] == (thread, turn, cursor) and rows[:len(prefix)] == prefix
        assert int(count) == len(rows) - len(prefix) and cursor == rows[-1][1]
        assert len(rows) == len({row[1] for row in rows})
        native = [json.loads(line) for line in run("audit")]
        assert [entry["turnId"] for entry in native] == [turn] * len(rows)
        assert [entry["item"] for entry in native] == [json.loads(row[4]) for row in rows]
        assert [row[1:4] for row in rows] == [
            (entry["item"]["id"], position, entry["item"]["type"]) for position, entry in enumerate(native, 1)
        ]
        commands = [entry["item"] for entry in native if entry["item"]["type"] == "commandExecution"]
        assert len(commands) == 1, commands
        assert commands[0]["exitCode"] == 0 and commands[0]["aggregatedOutput"].strip() == "gate-open", commands
        replies = [entry["item"]["text"] for entry in native if entry["item"]["type"] == "agentMessage"]
        assert replies[-1].strip() == "FINO-RECOVERED", replies

        retry = run("recover")
        assert retry == [
            "\t".join(("reconnected", thread, turn, "completed", cursor)),
            "\t".join(("catch-up", thread, turn, cursor, "0", cursor)),
        ], retry
        assert read_db(db) == after
        print(f"Audit: {len(rows)} ordered items match Codex exactly, {count} recovered, zero on retry")
        if before_first_checkpoint:
            assert read_db(saved) == before
            settled = run("recover", saved)
            assert settled == [
                "\t".join(("reconnected", thread, turn, "completed", "")),
                "\t".join(("catch-up", thread, turn, "", count, cursor)),
            ], settled
            assert read_db(saved) == after
            assert run("recover", saved) == retry and read_db(saved) == after
            print(f"Completed turn: recovered all {count} items from the saved empty journal, zero on retry")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", type=lambda value: str(Path(value).resolve()), required=True)
    parser.add_argument("--codex", default=shutil.which("codex"))
    parser.add_argument("--before-first-checkpoint", action="store_true",
                        help="kill Fino after saving the turn ID, before storing any item")
    args = parser.parse_args()
    if args.codex is None:
        parser.error("Codex is required. Pass --codex or put codex on PATH.")
    verify(args.fino, args.codex, args.before_first_checkpoint)
