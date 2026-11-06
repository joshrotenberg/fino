"""Project-owned checks: actual argv/output/status, Cargo, REPL and embedding."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile

from terminal_pty import EXE, ROOT, Shell
from process_pty import gone, wait_file


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino dev café ') as tmp:
        root = Path(tmp)
        project, caller = root / 'dev project', root / 'caller with spaces'
        shutil.copytree(ROOT / 'dev', project)
        caller.mkdir()
        tool = project / 'fino_dev.fnl'
        calls, mode, ready = root / 'calls.jsonl', root / 'mode', root / 'ready.json'
        cargo = root / 'cargo ; café'
        cargo.write_text('#!' + sys.executable + '\n' + f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready = map(pathlib.Path,{[str(calls), str(mode), str(ready)]!r})
data={{'args':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}}
with calls.open('a') as f: f.write(json.dumps(data)+'\\n')
name='FORMAT' if sys.argv[1]=='fmt' else 'CLIPPY'
pathlib.Path('format-effect').touch()
print(name+'_OUT',flush=True)
print(name+'_ERR',file=sys.stderr,flush=True)
state=mode.read_text()
if state=='hold':
    ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}))
    time.sleep(30)
if state=='signal-format' and name=='FORMAT': os.kill(os.getpid(),signal.SIGTERM)
if state=='fail-format' and name=='FORMAT': sys.exit(7)
if state=='fail-clippy' and name=='CLIPPY': sys.exit(9)
''')
        cargo.chmod(0o755)

        def reset(value='ok'):
            mode.write_text(value)
            calls.unlink(missing_ok=True)
            ready.unlink(missing_ok=True)
            (caller / 'format-effect').unlink(missing_ok=True)

        def records():
            return [json.loads(line) for line in calls.read_text().splitlines()] if calls.exists() else []

        def invoke(*args, input=None, env=None, timeout=15):
            return subprocess.run([str(EXE), '--no-init', '--no-history', '--project', str(project),
                                   *map(str, args)], cwd=caller, input=input, env=env,
                                  capture_output=True, text=True, timeout=timeout)

        def success(result, expected='FORMAT_OUT\nCLIPPY_OUT\nChecked 2 of 2 step(s).\n'):
            assert result.returncode == 0 and result.stdout == expected, result
            assert result.stderr == 'FORMAT_ERR\nCLIPPY_ERR\n', result

        # Static metadata survives broken module bodies and absent executables.
        source = tool.read_text()
        tool.write_text('(error :MUST_NOT_IMPORT)')
        for args, label in [(('--tasks',), 'check CARGO ROOT'),
                            (('--task-help', 'check'), 'Function: fino_dev.run')]:
            result = invoke(*args)
            assert result.returncode == 0 and label in result.stdout and not result.stderr, result
        tool.write_text(source)
        reset()
        pure = invoke('--language', 'lua', '-e', '''
package.loaded['fino.process']=nil
package.preload['fino.process']=function() error('PROCESS_MUST_NOT_LOAD') end
local d=require('fino_dev'); assert(type(d.check)=='function' and type(d.run)=='function')
''')
        assert pure.returncode == 0 and not pure.stdout and not pure.stderr, pure
        assert records() == []
        for args in [[], [str(cargo)], [str(cargo), str(caller), 'extra'], ['', str(caller)]]:
            result = invoke('-i', '--task', 'check', *args)
            assert result.returncode == 1 and not result.stdout and 'fnl[' not in result.stdout, result
            assert records() == []

        success(invoke('--task', 'check', cargo, caller))
        rows = records()
        assert [r['args'] for r in rows] == [
            ['fmt', '--check'], ['clippy', '--offline', '--locked', '--all-targets', '--', '-D', 'warnings']]
        assert all(r['cwd'] == str(caller.resolve()) and r['stdin'] == '' for r in rows), rows
        # Effective child cwd/PATH are the existing process contract, not a
        # guessed checkout or the module/manifest directory.
        (caller / 'relative-cargo').symlink_to(cargo)
        reset()
        success(invoke('--task', 'check', './relative-cargo', '.'))
        (root / 'fixture-cargo').symlink_to(cargo)
        reset()
        success(invoke('--task', 'check', 'fixture-cargo', caller,
                       env=dict(os.environ, PATH=str(root) + os.pathsep + os.environ['PATH'])))

        for state, count, message in [('fail-format', 1, 'format (exit 7)'),
                                      ('fail-clippy', 2, 'clippy (exit 9)'),
                                      ('signal-format', 1, 'format (signal 15)')]:
            reset(state)
            result = invoke('-i', '--task', 'check', cargo, caller)
            assert result.returncode == 1 and message in result.stderr, result
            assert len(records()) == count and 'Checked 2' not in result.stdout, result
            assert 'fnl[' not in result.stdout and (caller / 'format-effect').exists(), result

        # Ordinary calls retain operational failures instead of forcing task exit.
        probe = caller / 'probe.lua'
        probe.write_text('''local d=require('fino_dev')
local w=d.check(arg[1],arg[2])
assert(not w.success and w.completed==0 and #w.steps==1)
assert(rawequal(w.failed,w.steps[1]) and w.failed.failure.kind=='spawn')
assert(w.failed.result==nil)
return w
''')
        for exe, cwd in [(root / 'missing-cargo', caller), (cargo, root / 'missing-root')]:
            reset()
            result = invoke(probe, exe, cwd)
            assert result.returncode == 0 and not result.stdout and not result.stderr, result
            assert records() == []

        reset()
        shell = Shell('--no-history', '--color', 'never', '--project', str(project), '-i',
                      '--task', 'check', str(cargo), str(caller), cwd=caller)
        try:
            shell.expect('Checked 2 of 2 step(s).')
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.comp\t', '\r\n2\r\n')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            ask(shell, 'script-results.n', '\r\n1\r\n')
            ask(shell, '(local d (require :fino_dev))', '\r\nnil\r\n')
            ask(shell, '(= d.ch\t d.check)', '\r\ntrue\r\n')
            ask(shell, '(h d.check)', 'retain live results')
            ask(shell, '(s d.check)', '(fn check [cargo root ...]')
            ask(shell, '(h workspace.describe)', 'without executing commands')
            ask(shell, '(i (. workspace.steps 1 :result))', 'Keys: code, stdin-bytes')
            ask(shell, '(values (. workspace.steps 1 :result :stdout) (. workspace.steps 2 :result :stderr))',
                '\r\nnil\tnil\r\n')
            ask(shell, '(set workspace.completed 1)', '\r\nnil\r\n')
            ask(shell, '(workspace.describe)', 'Checked 1 of 2 step(s).')
            assert len(records()) == 2
            shell.close()
        finally:
            shell.cleanup()

        reset('fail-clippy')
        expression = '(local d (require :fino_dev)) (d.check ' + json.dumps(str(cargo), ensure_ascii=False) + ' ' + json.dumps(str(caller), ensure_ascii=False) + ')'
        result = invoke('-i', '-e', expression,
                        input='(values workspace.success workspace.completed workspace.failed.result.code)\n'
                              '(= workspace.failed (. workspace.steps 2))\n,exit\n')
        success(result, 'FORMAT_OUT\nCLIPPY_OUT\nfalse\t1\t9\ntrue\n')

        # Public embedding host, ordinary module require and actual live handoff.
        reset()
        embedding = project / 'embed.fnl'
        embedding.write_text('(local d (require :fino_dev)) (d.check (. arg 1) (. arg 2))')
        result = subprocess.run([str(ROOT / 'target/debug/examples/embed'), str(embedding), str(cargo), str(caller)],
                                cwd=caller, input='(values workspace.success script-results.n)\n'
                                '(= workspace (. script-results 1))\n,exit\n',
                                capture_output=True, text=True, timeout=15)
        success(result, 'FORMAT_OUT\nCLIPPY_OUT\ntrue\t1\ntrue\n')

        # Real inherited-output child cancellation: no failed-success REPL handoff.
        reset('hold')
        child = subprocess.Popen([str(EXE), '--project', str(project), '-i', '--task', 'check',
                                  str(cargo), str(caller)], cwd=caller, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        ids = None
        try:
            ids = wait_file(ready)
            child.send_signal(signal.SIGINT)
            out, err = child.communicate(timeout=5)
            assert child.returncode == 130 and b'evaluation interrupted' in err, (out, err)
            assert b'fnl[' not in out and len(records()) == 1
            gone(ids['root'])
        finally:
            if child.poll() is None:
                if ids:
                    try:
                        os.killpg(ids['pgid'], signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                child.kill()
                child.wait()

        reset('hold')
        shell = Shell('--no-history', '--color', 'never', '--project', str(project), cwd=caller)
        ids = None
        try:
            shell.expect('fnl[1]> ')
            ask(shell, '(local d (require :fino_dev))', '\r\nnil\r\n')
            expression = '(d.check ' + json.dumps(str(cargo), ensure_ascii=False) + ' ' + json.dumps(str(caller), ensure_ascii=False) + ')'
            shell.send('\x1b[200~' + expression + '\x1b[201~\r')
            ids = wait_file(ready, shell)
            shell.send('\x03')
            shell.expect('Evaluation interrupted.')
            shell.expect(']> ')
            gone(ids['root'])
            ids = None
            reset()
            ask(shell, '(do (local w ' + expression + ') w.completed)', '\r\n2\r\n')
            shell.close()
        finally:
            if ids and not shell.reaped:
                try:
                    os.killpg(ids['pgid'], signal.SIGKILL)
                except ProcessLookupError:
                    pass
            shell.cleanup()

        # Real Cargo in a tiny separate project; never launch this project's
        # cargo test/full gate from a task test or nested Rust test process.
        real_cargo = shutil.which('cargo')
        assert real_cargo, 'Cargo required for the development task acceptance check'
        crate = root / 'rust crate'
        (crate / 'src').mkdir(parents=True)
        (crate / 'Cargo.toml').write_text('[package]\nname="fino-task-fixture"\nversion="0.1.0"\nedition="2024"\n[workspace]\n')
        (crate / 'src/lib.rs').write_text('pub fn answer()->u8{42}\n')
        lock = subprocess.run([real_cargo, 'generate-lockfile', '--offline'], cwd=crate,
                              capture_output=True, text=True, timeout=15)
        assert lock.returncode == 0, lock
        result = invoke('--task', 'check', real_cargo, crate, timeout=60)
        assert result.returncode == 1 and 'format (exit' in result.stderr, result
        assert not (crate / 'target').exists()
        formatted = subprocess.run([real_cargo, 'fmt'], cwd=crate, capture_output=True, text=True, timeout=15)
        assert formatted.returncode == 0, formatted
        result = invoke('--task', 'check', real_cargo, crate, timeout=60)
        assert result.returncode == 0 and result.stdout == 'Checked 2 of 2 step(s).\n', result
        assert 'Finished' in result.stderr and (crate / 'target').is_dir(), result

        # Compile the project-owned module, discard its Fennel/embedding sources,
        # relocate the explicit project tree, then call it through the host API.
        compiled = invoke('--compile', '-o', project / 'fino_dev.lua', tool)
        assert compiled.returncode == 0 and not compiled.stdout and not compiled.stderr, compiled
        tool.unlink()
        embedding.unlink()
        relocated = root / 'relocated dev'
        project.rename(relocated)
        project = relocated
        reset()
        success(invoke('--task', 'check', cargo, caller))
        assert not list(project.glob('*.fnl'))
    print('Development task checks passed: inert help/import, exact argv/cwd/EOF, inherited output, statuses/fail-fast, live results/help/source/completion, embedding, SIGINT/recovery, real Cargo and emitted-module relocation')


if __name__ == '__main__':
    check()
