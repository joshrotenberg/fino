import os
from pathlib import Path
import signal
import sys
import time


mode, *args = sys.argv[1:]
if mode == "parent-env":
    for key, expected in {
        "FINO_COMPAT_OVERLAY": "parent value",
        "FINO_COMPAT_PARENT": "inherited",
        "FINO_COMPAT_EMPTY": "original empty",
        "FINO_COMPAT_DROP": "original drop",
    }.items():
        if os.environ.get(key) != expected:
            sys.exit(f"{key} did not retain its parent value")
    sys.exit(0)
if mode in {"capture-keep", "capture-unset"}:
    if os.environ.get("FINO_COMPAT_EMPTY") != "":
        sys.exit("FINO_COMPAT_EMPTY is not present and empty")
    expected_drop = None if mode == "capture-unset" else "original drop"
    if os.environ.get("FINO_COMPAT_DROP") != expected_drop:
        sys.exit("FINO_COMPAT_DROP has the wrong child value")
    mode = "capture"
if mode == "capture":
    cwd = Path("cwd.txt").read_text().strip()
    print("|".join([*args, cwd, os.environ["FINO_COMPAT_OVERLAY"], os.environ["FINO_COMPAT_PARENT"]]))
    print("stderr fixture", file=sys.stderr)
    sys.exit(7)
if mode == "interactive":
    print("ready", flush=True)
if mode in {"echo", "echo-both", "interactive"}:
    payload = sys.stdin.buffer.read()
    sys.stdout.buffer.write(payload)
    if mode == "echo-both":
        sys.stderr.buffer.write(payload[::-1])
elif mode == "signal":
    os.kill(os.getpid(), signal.SIGTERM)
elif mode == "wait":
    time.sleep(3)
else:
    sys.exit(f"unknown subprocess fixture: {mode}")
