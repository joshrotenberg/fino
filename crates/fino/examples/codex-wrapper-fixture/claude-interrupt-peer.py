#!/usr/bin/env python3
"""Hold the Claude result until the fixture releases it after interrupt acknowledgement."""

import json
import os
import sys


SESSION = "claude-interrupt-fixture"


def emit(**message):
    print(json.dumps(message), flush=True)


def acknowledge(request):
    emit(
        type="control_response",
        response={
            "request_id": request["request_id"],
            "subtype": "success",
            "response": {"pid": os.getpid()},
        },
    )


def result(text, failed=False):
    emit(
        type="result",
        subtype="error_during_execution" if failed else "success",
        session_id=SESSION,
        result=text,
        is_error=failed,
    )


def main():
    phase = "ready"
    for line in sys.stdin:
        request = json.loads(line)
        if request["type"] == "user":
            prompt = request["message"]["content"]
            assert request["parent_tool_use_id"] is None
            if phase == "ready":
                assert prompt == "interrupt this turn"
                phase = "running"
                emit(type="system", subtype="init", session_id=SESSION)
                emit(
                    type="stream_event",
                    event={"type": "content_block_delta", "delta": {"type": "text_delta", "text": "working"}},
                )
            else:
                assert phase == "settled" and prompt == "follow-up after settlement"
                phase = "finished"
                result("follow-up finished")
        else:
            assert request["type"] == "control_request"
            subtype = request["request"]["subtype"]
            if subtype == "interrupt":
                assert phase == "running"
                phase = "acknowledged"
                acknowledge(request)
            else:
                assert subtype == "fixture/settle" and phase == "acknowledged"
                phase = "settled"
                result("synthetic interrupted result", failed=True)
                acknowledge(request)
    assert phase == "finished"


if __name__ == "__main__":
    main()
