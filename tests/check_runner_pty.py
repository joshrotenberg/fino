"""Check-mode terminal EOF, non-execution and compiler cancellation boundaries."""
from pathlib import Path
import signal
import tempfile

from runner_pty import finished
from terminal_pty import Shell


def check():
    with tempfile.TemporaryDirectory(prefix='fennel check ') as tmp:
        root = Path(tmp)
        (root / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        # Real terminal source collection waits for EOF; a complete earlier form
        # is never executed, and incomplete trailing source still fails checking.
        for source, status in [
            ('(print :BODY_MUST_NOT_RUN) (while true)', 0),
            ('(print :BODY_MUST_NOT_RUN)\n(', 1),
        ]:
            shell = Shell('--check', '-', cwd=root, wait_exec=True)
            try:
                shell.send(source.replace('\n', '\r') + '\r')
                shell.expect(source.splitlines()[-1] + '\r\n')
                assert b'fnl[' not in shell.transcript
                shell.send('\x04')
                if status:
                    shell.expect('Parse error:')
                    shell.expect('<stdin>:3:1')
                finished(shell, status)
                assert b'\r\nBODY_MUST_NOT_RUN\r\n' not in shell.transcript
            finally:
                shell.cleanup()

        # Inline/file checks do not read program stdin, even for blocking code.
        for args in [
            ['-e', '(io.read :a) (while true)'],
            ['--language', 'lua', '-e', "io.read('*a'); while true do end"],
        ]:
            shell = Shell('--check', *args, cwd=root, wait_exec=True)
            try:
                finished(shell, 0)
            finally:
                shell.cleanup()

        # Stdin collection has no evaluation handler yet, so Ctrl-C keeps its
        # existing default OS signal policy rather than waiting for compiler work.
        shell = Shell('--check', '-', cwd=root, wait_exec=True)
        try:
            shell.send('(print :NOT_COMPILED)\r')
            shell.expect('(print :NOT_COMPILED)\r\n')
            shell.send('\x03')
            finished(shell, -signal.SIGINT)
        finally:
            shell.cleanup()

        # Actual compile-time code runs and is cooperatively interruptible. Body
        # code still never runs, and cancellation cannot enter a prompt.
        shell = Shell('--check', '-e',
                      '(eval-compiler (print :COMPILING) (while true)) (print :NEVER)',
                      cwd=root, wait_exec=True)
        try:
            shell.expect('COMPILING\r\n')
            shell.send('\x03')
            shell.expect('evaluation interrupted')
            finished(shell, 130)
        finally:
            shell.cleanup()
    print('Check runner PTY checks passed: terminal EOF, syntax diagnostics, skipped script body/program stdin, source cancellation and compiler SIGINT')


if __name__ == '__main__':
    check()
