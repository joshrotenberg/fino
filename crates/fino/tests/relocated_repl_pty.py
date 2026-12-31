"""Drive the relocated executable through a controlling terminal with an empty PATH."""
import errno
import fcntl
import os
import pty
import select
import struct
import subprocess
import sys
import termios
import time


def controlling_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def check(executable):
    master, slave = pty.openpty()
    pending = b""

    def read_terminal(deadline, goal):
        timeout = deadline - time.monotonic()
        if timeout <= 0 or not select.select([master], [], [], timeout)[0]:
            raise AssertionError(f"expected {goal!r}, saw {pending[-2000:]!r}")
        try:
            return os.read(master, 65536)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            return b""

    def expect(*needles):
        nonlocal pending
        deadline = time.monotonic() + 10
        while not all(needle in pending for needle in needles):
            data = read_terminal(deadline, needles)
            if not data:
                raise AssertionError(f"terminal closed before {needles!r}: {pending[-2000:]!r}")
            pending += data
        end = max(pending.index(needle) + len(needle) for needle in needles)
        matched, pending = pending[:end], pending[end:]
        return matched

    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 120, 0, 0))
        with subprocess.Popen(
            [executable, "coffee"],
            stdin=slave, stdout=slave, stderr=slave,
            env={"PATH": "", "TERM": "xterm-256color", "FINO_REPL": "1"},
            preexec_fn=controlling_terminal,
        ) as child:
            os.close(slave)
            slave = None
            try:
                expect(b"coffee 18.00")
                expect(b"fino=> ")
                os.write(master, b":help\r")
                expect(b"List REPL commands.", b":help EXPR", b":source EXPR",
                       b":inspect EXPR", b"Ctrl-D")
                expect(b"fino=> ")
                os.write(master, b":help refresh\r")
                expect(b"refresh (1 parameter)\r\nmain.luau:5\r\n")
                expect(b"fino=> ")
                os.write(master, b":quit\r")
                expect(b"unknown REPL command :quit")
                expect(b"fino=> ")
                for form, displayed in [(b"{1, 2, {3}}", "{1, 2, {…}}"), (b"{a = 1}", "{a = 1}")]:
                    os.write(master, form + b"\r")
                    expect(b"\r\n" + displayed.encode() + b"\r\n")
                    expect(b"fino=> ")
                os.write(master, b":inspect workspace\r")
                expect(b"label = \"coffee\"", b"price = 5", b"quantity = 4", b"total = 18")
                expect(b"fino=> ")
                # Complete names from the live prompt, the entry and Lua globals.
                os.write(master, b"promptAmount = 37\r")
                expect(b"fino=> ")
                for line, value in [
                    (b"promptAm\t + 5", b"42"),
                    (b"wor\t.quantity", b"4"),
                    (b"ref\t(workspace).quantity", b"4"),
                    (b"arg\t[1]", b'"coffee"'),
                    (b"type(pri\t)", b'"function"'),
                ]:
                    os.write(master, line + b"\r")
                    expect(b"\r\n" + value + b"\r\n")
                    expect(b"fino=> ")
                # Tab inside a name keeps the suffix already in the edit buffer.
                os.write(master, b"promptAmount" + b"\x1b[D" * 4 + b"\t\r")
                expect(b"\r\n37\r\n")
                expect(b"fino=> ")
                os.write(master, b"formatPrice = 19\r")
                expect(b"fino=> ")
                os.write(master, b"for\t + 1\r")
                expect(b"\r\n20\r\n")
                expect(b"fino=> ")
                os.write(master, b"function workspace:deduct(n) return self.quantity - n end\r")
                expect(b"fino=> ")
                fields = (b"workspace.deduct", b"workspace.label", b"workspace.price",
                          b"workspace.quantity", b"workspace.total")
                os.write(master, b"workspace.\t")
                assert b"workspace.note" not in expect(*fields)
                os.write(master, b"ded\t(workspace, 1)\r")
                expect(b"\r\n3\r\n")
                expect(b"fino=> ")
                os.write(master, b"workspace.\t")
                expect(*fields)
                # Ctrl-U clears the completed line before entering the edit.
                os.write(master, b'\x15workspace.note = "fresh"\r')
                expect(b"fino=> ")

                os.write(master, b"workspace.\t")
                expect(*fields, b"workspace.note")
                os.write(master, b"no\t\r")
                expect(b'"fresh"\r\n')
                expect(b"fino=> ")
                # Populate more than 2**16 distinct names without sending a large line.
                os.write(master, b'for n = 0, 65535 do workspace["field" .. n] = true end\r')
                expect(b"fino=> ")
                os.write(master, b"workspace.\t")
                expect(b"65542 matches", b"type a longer prefix")
                os.write(master, b"\x03")
                expect(b"fino=> ")
                os.write(master, b"workspace.note\r")
                expect(b'"fresh"\r\n')
                expect(b"fino=> ")
                # Up recalls the last complete form, and a multiline form as one entry.
                os.write(master, b"\x1b[A\r")
                expect(b'"fresh"\r\n')
                expect(b"fino=> ")
                os.write(master, b"if workspace.note then\r")
                expect(b"...=> ")
                os.write(master, b'print("recalled")\r')
                expect(b"...=> ")
                os.write(master, b"end\r")
                expect(b"recalled\r\n")
                expect(b"fino=> ")
                os.write(master, b"\x1b[A\r")
                expect(b"recalled\r\n")
                expect(b"fino=> ")

                os.write(master, b"do\r")
                expect(b"...=> ")
                os.write(master, b"\x1b[200~\xff")
                expect(b"invalid UTF-8 input", b"Press Ctrl-C to resume")
                expect(b"discard=> ")
                # Deliver the rest of the paste only after the decoder has failed.
                os.write(master, b'workspace.note = "oops"\r\x1b[201~')
                expect(b"discard=> ")
                os.write(master, b"\x03")
                expect(b"fino=> ")
                os.write(master, b"workspace.note\r")
                expect(b'"fresh"\r\n')
                expect(b"fino=> ")
                os.write(master, b"\x04")
                # Terminal restoration can block on undrained output on macOS.
                deadline = time.monotonic() + 10
                while data := read_terminal(deadline, "terminal EOF"):
                    pending = (pending + data)[-2000:]
                assert child.wait(timeout=max(0, deadline - time.monotonic())) == 0
            finally:
                if child.poll() is None:
                    child.kill()
    finally:
        os.close(master)
        if slave is not None:
            os.close(slave)


if __name__ == "__main__":
    check(sys.argv[1])
