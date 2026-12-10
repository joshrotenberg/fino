"""Fault cases for a disposable Smol guest, driven from the host verifier."""

import os
import selectors
import signal
import subprocess
from time import monotonic

LIMIT = 4096
# Keep the entire host probe within the engine client's 15-second timeout.
HOST_TIMEOUT = 12
EXECUTION_TIMEOUT = 2
STARTED = b"guest-work-started\n"
BEGIN = "printf 'guest-work-started\\n'; "
WAIT = "exec sleep 30"


def execute(argv, deadline_after_start=False, interrupt_after_start=False):
    startup_budget = HOST_TIMEOUT - (EXECUTION_TIMEOUT if deadline_after_start else 0)
    deadline = monotonic() + startup_budget
    started = False
    streams = {"stdout": bytearray(), "stderr": bytearray()}
    injected_interrupt = False
    child = subprocess.Popen(
        argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, start_new_session=True,
    )
    try:
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ, "stdout")
            selector.register(child.stderr, selectors.EVENT_READ, "stderr")
            while selector.get_map():
                remaining = deadline - monotonic()
                if remaining <= 0:
                    return "deadline", None, streams
                for ready, _ in selector.select(remaining):
                    data = os.read(ready.fd, LIMIT)
                    if not data:
                        selector.unregister(ready.fileobj)
                        continue
                    retained = streams[ready.data]
                    capacity = LIMIT - len(retained)
                    retained.extend(data[:capacity])
                    if len(data) > capacity:
                        return "output_limit", ready.data, streams
                    if not started and STARTED in streams["stdout"]:
                        started = True
                        if deadline_after_start:
                            deadline = monotonic() + EXECUTION_TIMEOUT
                        if interrupt_after_start:
                            injected_interrupt = True
                            signal.raise_signal(signal.SIGINT)
            code = child.wait(timeout=max(0, deadline - monotonic()))
            return "exit", code, streams
    except subprocess.TimeoutExpired:
        return "deadline", None, streams
    except KeyboardInterrupt:
        if injected_interrupt:
            return "interrupted", None, streams
        raise
    finally:
        child.stdout.close()
        child.stderr.close()
        if child.poll() is None:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            try:
                child.wait(timeout=3)
            except subprocess.TimeoutExpired as error:
                raise RuntimeError("could not reap the local Smol client after SIGKILL") from error


def qualify(open_guest, replay, expected):
    cases = (
        ("error", "printf 'guest failure\\n' >&2; exit 23", "exit", 23),
        ("deadline", WAIT, "deadline", None),
        ("ctrl_c", WAIT, "interrupted", None),
        ("stdout_limit", f"printf '%0{LIMIT * 2}d' 0; {WAIT}", "output_limit", "stdout"),
        ("stderr_limit", f"printf '%0{LIMIT * 2}d' 0 >&2; {WAIT}", "output_limit", "stderr"),
    )
    evidence = {}
    for label, body, expected_kind, expected_detail in cases:
        with open_guest() as (guest_command, _):
            kind, detail, streams = execute(
                guest_command("sh", "-c", BEGIN + body),
                deadline_after_start=label == "deadline",
                interrupt_after_start=label == "ctrl_c",
            )
        if (kind, detail) != (expected_kind, expected_detail) or STARTED not in streams["stdout"]:
            raise ValueError(f"{label}: unexpected guest outcome {kind}, {detail}: {streams!r}")
        if label == "error" and b"guest failure\n" not in streams["stderr"]:
            raise ValueError("guest failure diagnostic missing from stderr")
        if kind == "output_limit" and len(streams[detail]) != LIMIT:
            raise ValueError(f"{label}: expected exactly {LIMIT} retained bytes")
        if replay()[0] != expected:
            raise ValueError(f"{label}: fresh guest replay disagreed with the local result")
        evidence[label] = {
            "kind": kind,
            "detail": detail,
            "retained_bytes": {name: len(data) for name, data in streams.items()},
            "replay": "matched",
        }
    return evidence
