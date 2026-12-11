"""Check script input and Ctrl-C while the same interactive workspace stays live."""
import errno
import fcntl
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import termios
import time


def controlling_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def check(executable, entry, terminal):
    master, slave = pty.openpty()
    pending = b""

    def read(deadline):
        timeout = deadline - time.monotonic()
        if timeout <= 0 or not select.select([master], [], [], timeout)[0]:
            raise AssertionError(f"timed out reading terminal: {pending[-2000:]!r}")
        try:
            return os.read(master, 65536)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            return b""

    def expect(marker):
        nonlocal pending
        deadline = time.monotonic() + 8
        while marker not in pending:
            data = read(deadline)
            if not data:
                raise AssertionError(f"terminal closed before {marker!r}: {pending[-2000:]!r}")
            pending += data
        pending = pending.split(marker, 1)[1]

    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 120, 0, 0))
        settings = termios.tcgetattr(slave)
        settings[6][termios.VERASE] = b"\x7f"
        termios.tcsetattr(slave, termios.TCSANOW, settings)
        with subprocess.Popen(
            [executable, "-i", entry],
            stdin=slave, stdout=slave, stderr=slave,
            env={"PATH": "", "TERM": terminal},
            preexec_fn=controlling_terminal,
        ) as child:
            os.close(slave)
            slave = None
            try:
                expect(b"fino=> ")
                if terminal == "dumb":
                    os.write(master, b"nextLine(ctx)\nscript input\nworkspace.quantity\n")
                    expect(b'"script input"\r\n')
                    expect(b"fino=> 4\r\n")
                    expect(b"fino=> ")
                    os.write(master, b"1 + 9\x082\n")
                    expect(b"3\r\n")
                    expect(b"fino=> ")
                else:
                    os.write(master, b'require("@fino/task").with_timeout(ctx, 0.5, function() '
                             b'print("awaiting byte"); workspace.readOK, workspace.readError = pcall(ctx.io.read, 1) end)\r')
                    expect(b"\r\nawaiting byte\r\n")
                    expect(b"evaluation deadline exceeded")
                    expect(b"fino=> ")
                    os.write(master, b'workspace.readOK == false and string.find(tostring(workspace.readError), '
                             b'"evaluation deadline exceeded", 1, true) ~= nil\r')
                    expect(b"\r\ntrue\r\n")
                    expect(b"fino=> ")
                    for native_read, expected in [
                        (b"nextLine(ctx)", b'"fresh input"\r\n'),
                        (b"nextBytes(ctx, 128)", b'"fresh input\\n"\r\n'),
                    ]:
                        os.write(master, b'workspace.quantity = 6; print("waiting"); ' + native_read + b"\r")
                        expect(b"\r\nwaiting\r\n")
                        assert not pending
                        assert not select.select([master], [], [], 0.1)[0], "read did not wait for stdin"
                        # Queue a line while the child is stopped, then let Ctrl-C
                        # flush it before the reader can take it.
                        child.send_signal(signal.SIGSTOP)
                        _, status = os.waitpid(child.pid, os.WUNTRACED)
                        assert os.WIFSTOPPED(status)
                        os.write(master, b"discard me\r\x03")
                        child.send_signal(signal.SIGCONT)
                        expect(b"evaluation interrupted")
                        expect(b"fino=> ")
                        os.write(master, b'(function() print("reading"); return ' + native_read + b" end)()\r")
                        expect(b"\r\nreading\r\n")
                        os.write(master, b"fresh input\r")
                        expect(expected)
                        expect(b"fino=> ")
                        os.write(master, b'(function() print("waiting for EOF"); return ' + native_read + b" end)()\r")
                        expect(b"\r\nwaiting for EOF\r\n")
                        os.write(master, b"\x04")
                        expect(b"nil\r\n")
                        expect(b"fino=> ")
                    os.write(master, b"workspace.quantity\r")
                    expect(b"\r\n6\r\n")
                    expect(b"fino=> ")
                os.write(master, b"\x04")
                # Rustyline may wait for terminal output to drain on exit.
                deadline = time.monotonic() + 8
                while read(deadline):
                    pass
                assert child.wait(timeout=max(0, deadline - time.monotonic())) == 0
            finally:
                if child.poll() is None:
                    child.kill()
    finally:
        os.close(master)
        if slave is not None:
            os.close(slave)


if __name__ == "__main__":
    for terminal in ("xterm-256color", "dumb"):
        check(*sys.argv[1:], terminal)
