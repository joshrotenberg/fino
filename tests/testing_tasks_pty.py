"""Test-task forms, real pipes/statuses, signal handling and live PTY returns."""
import json
import os
from pathlib import Path
import resource
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from terminal_pty import EXE, ROOT, Shell


SUMMARY = 'Checked 5 of 5 case(s), 0 failed, 8 assertion(s).\n'


def check(*, fennel=False):
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino test task café ') as tmp:
        root = Path(tmp)
        tree, caller = root / 'source ; ? café', root / 'caller'
        project = tree / 'examples/testing'
        project.mkdir(parents=True)
        caller.mkdir()
        for name in ('fino.toml', 'tasks.fnl', 'test_tools.fnl', 'summary_tests.fnl'):
            shutil.copy2(ROOT / 'examples/testing' / name, project / name)
        report = tree / 'examples/report'
        report.mkdir()
        shutil.copy2(ROOT / 'examples/report/summary.fnl', report / 'summary.fnl')
        dependency = tree / 'vendor/testmore/compat/Test'
        dependency.mkdir(parents=True)
        shutil.copy2(ROOT / 'vendor/testmore/compat/Test/Builder.lua', dependency / 'Builder.lua')
        manifest = project / 'fino.toml'
        if fennel:
            config = project / 'fennel'
            config.mkdir()
            manifest = config / 'fino.fnl'
            shutil.copy2(ROOT / 'examples/testing/fennel/fino.fnl', manifest)
        alias = root / ('selected manifest.fnl' if fennel else 'selected manifest.toml')
        alias.symlink_to(manifest)
        (caller / '.repl.fnl').write_text('(error :STARTUP_RAN)')
        env = dict(os.environ, TERM='xterm-256color')
        for key in list(env):
            if key.startswith('LUA_INIT'):
                del env[key]
        for key in ('LUA_PATH', 'LUA_CPATH', 'LUA_PATH_5_4', 'LUA_CPATH_5_4'):
            env[key] = '/missing-task-dependency/?.lua'

        def invoke(*args, selection=manifest, cwd=caller, input=None):
            result = subprocess.run([str(EXE), '--project', str(selection), *args],
                                    cwd=cwd, env=env, input=input, capture_output=True,
                                    text=True, timeout=10)
            observations.append({'args': args, 'status': result.returncode,
                                 'stdout': result.stdout, 'stderr': result.stderr})
            return result

        for selection in (manifest, alias, Path(os.path.relpath(manifest.parent, caller))):
            result = invoke('--task', 'test', selection=selection)
            assert result.returncode == 0 and result.stdout == SUMMARY and not result.stderr, result
        nested = manifest.parent / 'nested'
        nested.mkdir()
        discovered = subprocess.run([str(EXE), '--task', 'test'], cwd=nested, env=env,
                                    capture_output=True, text=True, timeout=10)
        assert discovered.returncode == 0 and discovered.stdout == SUMMARY and not discovered.stderr, discovered
        live = invoke('--no-init', '-i', '--task', 'test', input='(values script-results.n (= workspace (. script-results 1)) (. (workspace.stats) :assertions))\n,exit\n')
        assert live.returncode == 0 and live.stdout == SUMMARY + '1\ttrue\t8\n' and not live.stderr, live
        # A real connected reader receives exactly one flushed summary.
        producer = subprocess.Popen([str(EXE), '--project', str(manifest), '--task', 'test'],
                                    cwd=caller, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        consumer = subprocess.Popen([sys.executable, '-c',
                                     'import sys; data=sys.stdin.buffer.read(); assert data==sys.argv[1].encode(); print("PIPE_OK")', SUMMARY],
                                    stdin=producer.stdout, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        producer.stdout.close()
        try:
            out, err = consumer.communicate(timeout=10)
            assert consumer.returncode == 0 and out == b'PIPE_OK\n' and not err, (out, err)
            assert producer.wait(timeout=10) == 0 and not producer.stderr.read()
        finally:
            for child in (producer, consumer):
                if child.poll() is None:
                    child.kill()
                    child.wait()
            producer.stderr.close()
        read_fd, write_fd = os.pipe()
        os.close(read_fd)
        try:
            child = subprocess.Popen([str(EXE), '--project', str(manifest), '--task', 'test'],
                                     cwd=caller, env=env, stdout=write_fd, stderr=subprocess.PIPE)
        finally:
            os.close(write_fd)
        _, error = child.communicate(timeout=10)
        assert child.returncode == 1 and b'Broken pipe' in error, (child.returncode, error)

        def reject_file_output():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))

        with (root / 'limited-output').open('wb') as output:
            failed_write = subprocess.run([str(EXE), '--project', str(manifest), '--task', 'test'],
                                          cwd=caller, env=env, stdout=output, stderr=subprocess.PIPE,
                                          timeout=10, preexec_fn=reject_file_output)
        assert failed_write.returncode == 1 and failed_write.stderr, failed_write
        assert b'panicked' not in failed_write.stderr, failed_write

        source = project / 'summary_tests.fnl'
        original = source.read_text()
        expected = '(t:ok (= stats.lines 2) "missing newline still counts last line")'
        assert original.count(expected) == 1
        source.write_text(original.replace(expected, expected.replace('stats.lines 2', 'stats.lines 99')))
        failed = invoke('--no-init', '-i', '--task', 'test')
        assert failed.returncode == 1 and not failed.stdout, failed
        assert 'Checked 5 of 5 case(s), 1 failed, 8 assertion(s).' in failed.stderr, failed
        assert 'fnl[' not in failed.stderr and 'STARTUP_RAN' not in failed.stderr, failed
        source.write_text(original)
        fixed = invoke('--task', 'test')
        assert fixed.returncode == 0 and fixed.stdout == SUMMARY and not fixed.stderr, fixed

        # Queries work with task code and all optional dependencies absent.
        saved = root / 'saved source'
        saved.mkdir()
        for name in ('tasks.fnl', 'test_tools.fnl', 'summary_tests.fnl'):
            (project / name).rename(saved / name)
        (tree / 'vendor').rename(saved / 'vendor')
        (tree / 'examples/report').rename(saved / 'report')
        for args in (('--tasks',), ('--task-help', 'test')):
            result = invoke(*args)
            assert result.returncode == 0 and not result.stderr and 'test' in result.stdout, result
            assert 'checked output' in result.stdout and 'STARTUP_RAN' not in result.stdout, result
        for name in ('tasks.fnl', 'test_tools.fnl', 'summary_tests.fnl'):
            (saved / name).rename(project / name)
        (saved / 'vendor').rename(tree / 'vendor')
        (saved / 'report').rename(tree / 'examples/report')
        source.write_text('(error :SUITE_IMPORTED)')
        result = invoke('--task', 'test', '--help')
        assert result.returncode == 1 and 'expects no arguments' in result.stderr and not result.stdout, result
        assert 'SUITE_IMPORTED' not in result.stderr, result
        source.write_text('''{:cases (fn [_]
 [{:name :caller :run (fn [t]
   (local f (assert (io.open "caller.txt" :rb)))
   (local text (f:read :a)) (assert (f:close))
   (t:ok (= text :CALLER_DATA) "caller cwd"))}])}''')
        (caller / 'caller.txt').write_text('CALLER_DATA')
        (project / 'caller.txt').write_text('WRONG_ROOT')
        result = invoke('--task', 'test')
        assert result.returncode == 0 and result.stdout == 'Checked 1 of 1 case(s), 0 failed, 1 assertion(s).\n', result
        source.write_text('''{:cases (fn [_]
 [{:name :interrupt :run (fn [t]
   (t:ok true "prior")
   (local f (assert (io.open "interrupt-ready" :wb)))
   (assert (f:write "READY")) (assert (f:close))
   (while true))}])}''')
        child = subprocess.Popen([str(EXE), '--project', str(manifest), '--no-init', '-i', '--task', 'test'],
                                 cwd=caller, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            deadline = time.monotonic() + 10
            while not (caller / 'interrupt-ready').exists():
                assert child.poll() is None and time.monotonic() < deadline, 'task never became ready'
                time.sleep(0.01)
            child.send_signal(signal.SIGINT)
            out, err = child.communicate(timeout=10)
            assert child.returncode == 130 and b'evaluation interrupted' in err and not out, (out, err)
        finally:
            if child.poll() is None:
                child.kill()
                child.communicate()
        source.write_text(original)
        shell = Shell('--no-history', '--color', 'never', '--project', str(alias), '-i', '--task', 'test',
                      cwd=caller, env=env)
        try:
            shell.expect(SUMMARY.replace('\n', '\r\n'))
            shell.expect('fnl[1]> ')
            shell.send('(values script-results.n (= workspace (. script-results 1)) (. (workspace.stats) :assertions))\r')
            shell.expect('1\ttrue\t8\r\n')
            shell.expect('fnl[2]> ')
            shell.send('(workspace.descr\t)\r')
            shell.expect('"Checked 5 of 5 case(s), 0 failed, 8 assertion(s)."')
            shell.expect('fnl[3]> ')
            shell.send('(values (type (. (repl.help workspace.describe) :text)) (type (. (repl.source workspace.describe) :text)))\r')
            shell.expect('"string"\t"string"\r\n')
            shell.expect('fnl[4]> ')
            shell.close()
        finally:
            shell.cleanup()
    destination = os.environ.get('FINO_TESTING_TASKS_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    form = 'executable Fennel' if fennel else 'static TOML'
    print(form + ' test task passed: inert queries, live return, real failure-1/correction, checked pipes/files, literal roots/cwd, SIGINT-130 and PTY continuation')


if __name__ == '__main__':
    check()
