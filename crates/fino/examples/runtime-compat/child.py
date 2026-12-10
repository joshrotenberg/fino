import os
from pathlib import Path
import signal
import sys
import time


mode, *args = sys.argv[1:]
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
