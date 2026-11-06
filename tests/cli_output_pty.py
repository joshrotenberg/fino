"""CLI-owned output on real pipes/terminals, distinct from Lua/compiler I/O."""
import os
from pathlib import Path
import select
import resource
import signal
import subprocess
import tempfile

from runner_pty import finished
from terminal_pty import EXE, Shell


def closed_pipe(args, cwd, *, stderr_closed=False):
    reader, writer = os.pipe()
    os.close(reader)
    try:
        child = subprocess.Popen([str(EXE), *args], cwd=cwd,
                                 stdout=writer,
                                 stderr=writer if stderr_closed else subprocess.PIPE)
    finally:
        os.close(writer)
    try:
        _, error = child.communicate(timeout=10)
        return child.returncode, error
    finally:
        if child.poll() is None:
            child.kill()
            child.communicate()


def early_close(args, cwd, prefix):
    child = subprocess.Popen([str(EXE), *args], cwd=cwd,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        assert select.select([child.stdout], [], [], 10)[0], 'no output'
        assert child.stdout.readline().startswith(prefix)
        child.stdout.close()
        error = child.stderr.read() if child.wait(timeout=10) is not None else b''
        assert child.returncode == 0 and not error, (child.returncode, error)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        child.stdout.close()
        child.stderr.close()


def check():
    with tempfile.TemporaryDirectory(prefix='fino output café ') as tmp:
        root = Path(tmp)
        # Static help/listing must not construct a VM or load optional modules.
        (root / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        (root / 'tasks.fnl').write_text('(error :MODULE_MUST_NOT_RUN)')
        tasks = ''.join(f'\n[tasks.task{i:04}]\nmodule="tasks"\nfunction="run"\n'
                        f'description="{"x" * 4096}"\n' for i in range(300))
        (root / 'fino.toml').write_text('version=1\n' + tasks)
        commands = [(['--help'], b'Fino\n'),
                    (['--tasks'], b'Project: '),
                    (['--task-help', 'task0000'], b'task0000\n')]
        for args, prefix in commands:
            normal = subprocess.run([str(EXE), *args], cwd=root,
                                    capture_output=True, timeout=10)
            assert normal.returncode == 0 and not normal.stderr, normal
            assert normal.stdout.startswith(prefix) and normal.stdout.endswith(b'\n'), normal
            assert closed_pipe(args, root) == (0, b''), args
            early_close(args, root, prefix.split(b'\n')[0])

        # A long static help entry also forces partial writes before closure.
        (root / 'fino.toml').write_text('version=1\n[tasks.large]\nmodule="tasks"\n'
                                      'function="run"\ndescription="' + 'x' * 262144 + '"\n')
        early_close(['--task-help', 'large'], root, b'large\n')

        # Failures other than EPIPE remain failures; stderr failure cannot panic.
        def reject_file_writes():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))

        with (root / 'full-output').open('wb') as output:
            failed = subprocess.run([str(EXE), '--help'], cwd=root,
                                    stdout=output, stderr=subprocess.PIPE, timeout=10,
                                    preexec_fn=reject_file_writes)
        assert failed.returncode == 1 and failed.stderr, failed
        assert b'panicked' not in failed.stderr, failed
        assert closed_pipe(['--unknown'], root, stderr_closed=True) == (1, None)

        # Preserve Lua's explicit error checking and compiler artifact contract.
        assert closed_pipe(['-e', '(for [i 1 1000] (print (string.rep "x" 1024)))'], root) == (0, b'')
        assert closed_pipe(['-e', '(for [i 1 1000] (io.write (string.rep "x" 1024)))'], root) == (0, b'')
        status, error = closed_pipe(['-e', '(for [i 1 1000] (assert (io.write (string.rep "x" 1024))))'], root)
        assert status == 1 and b'Broken pipe' in error and b'panicked' not in error, (status, error)
        status, error = closed_pipe(['--compile', '-e', '42'], root)
        assert status == 1 and b'Broken pipe' in error and b'panicked' not in error, (status, error)

        shell = Shell('--help', cwd=root, repl_flags=False)
        try:
            shell.expect('Usage: fino')
            shell.expect('Show this help')
            finished(shell, 0)
        finally:
            shell.cleanup()
    print('CLI output checks passed: help/listing, closed and early-exit pipes, terminal output, non-pipe failures, closed stderr and unchanged Lua/compiler contracts')


if __name__ == '__main__':
    check()
