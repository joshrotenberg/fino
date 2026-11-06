"""Executable shebangs and real terminal stdin/EOF/SIGINT boundaries."""
import errno
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess
import tempfile
import time

from terminal_pty import EXE, Shell


def finished(shell, expected):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        pid, status = os.waitpid(shell.pid, os.WNOHANG)
        if pid:
            shell.reaped = True
            assert os.waitstatus_to_exitcode(status) == expected, shell.transcript
            assert b'fnl[' not in shell.transcript, shell.transcript
            return
        if select.select([shell.fd], [], [], 0.02)[0]:
            try:
                shell.transcript += os.read(shell.fd, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
    raise AssertionError(f'runner did not exit: {shell.transcript!r}')


def check():
    with tempfile.TemporaryDirectory(prefix='fennel runner ') as tmp:
        root = Path(tmp)
        binaries = root / 'bin'
        binaries.mkdir()
        shutil.copy2(EXE, binaries / 'fino')
        env = dict(os.environ, PATH=str(binaries) + os.pathsep + os.environ['PATH'])
        (root / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        for name, header, code in [
            ('café tool', '#!/usr/bin/env fino', '(print (. arg 0) ...)'),
            ('lua tool', '#!/usr/bin/env -S fino --language lua', 'print(arg[0], ...)'),
            ('custom.suffix', '#!/usr/bin/env -S fino --language fennel', '(print (. arg 0) ...)'),
        ]:
            path = root / name
            path.write_text(header + '\n' + code + '\n')
            path.chmod(0o755)
            result = subprocess.run([str(path), 'two words', '--help', '$(touch NEVER)'], cwd=root,
                                    env=env, text=True, capture_output=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout == f'{path}\ttwo words\t--help\t$(touch NEVER)\n', result
        assert not (root / 'NEVER').exists()

        # A terminal - collects a single chunk until EOF without a REPL banner or
        # evaluating an earlier complete form before the rest has arrived.
        shell = Shell('-', 'hi', cwd=root, wait_exec=True)
        try:
            shell.send('(local café 40)\r(print (+ café 2) (. arg 0) ...)\r')
            shell.expect('(print (+ café 2) (. arg 0) ...)\r\n')
            assert b'42\t<stdin>' not in shell.transcript
            shell.send('\x04')
            shell.expect('42\t<stdin>\thi\r\n')
            finished(shell, 0)
        finally:
            shell.cleanup()

        # Ctrl-C while collecting source uses the OS signal policy; there is no
        # active evaluation to interrupt and it must not swallow the signal.
        shell = Shell('-', cwd=root, wait_exec=True)
        try:
            shell.send('(print :NOT_EXECUTED)\r')
            shell.expect('(print :NOT_EXECUTED)\r\n')
            shell.send('\x03')
            finished(shell, -signal.SIGINT)
            assert b'\r\nNOT_EXECUTED\r\n' not in shell.transcript
        finally:
            shell.cleanup()

        shell = Shell('-e', '(do (print :READ_READY) (print (io.read :l)))', cwd=root, wait_exec=True)
        try:
            shell.expect('READ_READY\r\n')
            shell.send('program input\r')
            shell.expect('program input\r\nprogram input\r\n')
            finished(shell, 0)
        finally:
            shell.cleanup()

        for args, source in [
            (['-e', '(do (print :RUNNING) (while true))'], None),
            (['--language', 'lua', '-e', "print('RUNNING'); while true do end"], None),
            (['-'], '(print :RUNNING) (while true)\r'),
            (['--language', 'lua', '-'], "print('RUNNING'); while true do end\r"),
        ]:
            shell = Shell(*args, cwd=root, wait_exec=True)
            try:
                if source:
                    shell.send(source)
                    shell.send('\x04')
                shell.expect('RUNNING\r\n')
                shell.send('\x03')
                shell.expect('evaluation interrupted')
                finished(shell, 130)
            finally:
                shell.cleanup()
    print('Runner PTY checks passed: real extensionless Fennel/Lua shebangs, argv, stdin EOF/chunk boundary, stdin cancellation, inline program input and executing SIGINT')


if __name__ == '__main__':
    check()
