"""Unix paging/process acceptance checks; build all targets first."""
import json
import os
from pathlib import Path
import select
import shlex
import shutil
import tempfile

from terminal_pty import ROOT, Shell


FIXTURE = r'''#!/usr/bin/env python3
import json, os, signal, sys, termios, tty
from pathlib import Path
mode, root, *args = sys.argv[1:]
root = Path(root)
(root / "child.json").write_text(json.dumps({"pid": os.getpid(), "args": args}))
if mode == "early":
    os.close(0)
    print("PAGER_EARLY", flush=True)
    sys.exit(0)
(root / "document").write_bytes(sys.stdin.buffer.read())
if mode == "fail":
    sys.exit(7)
tty_fd = os.open('/dev/tty', os.O_RDONLY)
# Deliberately leave the terminal changed on every exit, including Ctrl-C.
# The host must restore it before returning to the editor.
tty.setcbreak(1, termios.TCSANOW)
signal.signal(signal.SIGINT, signal.SIG_DFL)
print("PAGER_READY", flush=True)
os.read(tty_fd, 1)
print("PAGER_DONE", flush=True)
'''


def reaped(root):
    pid = json.loads((root / "child.json").read_text())["pid"]
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return
    raise AssertionError(f"pager child {pid} was not reaped")


def check():
    with tempfile.TemporaryDirectory(prefix="fennel paging ") as tmp:
        root = Path(tmp)
        fixture = root / "pager with spaces"
        fixture.write_text(FIXTURE)
        fixture.chmod(0o755)

        def pager(mode="read"):
            # Quoted paths/arguments and shell metacharacters must remain argv.
            return (shlex.join([str(fixture), mode, str(root), "two words", "$(touch SHOULD_NOT_EXIST)"])
                    + " ; touch " + shlex.quote(str(root / "should-not-exist")))

        shell = Shell("--color", "never", "--no-history", env={"PAGER": pager()})
        try:
            shell.expect("fnl[1]> ")
            shell.send("(local kept {:answer 42})\r")
            shell.expect("fnl[2]> ")
            shell.send("kept\r")
            shell.expect("fnl[3]> ")
            for expression, text in [("(page (h))", "Fino\n"),
                                     ("(page (i kept))", "Value: {:answer 42}"),
                                     ("(page (v 2))", "{:answer 42}")]:
                shell.send(expression + "\r")
                shell.expect("PAGER_READY")
                assert text in (root / "document").read_text()
                args = json.loads((root / "child.json").read_text())["args"]
                assert args == ["two words", "$(touch SHOULD_NOT_EXIST)", ";", "touch", str(root / "should-not-exist")], args
                shell.send("q")
                shell.expect("PAGER_DONE")
                shell.expect("fnl[3]> ")
                reaped(root)
            # Ctrl-C closes only the pager. The same session/identity survive.
            shell.send("(page (h page))\r")
            shell.expect("PAGER_READY")
            shell.send("\x03")
            shell.expect("fnl[3]> ")
            reaped(root)
            # Completion, editable multiline input, and Ctrl-C work after the
            # pager left cbreak mode behind; no source is submitted prematurely.
            shell.send("(+ kep\t.answer\r")
            shell.send(" 0)\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[4]> ")
            shell.send("(+ kept.answer")
            shell.send("\x03")
            shell.expect("Input cleared.")
            shell.expect("fnl[4]> ")
            shell.close()
        finally:
            shell.cleanup()
        assert not (root / "should-not-exist").exists()

        # An unread large document must not hang or report a broken-pipe error.
        shell = Shell("--color", "never", "--no-history", env={"PAGER": pager("early")})
        try:
            shell.expect("fnl[1]> ")
            shell.send('(page (string.rep "x" 2000000) {:length false})\r')
            shell.expect("PAGER_EARLY")
            shell.expect("fnl[1]> ")
            reaped(root)
            assert b"Pager:" not in shell.transcript
            shell.send("42\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[2]> ")
            shell.close()
        finally:
            shell.cleanup()

        # Exercise a real pager as well as deterministic process fixtures.
        less = shutil.which("less")
        if less:
            shell = Shell("--color", "never", "--no-history", env={"PAGER": shlex.join([less, "-R"]), "LESS": ""})
            try:
                shell.expect("fnl[1]> ")
                shell.send("(page (h))\r")
                shell.expect("(END)")
                shell.send("q")
                shell.expect("fnl[1]> ")
                shell.send("42\r")
                shell.expect("\r\n42\r\n")
                shell.expect("fnl[2]> ")
                shell.close()
            finally:
                shell.cleanup()
        else:
            print("System less check skipped: not installed; fixture checks still run")

        for command, expected in [(str(root / "missing-pager"), "displaying plain output."),
                                  ("'unterminated", "displaying plain output."),
                                  (pager("fail"), "Pager exited with"),
                                  (" ", "Fino\r\n")]:
            shell = Shell("--color", "never", "--no-history", env={"PAGER": command})
            try:
                shell.expect("fnl[1]> ")
                shell.send("(page (h))\r")
                shell.expect(expected)
                shell.expect("fnl[1]> ")
                if command == pager("fail"):
                    reaped(root)
                shell.send("42\r")
                shell.expect("\r\n42\r\n")
                shell.expect("fnl[2]> ")
                shell.close()
            finally:
                shell.cleanup()

        # Startup files and scripts print plainly even with a controlling TTY.
        marker = root / "child.json"
        for filename, source in [("page.lua", "require('repl').page({answer=42})"),
                                 ("page.fnl", "(page {:answer 42})")]:
            marker.unlink(missing_ok=True)
            path = root / filename
            path.write_text(source)
            shell = Shell(str(path), env={"PAGER": pager()})
            try:
                shell.expect("{:answer 42}")
                _, status = os.waitpid(shell.pid, 0)
                shell.reaped = True
                assert os.waitstatus_to_exitcode(status) == 0, shell.transcript
                assert not marker.exists(), "script launched a pager"
            finally:
                shell.cleanup()
        path = root / "startup.fnl"
        path.write_text("(page (h))\n(local from-startup 42)\n")
        shell = Shell("--init", str(path), "--no-history", env={"PAGER": pager()})
        try:
            shell.expect("Fino\r\n")
            shell.expect("fnl[1]> ")
            assert not marker.exists(), "startup launched a pager"
            shell.send("from-startup\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[2]> ")
            shell.close()
        finally:
            shell.cleanup()

        # Background output waits behind the pager; on return it redraws the
        # next unfinished expression through the existing external printer.
        shell = Shell(executable=ROOT / "target/debug/examples/live", env={"PAGER": pager()})
        try:
            shell.expect("fnl[1]> ")
            shell.send("(page (h))\r")
            shell.expect("PAGER_READY")
            # No prompt/heartbeat may interleave while the child owns the screen.
            assert not select.select([shell.fd], [], [], 0.7)[0], shell.transcript
            assert b"[heartbeat]" not in shell.pending, shell.pending
            shell.send("q")
            shell.expect("PAGER_DONE")
            shell.expect("fnl[1]> ")
            reaped(root)
            shell.send("(+ 20")
            shell.expect("[heartbeat]")
            shell.send(" 22)\r")
            shell.expect("42")
            shell.expect("fnl[2]> ")
            shell.close()
        finally:
            shell.cleanup()
    print("Paging checks passed: help/inspection/live results, argv, early quit, Ctrl-C, recovery, scripts/startup, background output")


if __name__ == "__main__":
    check()
