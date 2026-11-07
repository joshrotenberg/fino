"""Version identity through real option, process, output and terminal boundaries."""
from pathlib import Path
import resource
import shutil
import signal
import subprocess
import tempfile
import tomllib

from cli_output_pty import closed_pipe, early_close
from runner_pty import finished
from terminal_pty import EXE, ROOT, Shell


def check():
    package = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']
    expected = f"fino {package['version']}\n"
    with tempfile.TemporaryDirectory(prefix='fino version café ; ') as tmp:
        root = Path(tmp)
        marker = root / 'UNEXPECTED_EFFECT'
        source = f'(local f (assert (io.open "{marker}" :w))) (f:write :RAN) (f:close) (error :MUST_NOT_RUN)'
        (root / 'fino.fnl').write_text(source)
        (root / 'fino.toml').write_text('THIS IS INVALID TOML')
        (root / '.repl.fnl').write_text(source)
        (root / 'init.fnl').write_text(source)
        destination = root / 'kept.lua'
        destination.write_text('KEEP')

        def run(*args, cwd=root, input=None, executable=EXE):
            return subprocess.run([str(executable), *map(str, args)], cwd=cwd, input=input,
                                  text=True, capture_output=True, timeout=10)

        def version(*args, **kwargs):
            result = run(*args, **kwargs)
            assert result.returncode == 0 and result.stdout == expected and not result.stderr, result

        version('--version')
        prefixes = [[], ['--no-init', '--no-history'], ['-i'], ['--check'], ['--compile'],
                    ['--project', root], ['--project', root / 'absent'], ['--tasks'],
                    ['--task-help', 'unavailable'], ['--init', root / 'init.fnl'],
                    ['--history', root / 'history'], ['--language', 'lua'],
                    ['--compile', '-o', destination], ['--color', 'always']]
        for prefix in prefixes:
            version(*prefix, '--version')
        for suffix in [['--help'], ['--unknown'], ['--project'], ['--task'],
                       ['--version'], ['absent.fnl'], ['-e']]:
            version('--version', *suffix)
        invalid_prefixes = [['--unknown'], ['--color', 'invalid'], ['--language', 'invalid'],
                            ['--project', 'a', '--project', 'b'], ['--tasks', '--tasks']]
        for prefix in invalid_prefixes:
            result = run(*prefix, '--version')
            assert result.returncode == 1 and result.stderr and not result.stdout, result
        for help_flag in ['--help', '-h']:
            result = run(help_flag, '--version')
            assert result.returncode == 0 and not result.stderr, result
            assert 'Show the Fino package version' in result.stdout, result
        assert destination.read_text() == 'KEEP' and not marker.exists()
        assert not (root / 'history').exists()

        # Keep stdin open while waiting for the version process to exit.
        child = subprocess.Popen([str(EXE), '--version'], cwd=root,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            assert child.wait(timeout=5) == 0
            assert child.stdout.read() == expected.encode() and child.stderr.read() == b''
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            child.stdin.close()
            child.stdout.close()
            child.stderr.close()

        assert closed_pipe(['--version'], root) == (0, b'')
        assert closed_pipe(['--version'], root, stderr_closed=True) == (0, None)
        early_close(['--version'], root, b'fino ')

        def reject_file_writes():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))

        for stderr in [subprocess.PIPE, subprocess.DEVNULL]:
            with (root / 'full-output').open('wb') as output:
                result = subprocess.run([str(EXE), '--version'], cwd=root, stdout=output,
                                        stderr=stderr, preexec_fn=reject_file_writes, timeout=10)
            assert result.returncode == 1 and b'panicked' not in (result.stderr or b''), result
            if stderr == subprocess.PIPE:
                assert result.stderr, result

        copied = root / 'renamed executable'
        shutil.copy2(EXE, copied)
        version('--version', executable=copied)
        shell = Shell('--version', cwd=root, repl_flags=False)
        try:
            shell.expect(expected.rstrip() + '\r\n')
            finished(shell, 0)
        finally:
            shell.cleanup()

        # Source/task boundaries and values keep literal version-shaped strings.
        (root / 'fino.fnl').unlink()
        (root / 'fino.toml').write_text('version=1\n[tasks.echo]\nmodule="echo"\nfunction="run"\n')
        (root / 'echo.lua').write_text('return {run=function(...) print(...) end}')
        (root / 'echo.fnl').write_text('(print ...)')
        (root / '--version').write_text('(print :FILE)')
        literal_cases = [(['echo.fnl', '--version'], None),
                         (['--language', 'lua', '-e', 'print(...)', '--version'], None),
                         (['-e', '(print ...)', '--version'], None),
                         (['-', '--version'], '(print ...)\n'),
                         (['--task', 'echo', '--version'], None)]
        for args, input in literal_cases:
            result = run(*args, input=input)
            assert result.returncode == 0 and result.stdout == '--version\n' and not result.stderr, result
        result = run('--', '--version')
        assert result.returncode == 0 and result.stdout == 'FILE\n' and not result.stderr, result
        result = run('--init', '--version', '-e', '(print :INLINE)')
        assert result.returncode == 0 and result.stdout == 'INLINE\n' and not result.stderr, result
        for option in ['--language', '--color', '--task', '--task-help']:
            result = run(option, '--version')
            assert result.returncode == 1 and result.stderr and not result.stdout, result
        version('--history', '--version', '--version')
        version('-o', '--version', '--version')
        value_directory = root / 'value-directory'
        (value_directory / '--version').mkdir(parents=True)
        (value_directory / '--version/fino.toml').write_text('version=1')
        result = run('--project', '--version', '--tasks', cwd=value_directory)
        assert result.returncode == 0 and result.stdout.startswith('Project: ') and not result.stderr, result
        assert not marker.exists() and destination.read_text() == 'KEEP'
    print('Version checks passed with Cargo metadata, informational precedence, literal boundaries/values, poisoned setup, unread stdin, copied executable, PTY and native output failures')


if __name__ == '__main__':
    check()
