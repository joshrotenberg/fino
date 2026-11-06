"""Executable project discovery, effect boundaries, live dispatch and host use."""
import json
import os
from pathlib import Path
import resource
import shutil
import signal
import subprocess
import sys
import tempfile

from cli_output_pty import closed_pipe
from runner_pty import finished
from terminal_pty import EXE, ROOT, Shell


def run(cwd, *args, env=None):
    return subprocess.run([str(EXE), *map(str, args)], cwd=cwd, env=env,
                          capture_output=True, text=True, timeout=15)


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino fnl ; ? café ') as tmp:
        root = Path(tmp)
        project, caller = root / 'project', root / 'caller'
        (project / 'src').mkdir(parents=True)
        caller.mkdir()
        nested = project / 'nested/deeper'
        nested.mkdir(parents=True)
        config = project / 'fino.fnl'
        source = '''(local setup (assert (io.open "setup.log" :a)))
(setup:write "setup\\n") (setup:close)
(print :CONFIG_SETUP)
((. (require :repl) :emit) :CONFIG_QUEUED)
(local state {:calls 0})
(fn alpha [...]
  "Retain project-local state and exact task returns."
  (set state.calls (+ state.calls 1))
  (local body (assert (io.open "body.log" :a)))
  (body:write "body\\n") (body:close)
  (print :BODY (. arg 0) ...)
  (values {: state :args [...] :run alpha :late (fn [] (local value (require :late)) value)} nil false nil))
{:version 1 :paths ["src" "missing-optional"]
 :tasks {:alpha {:run alpha :description "Live alpha." :args ["ARG..."]}
         :optional {:description "An optional task." :run (fn [] (require :MISSING_OPTIONAL))}}}
'''
        config.write_text(source)
        (project / 'src/late.fnl').write_text('42')
        (nested / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')

        def select(*args):
            return run(caller, '--project', config, *args)

        def logs(cwd, name):
            p = cwd / name
            return p.read_text().splitlines() if p.exists() else []

        for args in [('--tasks',), ('--task-help', 'alpha'), ('--task-help', 'optional')]:
            before = len(logs(caller, 'setup.log'))
            result = select(*args)
            assert result.returncode == 0 and not result.stderr, result
            label = 'Project:' if args[0] == '--tasks' else ('alpha ARG...' if args[1] == 'alpha' else 'optional')
            assert result.stdout.count('CONFIG_SETUP') == result.stdout.count('CONFIG_QUEUED') == 1, result
            assert result.stdout.index('CONFIG_SETUP') < result.stdout.index(label), result
            assert result.stdout.index('CONFIG_QUEUED') < result.stdout.index(label), result
            assert len(logs(caller, 'setup.log')) == before + 1 and logs(caller, 'body.log') == []
            if args[0] == '--tasks':
                assert result.stdout.index('alpha ARG...') < result.stdout.index('optional'), result
            elif args[1] == 'alpha':
                assert 'Function: tasks.alpha.run' in result.stdout, result
        assert not (project / 'setup.log').exists()  # data cwd stays at caller
        result = run(nested, '--tasks')
        assert result.returncode == 0 and str(config) in result.stdout, result
        assert logs(nested, 'setup.log') == ['setup'] and not logs(nested, 'body.log')
        unknown = select('--task-help', 'missing')
        assert unknown.returncode == 1 and 'unknown task: missing' in unknown.stderr, unknown
        assert 'CONFIG_SETUP' in unknown.stdout and 'BODY' not in unknown.stdout, unknown

        literal = ['two words', '--help', '-i', '--project', '--']
        result = select('--task', 'alpha', *literal)
        assert result.returncode == 0 and not result.stderr, result
        assert result.stdout.endswith('BODY\t<task:alpha>\t' + '\t'.join(literal) + '\n'), result
        assert logs(caller, 'body.log') == ['body']

        for embedded in [False, True]:
            if embedded:
                shell = Shell(str(config), 'alpha', 'Ada', executable=ROOT / 'target/debug/examples/embed_project',
                              repl_flags=False, cwd=caller)
            else:
                shell = Shell('--no-history', '--color', 'never', '--project', str(config),
                              '-i', '--task', 'alpha', 'Ada', cwd=caller)
            try:
                shell.expect('CONFIG_SETUP')
                shell.expect('BODY\t<task:alpha>\tAda')
                shell.expect('fnl[1]> ')
                ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
                ask(shell, 'script-results.n', '\r\n4\r\n')
                ask(shell, '(values (. script-results 2) (. script-results 3) (. script-results 4))', '\r\nnil\tfalse\tnil\r\n')
                ask(shell, '(h workspace.ru\t)', 'Retain project-local state')
                ask(shell, '(s workspace.run)', '(fn alpha [...]')
                ask(shell, '(i workspace.state)', ':calls 1')
                ask(shell, '(workspace.late)', '\r\n42\r\n')
                ask(shell, '(local (again f n) (workspace.run :next))', '\r\nnil\r\n')
                ask(shell, '(values (= again.state workspace.state) workspace.state.calls)', '\r\ntrue\t2\r\n')
                shell.close()
            finally:
                shell.cleanup()
            assert shell.transcript.count(b'CONFIG_SETUP') == 1, shell.transcript

        # Explicit project applies to runtime script/inline/REPL modes only.
        result = select('-e', '(local value (require :late)) (print value)')
        assert result.returncode == 0 and result.stdout.endswith('42\n') and not result.stderr, result
        shell = Shell('--no-history', '--color', 'never', '--project', str(config), cwd=caller)
        try:
            shell.expect('CONFIG_SETUP'); shell.expect('fnl[1]> ')
            ask(shell, '(do (local value (require :late)) value)', '\r\n42\r\n')
            shell.close()
        finally:
            shell.cleanup()
        (caller / 'file.lua').write_text('print((require("late")))')
        result = select('file.lua')
        assert result.returncode == 0 and result.stdout.endswith('42\n') and not result.stderr, result
        before = len(logs(caller, 'setup.log'))
        for mode in ['--check', '--compile']:
            failed = select(mode, '-e', '(error :BODY_MUST_NOT_RUN)')
            assert failed.returncode == 1 and not failed.stdout and 'cannot be combined' in failed.stderr, failed
            result = run(caller, mode, config)
            assert result.returncode == 0 and not result.stderr, result
        artifact = caller / 'kept.lua'
        artifact.write_text('OLD')
        failed = select('--compile', '-o', artifact, config)
        assert failed.returncode == 1 and artifact.read_text() == 'OLD', failed
        assert len(logs(caller, 'setup.log')) == before
        (caller / 'fino.fnl').write_text('(error :NEARBY_CONFIG_MUST_NOT_RUN)')
        for args, expected in [(('-e', '(print :PLAIN)'), 'PLAIN\n'),
                                (('--check', '-e', '(print :NOT_RUN)'), ''),
                                (('--compile', '-e', '42'), 'return 42\n')]:
            result = run(caller, *args)
            assert result.returncode == 0 and result.stdout == expected and not result.stderr, result
        (caller / 'fino.fnl').unlink()

        # Ambiguity is rejected before config setup; exact TOML stays static.
        (project / 'fino.toml').write_text('version=1')
        for args in [('--project', project, '--tasks'), ('--tasks',)]:
            cwd = nested if args[0] == '--tasks' else caller
            before = len(logs(cwd, 'setup.log'))
            failed = run(cwd, *args)
            assert failed.returncode == 1 and not failed.stdout and 'ambiguous' in failed.stderr, failed
            assert len(logs(cwd, 'setup.log')) == before
        result = run(caller, '--project', project / 'fino.toml', '--tasks')
        assert result.returncode == 0 and result.stdout.startswith('Project:') and 'CONFIG' not in result.stdout, result
        (project / 'fino.toml').unlink()
        (project / 'nested/fino.fnl').write_text('(')
        failed = run(nested, '--tasks')
        assert failed.returncode == 1 and not failed.stdout and 'nested/fino.fnl' in failed.stderr, failed
        (project / 'nested/fino.fnl').unlink()
        other = root / 'directory-candidate'
        (other / 'fino.fnl').mkdir(parents=True)
        (other / 'fino.fnl/fino.toml').write_text('version=1')
        failed = run(other, '--tasks')
        assert failed.returncode == 1 and 'not a regular file' in failed.stderr, failed

        # Pure metadata output keeps CLI quiet-EPIPE; config failures do not.
        config.write_text('{:version 1 :tasks {:one {:run (fn [] (error :BODY_MUST_NOT_RUN))}}}')
        assert closed_pipe(['--project', str(config), '--tasks'], caller) == (0, b'')
        config.write_text('((. (require :repl) :emit) :QUEUED) {:version 1}')
        status, error = closed_pipe(['--project', str(config), '--tasks'], caller)
        assert status == 1 and b'Broken pipe' in error, (status, error)
        config.write_text('(assert (io.write :NATIVE)) (assert (io.flush)) {:version 1}')
        result = select('--tasks')
        assert result.returncode == 0 and result.stdout.startswith('NATIVEProject:') and not result.stderr, result
        config.write_text('{:version 1 :tasks {}}')
        def reject_file_writes():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))
        with (caller / 'full-output').open('wb') as output:
            failed = subprocess.run([str(EXE), '--project', str(config), '--tasks'], cwd=caller,
                                    stdout=output, stderr=subprocess.PIPE, timeout=10,
                                    preexec_fn=reject_file_writes)
        assert failed.returncode == 1 and failed.stderr and b'panicked' not in failed.stderr, failed
        config.write_text('(for [i 1 1000] (assert (io.write (string.rep "x" 1024)))) {:version 1}')
        status, error = closed_pipe(['--project', str(config), '--tasks'], caller)
        assert status == 1 and b'Broken pipe' in error, (status, error)
        config.write_text('(print :RETAINED) ((. (require :repl) :emit) :QUEUED_RETAINED) (error :CONFIG_FAILURE)')
        failed = select('-i', '--task', 'alpha')
        assert failed.returncode == 1 and 'CONFIG_FAILURE' in failed.stderr and 'fino.fnl' in failed.stderr, failed
        assert 'RETAINED' in failed.stdout and 'QUEUED_RETAINED' in failed.stdout and 'fnl[' not in failed.stdout, failed
        failed_host = subprocess.run([str(ROOT / 'target/debug/examples/embed_project'), str(config), 'alpha'],
                                     cwd=caller, capture_output=True, text=True, timeout=10)
        assert failed_host.returncode == 1 and 'CONFIG_FAILURE' in failed_host.stderr, failed_host
        assert 'QUEUED_RETAINED' in failed_host.stdout and 'fnl[' not in failed_host.stdout, failed_host
        result = select('--help')
        assert result.returncode == 0 and result.stdout.startswith('Fino\n') and 'RETAINED' not in result.stdout, result

        for mode in [('--tasks',), ('--task-help', 'alpha')]:
            config.write_text('(print :CONFIG_HOLD) (while true)')
            shell = Shell('--project', str(config), *mode, cwd=caller, wait_exec=True)
            try:
                shell.expect('CONFIG_HOLD'); shell.send('\x03')
                shell.expect('evaluation interrupted'); finished(shell, 130)
            finally:
                shell.cleanup()
        config.write_text('{:version 1 :tasks {:hold {:run (fn [] (print :TASK_HOLD) (while true))}}}')
        shell = Shell('--project', str(config), '-i', '--task', 'hold', cwd=caller, wait_exec=True)
        try:
            shell.expect('TASK_HOLD'); shell.send('\x03')
            shell.expect('evaluation interrupted'); finished(shell, 130)
            assert b'fnl[' not in shell.transcript
        finally:
            shell.cleanup()

        # Real included caller, optional imports inert, and native fail-fast status.
        example = ROOT / 'examples/project-fennel'
        copy = root / 'isolated-example'
        shutil.copytree(example, copy)
        result = run(caller, '--project', copy, '--task-help', 'check', env=dict(os.environ, PATH='/no-tools'))
        assert result.returncode == 0 and 'check CARGO ROOT' in result.stdout and not result.stderr, result
        shell = Shell('--no-history', '--color', 'never', '--project', str(copy), '-i',
                      '--task', 'hello', 'Ada', cwd=caller)
        try:
            shell.expect('fnl[1]> ')
            ask(shell, '(workspace.greet)', '\r\n"Hello, Ada!"\r\n')
            ask(shell, '(h workspace.hello)', 'exactly one NAME')
            ask(shell, '(set workspace.name :Fino)', '\r\nnil\r\n')
            ask(shell, '(workspace.greet)', '\r\n"Hello, Fino!"\r\n')
            shell.close()
        finally:
            shell.cleanup()
        calls = caller / 'calls.jsonl'
        ready = caller / 'ready'
        cargo = caller / 'cargo ; literal'
        cargo.write_text('#!' + sys.executable + '\n' + f'''
import json,os,pathlib,sys,time
data={{'args':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}}
with pathlib.Path({str(calls)!r}).open('a') as f:f.write(json.dumps(data)+'\\n')
name='FMT' if sys.argv[1]=='fmt' else 'CLIPPY'
pathlib.Path('retained-effect').touch()
print(name,flush=True)
if os.environ.get('FINO_FAKE_MODE')=='hold':
 pathlib.Path({str(ready)!r}).write_text(str(os.getpid()));print('CHILD_HOLD',flush=True);time.sleep(30)
if os.environ.get('FINO_FAKE_MODE')==name:sys.exit(7)
''')
        cargo.chmod(0o755)
        for mode, expected_calls, expected_status in [('ok', 2, 0), ('FMT', 1, 1), ('CLIPPY', 2, 1)]:
            calls.unlink(missing_ok=True)
            result = run(caller, '--project', example, '--task', 'check', cargo, '.',
                         env=dict(os.environ, FINO_FAKE_MODE=mode))
            rows = [json.loads(line) for line in calls.read_text().splitlines()]
            assert result.returncode == expected_status and len(rows) == expected_calls, result
            assert rows[0] == {'args': ['fmt', '--check'], 'cwd': str(caller.resolve()), 'stdin': ''}, rows
            if len(rows) == 2:
                assert rows[1]['args'] == ['clippy', '--offline', '--locked', '--all-targets', '--', '-D', 'warnings'], rows
            assert (caller / 'retained-effect').exists()
            if mode != 'ok': assert 'exit 7' in result.stderr and 'fnl[' not in result.stdout, result
        calls.unlink()
        shell = Shell('--project', str(example), '-i', '--task', 'check', str(cargo), '.',
                      cwd=caller, env={'FINO_FAKE_MODE': 'hold'}, wait_exec=True)
        try:
            shell.expect('CHILD_HOLD'); shell.send('\x03')
            shell.expect('evaluation interrupted'); finished(shell, 130)
        finally:
            shell.cleanup()
        pid = int(ready.read_text())
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            pass
        else:
            raise AssertionError('foreground child survived cancellation')
        assert len(calls.read_text().splitlines()) == 1
    print('Fennel project checks passed: nearest/explicit/ambiguous/static TOML boundaries, setup once/no query dispatch, literal argv/cwd, output/error cleanup, live CLI/embedding closures/arity/metadata, check/compile exclusion, real Ctrl-C and lazy dev status/fail-fast/child cleanup')


if __name__ == '__main__':
    check()
