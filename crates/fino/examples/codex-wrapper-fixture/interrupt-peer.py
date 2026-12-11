#!/usr/bin/env python3
"""Keep a turn active until the fixture explicitly releases its terminal event."""

import json
import os
import sys


THREAD = "interrupt-fixture"


def emit(message):
    print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)


def event(method, **params):
    emit({"method": method, "params": {"threadId": THREAD, **params}})


def main():
    active = None
    interrupted = False
    sequence = 0
    for line in sys.stdin:
        request = json.loads(line)
        method = request["method"]
        params = request.get("params") or {}
        if method == "initialized":
            continue
        if method == "initialize":
            result = {"userAgent": "synthetic-codex", "pid": os.getpid()}
        elif method == "thread/start":
            result = {"thread": {"id": THREAD}}
        elif method == "turn/start":
            assert params["threadId"] == THREAD and active is None
            sequence += 1
            active = str(sequence)
            interrupted = False
            result = {"turn": {"id": active, "status": "inProgress", "items": []}}
        elif method == "turn/interrupt":
            assert params == {"threadId": THREAD, "turnId": active}
            assert active is not None and not interrupted and sequence == 1
            interrupted = True
            result = {}
        elif method == "fixture/settle":
            assert active is not None and interrupted == (sequence == 1)
            if not interrupted:
                event(
                    "item/completed",
                    turnId=active,
                    item={"type": "agentMessage", "id": "answer", "text": "second turn finished"},
                )
            event(
                "turn/completed",
                turn={"id": active, "status": "interrupted" if interrupted else "completed"},
            )
            active = None
            result = {}
        else:
            raise AssertionError(method)
        emit({"id": request["id"], "result": result})
    assert sequence == 2 and active is None


if __name__ == "__main__":
    main()
