"""Data-only discovery/help, real task invocation, cwd/paths and REPL handoff."""
from pathlib import Path
import subprocess
import tempfile

from terminal_pty import EXE, Shell


def run(cwd, *args, input=None):
    return subprocess.run([str(EXE), *map(str, args)], cwd=cwd, input=input,
                          capture_output=True, text=True, timeout=10)


def good(result, expected):
    assert result.returncode == 0 and not result.stderr, result
    assert result.stdout == expected, result


def ask(shell, code, expected):
    shell.send(code + '\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino project ; ? café ') as tmp:
        root = Path(tmp)
        src = root / 'src'
        src.mkdir()
        nested = root / 'nested/deeper'
        nested.mkdir(parents=True)
        caller = root / 'elsewhere'
        caller.mkdir()
        (root / 'fino.toml').write_text('''version=1
paths=['src','not-installed']
[tasks.alpha]
module='tasks'
function='run'
description='Return live data.'
args=['ARG...']
[tasks.unavailable]
module='missing.dependency'
function='work'
description='Optional task.'
''')
        marker = root / 'module-loaded'
        (src / 'tasks.fnl').write_text('''(local f (assert (io.open "module-loaded" :w)))
(f:write :LOADED) (f:close)
{:run (fn [...]
  "Ordinary task function."
  (print :BODY (. arg 0) ...)
  (values {:args [...] :answer 42} nil false nil))}
''')
        (nested / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        result = run(nested, '--tasks')
        assert result.returncode == 0 and not result.stderr, result
        assert result.stdout.index('alpha ARG...') < result.stdout.index('unavailable'), result
        assert 'Optional task.' in result.stdout and 'BODY' not in result.stdout, result
        help_result = run(caller, '--project', root, '--task-help', 'alpha')
        assert help_result.returncode == 0 and 'Function: tasks.run' in help_result.stdout, help_result
        assert not list(root.rglob('module-loaded'))
        good(run(nested, '--task', 'alpha', 'two words', '--help'),
             'BODY\t<task:alpha>\ttwo words\t--help\n')
        assert (nested / 'module-loaded').read_text() == 'LOADED'
        assert not marker.exists()  # invocation did not chdir to the project

        shell = Shell('--no-history', '--color', 'never', '-i', '--task', 'alpha', 'hello',
                      cwd=nested)
        try:
            shell.expect('BODY\t<task:alpha>\thello')
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.ans\t', '\r\n42\r\n')
            ask(shell, 'script-results.n', '\r\n4\r\n')
            ask(shell, '(values (. script-results 2) (. script-results 3) (. script-results 4))',
                '\r\nnil\tfalse\tnil\r\n')
            ask(shell, '(local tasks (require :tasks))', '\r\nnil\r\n')
            ask(shell, '(h tasks.run)', 'Ordinary task function.')
            ask(shell, '(s tasks.run)', ':run (fn [...]')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            shell.close()
        finally:
            shell.cleanup()

        # Explicit project roots also work for scripts, REPL and compile-time macros.
        (src / 'value.fnl').write_text('42')
        (caller / 'file.lua').write_text('local value=require("value"); print(value)')
        good(run(caller, '--project', root, 'file.lua'), '42\n')
        (caller / 'fino.toml').write_text('INVALID TOML')
        good(run(caller, '-e', '(print :UNCHANGED)'), 'UNCHANGED\n')
        good(run(caller, '--check', '-e', '(print :BODY_MUST_NOT_RUN)'), '')
        good(run(caller, '--compile', '-e', '42'), 'return 42\n')
        (nested / 'module-loaded').unlink()
        code = '(local tasks (require :tasks)) (tasks.run)'
        good(run(nested, '--project', root, '--check', '-e', code), '')
        compiled = run(nested, '--project', root, '--compile', '-e', code)
        assert compiled.returncode == 0 and not compiled.stderr and 'require' in compiled.stdout, compiled
        assert not (nested / 'module-loaded').exists()
        (src / 'twice.fnlm').write_text('{:twice (fn [x] `(+ ,x ,x))}')
        good(run(caller, '--project', root, '--check', '-e',
                 '(import-macros {:twice twice} :twice) (twice 21)'), '')
        failed = run(caller, '--tasks')
        assert failed.returncode == 1 and 'project' in failed.stderr, failed
        for flags in [('--tasks', '-e', '42'), ('--check', '--task', 'alpha'),
                      ('--compile', '--task', 'alpha'), ('--tasks', '-i')]:
            failed = run(nested, *flags)
            assert failed.returncode == 1 and not failed.stdout, failed
        missing = run(nested, '--task', 'unavailable')
        assert missing.returncode == 1 and 'missing.dependency' in missing.stderr, missing

        (src / 'tasks.fnl').write_text('{:run 42}')
        missing = run(nested, '--task', 'alpha')
        assert missing.returncode == 1 and 'task export must be a function' in missing.stderr, missing

        (src / 'tasks.fnl').write_text('{:run (fn [] (print :STARTED) (while true))}')
        shell = Shell('--task', 'alpha', cwd=nested, wait_exec=True)
        try:
            shell.expect('STARTED')
            shell.send('\x03')
            shell.expect('evaluation interrupted')
            from runner_pty import finished
            finished(shell, 130)
        finally:
            shell.cleanup()
    print('Project checks passed: static listing/help, discovery/override, no eager dependencies, ordinary functions/args/cwd, live returns/help/source and cancellation')


if __name__ == '__main__':
    check()
