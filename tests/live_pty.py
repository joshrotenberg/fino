"""Unix signal and live-output acceptance checks. Build examples first."""
import os
from pathlib import Path
import signal
import select
import subprocess
import tempfile
import time
from terminal_pty import ROOT, EXE, Shell


def check():
    shell = Shell("--color", "never", "--no-history")
    try:
        shell.expect("fnl[1]> ")
        shell.send("(local kept 21)\r")
        shell.expect("fnl[2]> ")
        shell.send("(macro twice [x] `(+ ,x ,x))\r")
        shell.expect("fnl[3]> ")
        for _ in range(2):
            shell.send("(do (print :EVAL_STARTED) (while true))\r")
            shell.expect("\r\nEVAL_STARTED\r\n")
            shell.send("\x03")
            shell.expect("Evaluation interrupted.")
            shell.expect("fnl[3]> ")
        shell.send("(twice kept)\r")
        shell.expect("\r\n42\r\n")
        shell.expect("fnl[4]> ")
        shell.close()
    finally:
        shell.cleanup()

    shell = Shell(executable=ROOT / "target/debug/examples/live")
    try:
        shell.expect("fnl[1]> ")
        shell.expect("[heartbeat]")
        shell.send("(+ 20")
        shell.expect("[heartbeat]")
        shell.send(" 22)\r")
        shell.expect("42")
        shell.expect("fnl[2]> ")
        shell.send("(do (print :NATIVE_STARTED) (pause 30))\r")
        shell.expect("\r\nNATIVE_STARTED\r\n")
        shell.send("\x03")
        shell.expect("Evaluation interrupted.")
        shell.expect("fnl[2]> ")
        shell.send("(+ 20 22)\r")
        shell.expect("42")
        shell.expect("fnl[3]> ")
        shell.close()
    finally:
        shell.cleanup()

    # Exercise teardown with external-printer messages in flight, not just an
    # idle producer: a blocked writer must not retain the editor or hang exit.
    for _ in range(3):
        shell = Shell("--flood", executable=ROOT / "target/debug/examples/live")
        try:
            shell.expect("fnl[1]> ")
            shell.expect("[heartbeat]")
            # Let the PTY and bounded output queues accumulate unread messages.
            time.sleep(0.2)
            shell.close()
        finally:
            shell.cleanup()

    with tempfile.TemporaryDirectory(prefix="fennel-signal-") as tmp:
        for name, source in [("wait.lua", "print('STARTED'); while true do end"),
                             ("wait.fnl", "(print :STARTED) (while true)")]:
            path = Path(tmp) / name
            path.write_text(source)
            process = subprocess.Popen([str(EXE), str(path)], stdout=subprocess.PIPE,
                                       stderr=subprocess.PIPE, stdin=subprocess.DEVNULL)
            try:
                assert select.select([process.stdout], [], [], 5)[0], "script did not start"
                assert process.stdout.readline() == b"STARTED\n"
                process.send_signal(signal.SIGINT)
                stdout, stderr = process.communicate(timeout=5)
                assert process.returncode == 130, (name, process.returncode, stdout, stderr)
                assert b"evaluation interrupted" in stderr, stderr
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
    print("Live checks passed: Lua loops, native callbacks, preserved bindings, output while typing, script SIGINT")


if __name__ == "__main__":
    check()
