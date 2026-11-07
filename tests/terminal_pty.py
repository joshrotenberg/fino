"""Unix terminal acceptance checks; run after cargo build (no third-party Python deps)."""
if not __debug__:
    raise SystemExit("Acceptance checks require enabled Python assertions. Remove -O/-OO and set PYTHONOPTIMIZE=0.")

import errno
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parents[1]
EXE = ROOT / "target/debug/fino"


class Shell:
    def __init__(self, *args, executable=None, env=None, cwd=None, repl_flags=True, wait_exec=False):
        ready = os.pipe() if wait_exec else None
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            if ready:
                os.close(ready[0])
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
            os.chdir(cwd or ROOT)
            os.environ["TERM"] = "xterm-256color"
            os.environ.update(env or {})
            exe = str(executable or EXE)
            os.execv(exe, [exe, *(["--no-init"] if repl_flags else []), *args])
        if ready:
            os.close(ready[1])
            # Non-inheritable pipe closes at exec (or child failure). Tests that
            # send signals without a banner must not hit Python's post-fork setup.
            try:
                assert select.select([ready[0]], [], [], 10)[0], 'child did not exec'
                assert os.read(ready[0], 1) == b''
            finally:
                os.close(ready[0])
        self.pending = b""
        self.transcript = b""
        self.reaped = False

    def send(self, text):
        os.write(self.fd, text.encode())

    def expect(self, needle, timeout=10):
        needle = needle.encode() if isinstance(needle, str) else needle
        end = time.monotonic() + timeout
        while needle not in self.pending:
            remaining = end - time.monotonic()
            if remaining <= 0:
                raise AssertionError(f"missing {needle!r}; transcript: {self.transcript!r}")
            if not select.select([self.fd], [], [], remaining)[0]:
                continue
            try:
                data = os.read(self.fd, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                data = b""
            if not data:
                raise AssertionError(f"shell ended before {needle!r}: {self.transcript!r}")
            self.pending += data
            self.transcript += data
        offset = self.pending.index(needle) + len(needle)
        self.pending = self.pending[offset:]

    def close(self):
        self.send(",exit\r")
        end = time.monotonic() + 10
        while time.monotonic() < end:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.reaped = True
                assert os.waitstatus_to_exitcode(status) == 0, self.transcript
                return
            # Drain output so terminal shutdown cannot block on a full PTY.
            if select.select([self.fd], [], [], 0.05)[0]:
                try:
                    self.transcript += os.read(self.fd, 65536)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
        raise AssertionError("shell did not exit")

    def cleanup(self):
        if not self.reaped:
            os.kill(self.pid, signal.SIGTERM)
            os.waitpid(self.pid, 0)
        os.close(self.fd)


def check():
    with tempfile.TemporaryDirectory(prefix="fennel-terminal-") as tmp:
        history = str(Path(tmp) / "history")
        shell = Shell("--color", "never", "--history", history)
        try:
            shell.expect("fnl[1]> ")
            shell.send("(local alphabet 20)\r")
            shell.expect("fnl[2]> ")
            shell.send("(+ alph\t 22)\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[3]> ")
            shell.send("(+ 1\r")
            shell.send(" 2)\r")
            shell.expect("\r\n3\r\n")
            shell.expect("fnl[4]> ")
            shell.send("(+ 1")
            shell.send("\x03")
            shell.expect("Input cleared.")
            shell.expect("fnl[4]> ")
            shell.send("\x1b[200~(+ 10\n 32)\x1b[201~\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[5]> ")
            shell.send('(local t (setmetatable {} {:__pairs (fn [] (error :boom))}))\r')
            shell.expect("fnl[6]> ")
            shell.send("t.\t")
            shell.send("\x03")
            shell.expect("Input cleared.")
            shell.expect("fnl[6]> ")
            shell.send('(coroutine.yield "read" 0)\r')
            shell.expect("Runtime error: cannot yield")
            shell.expect("fnl[6]> ")
            shell.send('(error "input cancelled" 0)\r')
            shell.expect("Runtime error: input cancelled")
            shell.expect("fnl[6]> ")
            shell.send("\x1b[200~(+ 10\n 32)\x1b[201~\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[7]> ")
            shell.close()
        finally:
            shell.cleanup()
        assert "alphabet" in Path(history).read_text(), "history was not saved"

        # Up twice skips the saved ,exit command and recalls the multiline paste.
        shell = Shell("--color", "never", "--history", history)
        try:
            shell.expect("fnl[1]> ")
            shell.send("\x10\x10\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[2]> ")
            # Ctrl-R searches persisted history and executes the found expression.
            shell.send("\x12(+ 10\r")
            shell.expect("\r\n42\r\n")
            shell.expect("fnl[3]> ")
            shell.close()
        finally:
            shell.cleanup()

        shell = Shell("--color", "always", "--no-history")
        try:
            shell.expect("fnl[1]> ")
            shell.send("(+ 20 22)\r")
            shell.expect("\x1b[33m42\x1b[0m")
            shell.expect("fnl[2]> ")
            shell.close()
        finally:
            shell.cleanup()
    print("PTY checks passed: Tab, multiline editing/paste, Ctrl-C, history/reverse search, colors, error recovery")


if __name__ == "__main__":
    check()
