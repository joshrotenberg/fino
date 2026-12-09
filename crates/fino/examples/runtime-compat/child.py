import os
from pathlib import Path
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
if mode in {"echo", "interactive"}:
    sys.stdout.buffer.write(sys.stdin.buffer.read())
elif mode == "wait":
    time.sleep(3)
else:
    sys.exit(f"unknown subprocess fixture: {mode}")
