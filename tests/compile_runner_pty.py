"""Compiler stdout/stderr, actual shell artifacts, terminal EOF and SIGINT."""
from pathlib import Path
import os
import resource
import signal
import subprocess
import tempfile

from runner_pty import finished
from terminal_pty import EXE, Shell


def check():
    with tempfile.TemporaryDirectory(prefix='fennel compile ') as tmp:
        root = Path(tmp)
        (root / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        source = root / 'task'
        source.write_text('''#!/usr/bin/env runner
(macro twice [x] `(+ ,x ,x))
(eval-compiler (print :COMPILER_MESSAGE))
(print (twice 21) (. arg 1))
''')
        artifact = root / 'generated.lua'
        # A real destination file receives only Lua, even when the compiler's
        # native print runs with stdout's C buffering configured for a file.
        with artifact.open('wb') as output:
            result = subprocess.run([str(EXE), '--compile', str(source)], cwd=root,
                                    stdout=output, stderr=subprocess.PIPE, timeout=10)
        assert result.returncode == 0, result
        assert result.stderr == b'COMPILER_MESSAGE\n', result
        assert b'COMPILER_MESSAGE' not in artifact.read_bytes()
        result = subprocess.run([str(EXE), str(artifact), 'hi'], cwd=root,
                                capture_output=True, timeout=10)
        assert result.returncode == 0 and not result.stderr, result
        assert result.stdout == b'42\thi\n', result

        # Named output is silent, byte-identical to stdout emission, and can be
        # executed normally. Terminal EOF commits only after source completion.
        named = root / 'named café.lua'
        result = subprocess.run([str(EXE), '--compile', '-o', str(named), str(source)],
                                cwd=root, capture_output=True, timeout=10)
        assert result.returncode == 0 and not result.stdout, result
        assert result.stderr == b'COMPILER_MESSAGE\n', result
        assert named.read_bytes() == artifact.read_bytes()
        shell = Shell('--compile', '-o', str(named), '-', cwd=root, wait_exec=True)
        try:
            shell.send('42\r')
            shell.expect('42\r\n')
            assert named.read_bytes() == artifact.read_bytes()
            shell.send('\x04')
            finished(shell, 0)
            assert named.read_bytes() == b'return 42\n'
            assert b'return 42' not in shell.transcript, shell.transcript
        finally:
            shell.cleanup()

        # An interrupted compiler leaves both existing and absent destinations
        # alone, with no staging files left behind.
        for target in [named, root / 'not-created.lua']:
            prior = target.read_bytes() if target.exists() else None
            shell = Shell('--compile', '-o', str(target), '-e',
                          '(eval-compiler (print :COMPILING) (while true))',
                          cwd=root, wait_exec=True)
            try:
                shell.expect('COMPILING\r\n')
                shell.send('\x03')
                shell.expect('evaluation interrupted')
                finished(shell, 130)
                assert (target.read_bytes() if target.exists() else None) == prior
                assert not list(root.glob('.fennel-compile-*'))
            finally:
                shell.cleanup()

        # Recheck the destination after compilation: a concurrent user edit can
        # replace it with a directory while a compiler macro waits on a file.
        gate_path = root / 'compile-gate'
        os.mkfifo(gate_path)
        gate_fd = os.open(gate_path, os.O_RDWR | os.O_NONBLOCK)
        gate = '''(eval-compiler
          (print :COMPILE_WAITING)
          (local input (assert (io.open "compile-gate" :r)))
          (input:read :l) (input:close)) 42'''
        shell = Shell('--compile', '-o', str(named), '-e', gate, cwd=root, wait_exec=True)
        backup = root / 'prior.lua'
        try:
            shell.expect('COMPILE_WAITING\r\n')
            named.rename(backup)
            named.mkdir()
            os.write(gate_fd, b'continue\n')
            shell.expect('output must be a regular file')
            finished(shell, 1)
            assert named.is_dir() and backup.read_bytes() == b'return 42\n'
            assert not list(root.glob('.fennel-compile-*'))
        finally:
            shell.cleanup()
            os.close(gate_fd)

        # A special-file destination must fail promptly, never block opening a
        # FIFO as if it were an output stream.
        fifo = root / 'pipe.lua'
        os.mkfifo(fifo)
        result = subprocess.run([str(EXE), '--compile', '-o', str(fifo), '-e', '42'],
                                cwd=root, capture_output=True, timeout=10)
        assert result.returncode == 1 and not result.stdout, result
        assert b'output must be a regular file' in result.stderr, result

        # Force a real partial staging-file write followed by EFBIG, rather than
        # only testing validation failures. The limit applies to this child only.
        limited = root / 'limited.lua'
        limited.write_bytes(b'KEEP')

        def limit_output_file():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (16, 16))

        result = subprocess.run([str(EXE), '--compile', '-o', str(limited), '-e',
                                 '(values "more than sixteen bytes of emitted Lua")'],
                                cwd=root, capture_output=True, timeout=10,
                                preexec_fn=limit_output_file)
        assert result.returncode == 1 and not result.stdout, result
        assert b'output ' in result.stderr and b'panicked' not in result.stderr, result
        assert limited.read_bytes() == b'KEEP'
        assert not list(root.glob('.fennel-compile-*'))

        shell = Shell('--compile', '-', cwd=root, wait_exec=True)
        try:
            shell.send('(eval-compiler (print :COMPILING)) (print :RUN_TIME)\r')
            shell.expect('(print :RUN_TIME)\r\n')
            shell.send('\x04')
            shell.expect('return print("RUN_TIME")\r\n')
            finished(shell, 0)
            assert b'return print("RUN_TIME")\r\n' in shell.transcript, shell.transcript
            assert b'COMPILING\r\n' in shell.transcript, shell.transcript
            assert b'\r\nRUN_TIME\r\n' not in shell.transcript, shell.transcript
        finally:
            shell.cleanup()

        # Program stdin remains unused; compilation of blocking runtime code ends.
        shell = Shell('--compile', '-e', '(io.read :a) (while true)', cwd=root, wait_exec=True)
        try:
            finished(shell, 0)
        finally:
            shell.cleanup()

        shell = Shell('--compile', '-', cwd=root, wait_exec=True)
        try:
            shell.send('(print :NOT_COMPILED)\r')
            shell.expect('(print :NOT_COMPILED)\r\n')
            shell.send('\x03')
            finished(shell, -signal.SIGINT)
        finally:
            shell.cleanup()

        shell = Shell('--compile', '-e',
                      '(eval-compiler (print :COMPILING) (while true)) (print :NEVER)',
                      cwd=root, wait_exec=True)
        try:
            shell.expect('COMPILING\r\n')
            shell.send('\x03')
            shell.expect('evaluation interrupted')
            finished(shell, 130)
        finally:
            shell.cleanup()

        # An early downstream close is a write failure, not a panic or a hang.
        # Feed enough output that a successful write cannot race the reader close.
        child = subprocess.Popen([str(EXE), '--compile', '-'], cwd=root,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE)
        child.stdout.close()
        child.stdin.write(('(values "' + 'x' * 100000 + '")').encode())
        child.stdin.close()
        status = child.wait(timeout=10)
        error = child.stderr.read()
        child.stderr.close()
        assert status == 1 and b'Broken pipe' in error and b'panicked' not in error, (status, error)
    print('Compile runner PTY checks passed: redirected/named Lua artifacts, compiler stderr, terminal EOF, named-output cancellation/commit validation/write rollback, FIFO rejection, skipped program input, source/compile cancellation and closed output pipe')


if __name__ == '__main__':
    check()
