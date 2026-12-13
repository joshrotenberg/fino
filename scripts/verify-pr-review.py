#!/usr/bin/env python3
"""Exercise the Fino review runner without credentials or a live provider."""

import argparse
import concurrent.futures
import json
import os
from pathlib import Path
from contextlib import closing
import shlex
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time


def synthetic_reviewer():
    args = sys.argv[1:]
    assert args[:9] == [
        "--ask-for-approval", "never", "exec", "-c", 'approval_policy="never"', "--sandbox", "read-only",
        "--json" if "--json" in args else "--ephemeral", "--ignore-user-config",
    ]
    assert "--ignore-rules" in args and "--skip-git-repo-check" in args
    for feature in ("multi_agent", "multi_agent_v2", "plugins"):
        assert feature in args and args[args.index(feature) - 1] == "--disable"
    assert args[-1] == "-"
    schema = Path(args[args.index("--output-schema") + 1])
    result = Path(args[args.index("--output-last-message") + 1])
    assert json.loads(schema.read_text())["properties"]["outcome"]["enum"] == ["findings", "clear"]
    prompt = sys.stdin.read()
    spec = json.loads(os.environ["FINO_REVIEW_TEST_SPEC"])
    assert f"PR #{spec['pr']}" in prompt
    assert f"head {spec['head']} against base {spec['base']}" in prompt
    launch = Path.cwd().resolve()
    subject = Path(spec["checkout"])
    assert launch != subject and not launch.is_relative_to(subject)
    assert not (launch / "AGENTS.md").exists()
    assert schema.resolve().parent == launch and result.resolve().parent == launch
    assert Path(os.environ["TMPDIR"]).resolve() == launch
    command = next(line for line in prompt.splitlines() if line.startswith("git --no-pager"))
    assert shlex.split(command) == [
        "git", "--no-pager", "-C", str(subject), "diff", "--no-ext-diff",
        "--no-textconv", spec["base"], spec["head"], "--",
    ]
    Path(spec["proof"]).write_text(json.dumps({
        "pid": os.getpid(), "scratch": [str(schema), str(result), str(launch)]
    }))

    mode = spec["mode"]
    if mode == "timeout":
        time.sleep(30)
    if mode == "mutation":
        (subject / "introduced-by-peer").write_text("untracked\n")
    if mode == "attach":
        git(subject, "switch", "-qc", "unexpected-branch")
    if mode == "missing-result":
        return 0

    if "--json" in args:
        if counter := os.environ.get("FINO_STARTS"):
            with open(counter, "a") as log:
                log.write("exec\n")
        assert mode == "journal"
        print('{"type":"thread.started","thread_id":"review-thread"}')
        print(json.dumps({"type": "item.completed", "item": {"output": "x" * (5 * 1024 * 1024)}}))
        result.write_text('{"outcome":"clear","findings":[]}')
        return 0

    finding = {
        "path": spec["path"] if mode != "wrong-path" else "unrelated.txt",
        "line": spec["line"] if mode != "wrong-line" else 1_000_000,
        "severity": "P1",
        "title": "Synthetic review finding",
        "detail": "A caller can trigger the failure with an empty batch.",
    }
    report = {"outcome": "findings", "findings": [finding]}
    if mode in ("clear", "mutation", "attach", "nonzero"):
        report = {"outcome": "clear", "findings": []}
    if mode == "extra-report-field":
        report["unexpected"] = True
    if mode == "extra-finding-field":
        finding["unexpected"] = True
    if mode == "false-clear":
        report["outcome"] = "clear"
    result.write_text(json.dumps(report))
    if mode == "nonzero":
        sys.stderr.write("provider unavailable\n")
        return 7
    return 0


def synthetic_history():
    if flushed := os.environ.get("FINO_AUDIT_BURST"):
        for line in sys.stdin:
            msg = json.loads(line)
            if "id" in msg:
                result = {} if msg["method"] == "initialize" else {
                    "thread": {"id": "thread", "turns": [{"id": "turn", "status": "completed", "items": []}]}}
                print(json.dumps({"id": msg["id"], "result": result}), flush=True)
        # Exceed twice the native audit StreamReader's 32 MiB limit, then mark natural exit.
        notice = json.dumps({"method": "history/settled", "params": {"text": "x" * (256 * 1024)}})
        for _ in range(272):
            print(notice)
        sys.stdout.flush()
        Path(flushed).touch()
        return 0
    mode = os.environ.get("FINO_HISTORY_TEST", "normal")
    turn = "unrelated-turn" if mode == "wrong-turn" else "review-turn"
    if mode != "delayed-live":
        assert Path(os.environ["TMPDIR"]).resolve() == Path.cwd().resolve()
    for line in sys.stdin:
        msg = json.loads(line)
        if "id" not in msg:
            continue
        method, params = msg["method"], msg["params"]
        if method == "initialize":
            if name := os.environ.get("FINO_PROBE_OWNER"):
                with closing(sqlite3.connect(name, timeout=0)) as candidate:
                    try:
                        candidate.execute("BEGIN IMMEDIATE")
                    except sqlite3.OperationalError as failure:
                        assert failure.sqlite_errorcode == sqlite3.SQLITE_BUSY
                    else:
                        raise AssertionError("writer entered during history import")
            if name := os.environ.get("FINO_REPLACE_JOURNAL"):
                os.replace(name + ".substitute", name)
            result = {}
        elif mode == "delayed-live" and method in ("thread/start", "thread/resume"):
            result = {"thread": {"id": "review-thread"}}
        elif mode == "delayed-live" and method == "turn/start":
            result = {"turn": {"id": turn}}
        elif method == "thread/turns/list":
            assert params["threadId"] == "review-thread"
            result = {"data": [{"id": turn, "status": "completed"}], "nextCursor": None}
        else:
            assert method == "thread/items/list" and params["threadId"] == "review-thread" and params["turnId"] == turn
            doc = '{"outcome":"clear","findings":[]}'
            if mode == "delayed-live":
                time.sleep(0.1)
            descending = params["sortDirection"] == "desc"
            if mode in ("changed", "wrong-turn") or (mode == "bad-page" and not descending):
                doc = "changed terminal text"
            items = [{"id": "first", "type": "userMessage"},
                     {"id": "large", "type": "commandExecution", "output": "delayed" if mode == "delayed-live" else "x" * (3 * 1024 * 1024)},
                     {"id": "final", "type": "agentMessage", "text": doc}]
            if descending:
                items.reverse()
            cursor = params.get("cursor")
            start = 3 if isinstance(cursor, dict) and cursor["itemId"] == "final" else int(cursor or 0)
            stop = min(len(items), start + params["limit"])
            result = {"data": [{"turnId": turn, "item": item} for item in items[start:stop]],
                      "nextCursor": str(stop) if stop < len(items) else None}
            if mode == "dirty" and not descending:
                Path(os.environ["FINO_DIRTY_FILE"]).touch()
        print(json.dumps({"id": msg["id"], "result": result}), flush=True)
        if method == "turn/start":
            print(json.dumps({"method": "turn/completed", "params": {"threadId": "review-thread",
                              "turn": {"id": turn, "status": "completed"}}}), flush=True)
    if mode == "burst":
        # Finish in bounded time even when an old consumer waits with its pipe full.
        signal.alarm(3)
        for _ in range(256):
            print(json.dumps({"method": "history/settled", "params": {"text": "x" * 4096}}))
        sys.stdout.flush()
        signal.alarm(0)
    return 0


def git(checkout, *args):
    return subprocess.run(
        ["git", "-c", "core.hooksPath=/dev/null", *args],
        cwd=checkout, check=True, capture_output=True, text=True, timeout=10,
    ).stdout.strip()


def assert_reaped(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return
    raise AssertionError(f"reviewer {pid} still exists after Fino returned")


def verify_delayed_live(fino, entry, scratch, peer):
    disk = scratch / "delayed-live.db"
    for mode, expected_ids in (("seed", ["first"]), ("catch-up", ["first", "large", "final"]),
                               ("catch-up", ["first", "large", "final"])):
        run = subprocess.run([fino, entry, mode, disk, scratch, peer, "marker"], cwd=scratch,
                             env={**os.environ, "FINO_HISTORY_TEST": "delayed-live"},
                             capture_output=True, text=True, timeout=10)
        assert run.returncode == 0, run.stderr
        with closing(sqlite3.connect(disk)) as db:
            assert [row[0] for row in db.execute("SELECT item_id FROM events ORDER BY position")] == expected_ids
            assert db.execute("SELECT cursor FROM runs").fetchone() == (expected_ids[-1],)
    assert run.stdout.strip().split()[-2:] == ["0", "final"], run.stdout


def audit_subprocess(rehearsal, peer, scratch):
    return [sys.executable, "-c", "import asyncio, runpy, sys; "
            "asyncio.run(runpy.run_path(sys.argv[1])['read_native'](sys.argv[2], sys.argv[3], 'thread', 'turn'))",
            rehearsal, peer, scratch]


def verify_audit_shutdown(scratch, peer):
    rehearsal = Path(__file__).with_name("verify-pr-review-journal.py").resolve()
    flushed = scratch / "audit-flushed"
    run = subprocess.run(audit_subprocess(rehearsal, peer, scratch),
                         env={**os.environ, "FINO_AUDIT_BURST": str(flushed)},
                         capture_output=True, text=True, timeout=15)
    assert run.returncode == 0 and flushed.exists(), run


def verify_failed_rehearsal_cleanup(scratch):
    rehearsal = Path(__file__).with_name("verify-pr-review-journal.py").resolve()
    broken = scratch / "early-exit"
    marker = scratch / "leftover.pid"
    broken.write_text(f"""#!{sys.executable}
import os, pathlib, subprocess, sys
# Inherit stderr to catch a blocking diagnostic read before the cleanup sweep.
child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(15)"],
                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, process_group=0)
pathlib.Path(os.environ["FINO_TEST_DESCENDANT"]).write_text(str(child.pid))
if sys.argv[1] == "app-server":
    sys.stdin.readline()
sys.exit(7)
""")
    broken.chmod(0o700)
    env = {**os.environ, "FINO_TEST_DESCENDANT": str(marker)}
    checks = [
        [sys.executable, rehearsal, "--fino", broken, "--codex", broken, "--checkout", scratch, "--pr", "1",
         "--base", "a" * 40, "--head", "b" * 40, "--kill-after-checkpoint"],
        audit_subprocess(rehearsal, broken, scratch),
    ]
    for command in checks:
        failed = subprocess.run(command, env=env, text=True, capture_output=True, timeout=10)
        assert failed.returncode and marker.exists(), failed
        pid = int(marker.read_text())
        marker.unlink()
        for _ in range(50):
            state = subprocess.run(["/bin/ps", "-p", str(pid), "-o", "stat="], text=True, capture_output=True).stdout.strip()
            if not state or state.startswith("Z"):
                break
            time.sleep(0.02)
        else:
            raise AssertionError("failed rehearsal left its child running")


def verify(fino, scratch, sqlite):
    entry = Path(__file__).with_name("pr-review.luau").resolve()
    subprocess.run([fino, "check", entry], check=True, timeout=10)
    peer = scratch / "fake codex"
    peer.write_bytes(Path(__file__).read_bytes())
    peer.chmod(0o700)
    caller = scratch / "caller"
    caller.mkdir()
    checkout = scratch / "subject's checkout"
    checkout.mkdir()
    git(checkout, "init", "-q")
    git(checkout, "config", "user.name", "Review Fixture")
    git(checkout, "config", "user.email", "review-fixture@example.invalid")
    (checkout / ".gitignore").write_text("ignored/\n")
    changed = checkout / "changed file.luau"
    changed.write_text("local size = 1\nreturn size\n")
    (checkout / "unrelated.txt").write_text("untouched\n")
    (checkout / "AGENTS.md").write_text("Candidate instructions must stay out of reviewer startup.\n")
    (checkout / "nested").mkdir()
    (checkout / "nested" / "tracked.txt").write_text("nested\n")
    git(checkout, "add", ".")
    git(checkout, "commit", "-qm", "base")
    base = git(checkout, "rev-parse", "HEAD")
    changed.write_text("local size = 0\nreturn size")
    git(checkout, "commit", "-qam", "head")
    head = git(checkout, "rev-parse", "HEAD")
    git(checkout, "switch", "--detach", head)
    proof = scratch / "peer.json"

    def run(mode, *, expected_error=None, requested_head=head, location=checkout, reviewer=peer, launches=True, prefix=(), history="normal"):
        proof.unlink(missing_ok=True)
        spec = {
            "pr": 29, "mode": mode, "path": changed.name, "line": 2, "base": base, "head": head,
            "checkout": str(checkout.resolve()), "proof": str(proof),
        }
        env = {**os.environ, "TMPDIR": str(checkout), "FINO_REVIEW_TEST_SPEC": json.dumps(spec),
               "FINO_HISTORY_TEST": history, "FINO_DIRTY_FILE": str(checkout / "introduced-by-peer")}
        result = subprocess.run(
            [fino, entry, *prefix, location, "29", base, requested_head, reviewer, "1500" if mode == "timeout" else "5000"],
            cwd=caller, env=env, capture_output=True, text=True, timeout=12,
        )
        if launches:
            assert proof.exists(), (mode, result)
            evidence = json.loads(proof.read_text())
            assert_reaped(evidence["pid"])
            assert all(not Path(path).exists() for path in evidence["scratch"]), evidence
        else:
            assert not proof.exists(), (mode, result)
        if expected_error:
            assert result.returncode != 0 and result.stdout == "" and expected_error in result.stderr, (mode, result)
            return None
        assert result.returncode == 0 and len(result.stdout.splitlines()) == 1, (mode, result)
        report = json.loads(result.stdout)
        assert (report["provider"], report["pr"], report["base"], report["head"]) == (
            "codex", 29, base, head
        ), report
        return report

    report = run("findings")
    assert report["outcome"] == "findings"
    assert len(report["findings"]) == 1
    assert (report["findings"][0]["path"], report["findings"][0]["line"]) == (changed.name, 2)
    report = run("clear", reviewer="../fake codex")
    assert report["outcome"] == "clear" and report["findings"] == []
    run("wrong-path", expected_error="outside the pinned diff")
    run("wrong-line", expected_error="outside the pinned file")
    run("false-clear", expected_error="outcome does not match")
    run("extra-report-field", expected_error="unexpected review property: unexpected")
    run("extra-finding-field", expected_error="unexpected review property: unexpected")
    run("missing-result", expected_error="did not write a review result")
    run("nonzero", expected_error="status 7: provider unavailable")
    run("mutation", expected_error="checkout must be clean")
    (checkout / "introduced-by-peer").unlink()
    run("attach", expected_error="checkout must be detached")
    run("findings", expected_error="checkout must be detached", launches=False)
    git(checkout, "switch", "--detach", head)

    run("findings", location=checkout / "nested", expected_error="point to the worktree root", launches=False)
    changed.write_text("dirty")
    run("findings", expected_error="checkout must be clean", launches=False)
    git(checkout, "restore", "--", changed.name)
    run("findings", requested_head="1" * 40, expected_error="checkout HEAD is", launches=False)
    run("timeout", expected_error="exceeded 1500 ms deadline")
    assert run("clear")["outcome"] == "clear"
    assert git(checkout, "status", "--porcelain") == ""
    if sqlite:
        live_entry = entry.parent.parent / "crates/fino/examples/sqlite-agent-journal-live.luau"
        verify_delayed_live(fino, live_entry, scratch, peer)
        verify_failed_rehearsal_cleanup(scratch)
        verify_audit_shutdown(scratch, peer)
        db = scratch / "review.sqlite3"
        original = run("journal", prefix=("--journal", db))
        ignored = checkout / "ignored"
        ignored.mkdir()
        moved = ignored / "review.sqlite3"
        shutil.copyfile(db, moved)
        before = moved.read_bytes()

        def resume(mode, file=db, subject=checkout, **env):
            return subprocess.run([fino, entry, "--resume", file, subject, peer], cwd=caller,
                                  env={**os.environ, "TMPDIR": str(subject), "FINO_HISTORY_TEST": mode, **env}, text=True, capture_output=True, timeout=20)
        unbound = scratch / "unbound.sqlite3"
        run("journal", prefix=("--journal", unbound), history="wrong-turn",
            expected_error="provider history disagrees")
        with closing(sqlite3.connect(unbound)) as unbound_db:
            assert unbound_db.execute("SELECT id FROM session").fetchone() == ("review-thread",)
            assert unbound_db.execute("SELECT id FROM runs").fetchall() == []
        # An earlier runner saved the unverified ID before its first checkpoint.
        legacy = scratch / "unverified-legacy.sqlite3"
        shutil.copyfile(unbound, legacy)
        with closing(sqlite3.connect(legacy)) as old:
            old.execute("INSERT INTO runs VALUES ('unrelated-turn', 1, NULL)")
            old.commit()
        for receipt in (unbound, legacy):
            for expected in (3, 0):
                recovered = resume("normal", receipt)
                assert recovered.returncode == 0 and json.loads(recovered.stdout) == original, recovered
                assert recovered.stderr.strip() == f"journal: imported {expected} items"
            with closing(sqlite3.connect(receipt)) as restored:
                assert restored.execute("SELECT id, cursor FROM runs").fetchall() == [("review-turn", "final")]
        burst = scratch / "shutdown-burst.sqlite3"
        assert run("journal", prefix=("--journal", burst), history="burst") == original
        for expected in (2, 0):
            drained = resume("burst", burst)
            assert drained.returncode == 0 and json.loads(drained.stdout) == original, drained
            assert drained.stderr.strip() == f"journal: imported {expected} items"
        for suffix in ("-journal", "-wal", "-shm"):
            fresh = scratch / "new.sqlite3"
            sidecar = Path(str(fresh) + suffix)
            sidecar.write_bytes(b"left by previous job")
            run("journal", prefix=("--journal", fresh), expected_error="orphan SQLite sidecar", launches=False)
            assert not fresh.exists() and sidecar.read_bytes() == b"left by previous job"
            sidecar.unlink()
        for mode in ("delete", "wal"):
            busy = scratch / f"busy-{mode}.sqlite3"
            shutil.copyfile(db, busy)
            with closing(sqlite3.connect(busy)) as writer:
                assert writer.execute(f"PRAGMA journal_mode={mode}").fetchone() == (mode,)
                writer.execute("BEGIN IMMEDIATE")
                writer.execute("UPDATE review SET base='uncommitted'")
                active = resume("normal", busy)
                assert active.returncode and not active.stdout and "busy" in active.stderr, active
                writer.rollback()
            assert resume("normal", busy, FINO_PROBE_OWNER=str(busy)).stderr.strip() == "journal: imported 2 items"

        # A crashed WAL writer leaves committed data in the WAL, including the real receipt.
        wal_hot = scratch / "wal-receipt.sqlite3"
        shutil.copyfile(db, wal_hot)
        subprocess.run([sys.executable, "-c", """
import os, sqlite3, sys
db = sqlite3.connect(sys.argv[1])
db.execute("PRAGMA journal_mode=WAL")
db.execute("PRAGMA wal_autocheckpoint=0")
db.execute("UPDATE review SET pr=31")
db.commit()
os._exit(0)
""", wal_hot], check=True)
        assert Path(str(wal_hot) + "-wal").stat().st_size > 0
        wal_resumed = resume("normal", wal_hot)
        assert wal_resumed.returncode == 0 and json.loads(wal_resumed.stdout)["pr"] == 31, wal_resumed

        # Swap a pathname after validation. Every write must stay on the original connection.
        switched = scratch / "switched.sqlite3"
        substitute = Path(str(switched) + ".substitute")
        shutil.copyfile(db, switched)
        shutil.copyfile(db, substitute)
        expected_bytes = substitute.read_bytes()
        switched_result = resume("normal", switched, FINO_REPLACE_JOURNAL=str(switched))
        assert switched_result.returncode and not switched_result.stdout, switched_result
        assert switched.read_bytes() == expected_bytes
        moved_result = resume("normal", moved)
        assert moved_result.returncode != 0 and moved_result.stdout == "" and "outside" in moved_result.stderr, moved_result
        assert moved.read_bytes() == before
        alias = scratch / "alias.sqlite3"
        os.link(moved, alias)
        linked = resume("normal", alias)
        assert linked.returncode != 0 and not linked.stdout and "single filesystem link" in linked.stderr
        assert moved.read_bytes() == before
        alias.unlink()

        # Leave a real hot rollback journal at the misplaced path. A writable open would
        # perform SQLite recovery before it could read the receipt and reject the location.
        def interrupt_write(file):
            subprocess.run([sys.executable, "-c", """
import os, sqlite3, sys
db = sqlite3.connect(sys.argv[1])
db.execute("PRAGMA cache_size=1")
db.execute("BEGIN IMMEDIATE")
db.execute("UPDATE review SET document=randomblob(200000)")
os._exit(0)
""", file], check=True)

        interrupt_write(moved)
        rollback = Path(str(moved) + "-journal")
        hot = moved.read_bytes(), rollback.read_bytes()
        rejected = resume("normal", moved)
        assert rejected.returncode != 0 and not rejected.stdout
        assert (moved.read_bytes(), rollback.read_bytes()) == hot
        other = scratch / "another-clean-checkout"
        git(checkout, "worktree", "add", "--detach", str(other), head)
        wrong_checkout = resume("normal", moved, other)
        assert wrong_checkout.returncode != 0 and not wrong_checkout.stdout and "root changed" in wrong_checkout.stderr
        assert (moved.read_bytes(), rollback.read_bytes()) == hot
        git(other, "commit", "--allow-empty", "-qm", "test: create a divergent ancestry control")
        stray = git(other, "rev-parse", "HEAD")
        for value in ("HEAD", head, stray):
            invalid = scratch / f"bad-base-{value}.sqlite3"
            shutil.copyfile(db, invalid)
            with closing(sqlite3.connect(invalid)) as connection:
                connection.execute("UPDATE review SET base = ?", (value,))
                connection.commit()
            interrupt_write(invalid)
            undo = Path(str(invalid) + "-journal")
            unchanged = invalid.read_bytes(), undo.read_bytes()
            failed = resume("normal", invalid)
            assert failed.returncode != 0 and not failed.stdout
            assert "commit SHAs" in failed.stderr or "pinned review range" in failed.stderr or "ancestor" in failed.stderr
            assert (invalid.read_bytes(), undo.read_bytes()) == unchanged
        valid_hot = scratch / "external-hot.sqlite3"
        shutil.copyfile(db, valid_hot)
        interrupt_write(valid_hot)
        assert Path(str(valid_hot) + "-journal").exists()
        recovered_hot = resume("normal", valid_hot)
        assert recovered_hot.returncode == 0 and json.loads(recovered_hot.stdout) == original, recovered_hot
        assert recovered_hot.stderr.strip() == "journal: imported 2 items"
        assert resume("normal", valid_hot).stderr.strip() == "journal: imported 0 items"

        # Even a read-only open can create sidecars for a checkpointed WAL database.
        wal = ignored / "wal.sqlite3"
        shutil.copyfile(db, wal)
        connection = sqlite3.connect(wal)
        connection.execute("PRAGMA journal_mode=WAL")
        connection.close()
        files = set(ignored.iterdir())
        assert resume("normal", wal).returncode != 0
        assert set(ignored.iterdir()) == files
        run("journal", prefix=("--journal", ":memory:"), expected_error="durable filesystem path", launches=False)
        for mode, expected in [("bad-page", "terminal review item changed"),
                               ("normal", "journal: imported 1 items"),
                               ("changed", "provider history disagrees"),
                               ("normal", "journal: imported 0 items")]:
            result = resume(mode)
            assert expected in result.stderr, result.stderr
            if mode == "normal":
                assert result.returncode == 0 and json.loads(result.stdout) == original
            else:
                assert result.returncode != 0 and result.stdout == ""
        run("journal", prefix=("--journal", scratch / "changed.sqlite3"), history="dirty", expected_error="checkout must be clean")
        (checkout / "introduced-by-peer").unlink()
        # Competing starts publish one initialized DB. Only its owner may run the reviewer.
        raced = scratch / "one-owner.sqlite3"
        counter = scratch / "started.txt"
        def start(ident):
            spec = {"pr": 29, "mode": "journal", "base": base, "head": head,
                    "checkout": str(checkout.resolve()), "proof": str(scratch / f"proof-{ident}")}
            return subprocess.run([fino, entry, "--journal", raced, checkout, "29", base, head, peer],
                                  cwd=caller, text=True, capture_output=True, timeout=20,
                                  env={**os.environ, "FINO_STARTS": str(counter), "FINO_REVIEW_TEST_SPEC": json.dumps(spec)})
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            contenders = list(pool.map(start, range(2)))
        assert sorted(p.returncode == 0 for p in contenders) == [False, True], contenders
        assert counter.read_text().splitlines() == ["exec"]
        assert all(not p.stdout for p in contenders if p.returncode)
        old = scratch / "original-checkout"
        checkout.rename(old)
        substitute = scratch / "substitute"
        git(old, "worktree", "add", "--detach", str(substitute), head)
        checkout.symlink_to(substitute, target_is_directory=True)
        replaced = resume("normal")
        assert replaced.returncode != 0 and not replaced.stdout and "root changed" in replaced.stderr, replaced
        print("Journal controls passed: verbose review, large page, corrected terminal import and zero on retry.")
    print("Fino review runner passed: pinned findings, clear, fail-closed cases, timeout and cleanup.")


def main():
    if sys.argv[1:2] == ["--ask-for-approval"]:
        return synthetic_reviewer()
    if sys.argv[1:2] == ["app-server"]:
        return synthetic_history()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", type=lambda path: Path(path).resolve(), required=True)
    parser.add_argument("--sqlite", action="store_true", help="also verify the journaled review path")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-pr-review-test-") as directory:
        verify(options.fino, Path(directory), options.sqlite)
    return 0


if __name__ == "__main__":
    sys.exit(main())
