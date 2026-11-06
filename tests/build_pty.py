"""Real compile-task consumer: serial artifacts, retained capture, failures and relocation."""
import json
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from terminal_pty import EXE, ROOT, Shell


def invoke(cwd, project, *args):
    return subprocess.run([str(EXE), '--project', str(project), *map(str, args)],
                          cwd=cwd, capture_output=True, text=True, timeout=15)


def passed(result, text=''):
    assert result.returncode == 0 and result.stdout == text and not result.stderr, result


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino build café ') as tmp:
        root = Path(tmp)
        project = root / 'project'
        shutil.copytree(ROOT / 'examples/project', project)
        caller = root / 'caller'
        caller.mkdir()
        (caller / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        tool = project / 'src/build.fnl'
        original = tool.read_bytes()
        tool.write_text('(error :IMPORT_MUST_NOT_RUN)')
        try:
            listing = invoke(caller, project, '--tasks')
            assert listing.returncode == 0 and 'compile FINO SOURCE OUTPUT' in listing.stdout, listing
            help_result = invoke(caller, project, '--task-help', 'compile')
            assert help_result.returncode == 0 and 'Function: build.run' in help_result.stdout, help_result
        finally:
            tool.write_bytes(original)

        # This is the actual three-compiler loop in schema/prepare.py, using the
        # unchanged Lua export as a local dependency fixture, not a new resolver.
        sources = caller / 'consumer sources'
        sources.mkdir()
        output = caller / 'generated Lua'
        output.mkdir()
        shutil.copytree(ROOT / 'examples/schema/package/lua/finocchio', output / 'finocchio')
        pairs = []
        for name in ['run', 'schema_workspace', 'schema_repl']:
            shutil.copy2(ROOT / 'examples/schema' / (name + '.fnl'), sources)
            pairs.extend([str(Path('consumer sources') / (name + '.fnl')),
                          str(Path('generated Lua') / (name + '.lua'))])
        passed(invoke(caller, project, '--task', 'compile', EXE, *pairs), 'Compiled 3 of 3 file(s).\n')
        assert not list(output.rglob('*.fnl'))
        result = subprocess.run([str(EXE), str(output / 'run.lua'), 'good'], cwd=root,
                                capture_output=True, text=True, timeout=10)
        passed(result, 'returned=2\n')

        # Compile-time effects/output are real, happen once per compiler call,
        # and are captured, not mistaken for artifact or task stdout.
        source = caller / '-macro source.fnl'
        source.write_text('''(macro noted [] (print :MACRO_OUTPUT) 42)
{:answer (noted)}
''')
        leaf = caller / 'leaf.lua'
        shell = Shell('--color', 'never', '--no-history', '--project', str(project), '-i',
                      '--task', 'compile', str(EXE), source.name, leaf.name, cwd=caller)
        try:
            shell.expect('Compiled 1 of 1 file(s).')
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.comp\t', '\r\n1\r\n')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            ask(shell, 'script-results.n', '\r\n1\r\n')
            ask(shell, '(local step (. workspace.steps 1))', '\r\nnil\r\n')
            ask(shell, '(= step.result.code 0)', '\r\ntrue\r\n')
            ask(shell, '(string.find step.result.stderr :MACRO_OUTPUT 1 true)', '\r\n1\t12\r\n')
            ask(shell, '(select 2 (string.gsub step.result.stderr :MACRO_OUTPUT ""))', '\r\n1\r\n')
            ask(shell, '(= step.result.stdout "")', '\r\ntrue\r\n')
            ask(shell, '(local build (require :build))', '\r\nnil\r\n')
            ask(shell, '(= build.comp\t build.compile)', '\r\ntrue\r\n')
            ask(shell, '(h build.compile)', 'Compile SOURCE OUTPUT pairs in order')
            ask(shell, '(s build.compile)', '(fn compile [executable ...]')
            ask(shell, '(h workspace.describe)', "Describe this build's current status")
            ask(shell, '(i step.result)', 'Keys: code, stderr, stdin-bytes')
            shell.close()
        finally:
            shell.cleanup()
        result = subprocess.run([str(EXE), '-e', '(assert (= 42 (. (require :leaf) :answer)))'],
                                cwd=caller, capture_output=True, text=True, timeout=10)
        passed(result)

        # A failed middle step preserves first artifact and old failing output,
        # then skips the third. Ordinary callers can retain the failure workspace.
        (caller / 'first.fnl').write_text('{:value 1}')
        (caller / 'bad.fnl').write_text('(local broken [)')
        (caller / 'never.fnl').write_text('(macro effect [] (error :THIRD_MUST_NOT_COMPILE)) (effect)')
        (caller / 'bad.lua').write_bytes(b'OLD_OUTPUT')
        request = ['first.fnl', 'first.lua', 'bad.fnl', 'bad.lua', 'never.fnl', 'never.lua']
        failed = invoke(caller, project, '-i', '--task', 'compile', EXE, *request)
        assert failed.returncode == 1 and not failed.stdout, failed
        assert 'exit 1' in failed.stderr and 'bad.fnl' in failed.stderr, failed
        assert 'THIRD_MUST_NOT_COMPILE' not in failed.stderr and 'fnl[' not in failed.stdout, failed
        assert (caller / 'first.lua').is_file() and (caller / 'bad.lua').read_bytes() == b'OLD_OUTPUT'
        assert not (caller / 'never.lua').exists()
        code = '(local b (require :build)) (b.compile ' + ' '.join(json.dumps(str(x), ensure_ascii=False) for x in [EXE, *request]) + ')'
        shell = Shell('--color', 'never', '--no-history', '--project', str(project), '-i', '-e', code, cwd=caller)
        try:
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.success', '\r\nfalse\r\n')
            ask(shell, 'workspace.completed', '\r\n1\r\n')
            ask(shell, '(length workspace.steps)', '\r\n2\r\n')
            ask(shell, '(= workspace.failed (. workspace.steps 2))', '\r\ntrue\r\n')
            ask(shell, 'workspace.failed.result.code', '\r\n1\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert (caller / 'bad.lua').read_bytes() == b'OLD_OUTPUT' and not (caller / 'never.lua').exists()

        # Whole-request validation precedes effects; spawn failures are retained
        # as data by compile, while the task wrapper raises for shell composition.
        for args in [[str(EXE)], [str(EXE), 'first.fnl'],
                     [str(EXE), 'first.fnl', 'should-not-exist.lua', 'bad.fnl', '-']]:
            invalid = invoke(caller, project, '--task', 'compile', *args)
            assert invalid.returncode == 1 and not invalid.stdout, invalid
            assert not (caller / 'should-not-exist.lua').exists()
        probe = caller / 'probe.fnl'
        probe.write_text('''(local b (require :build))
(local r (b.compile "/definitely/missing/fino" "first.fnl" "missing.lua" "first.fnl" "never.lua"))
(assert (not r.success)) (assert (= 1 (length r.steps)))
(assert (rawequal r.failed (. r.steps 1)))
(assert (= :spawn r.failed.failure.kind))
(assert (= nil r.failed.result))
(print :SPAWN_DATA_OK)
''')
        passed(invoke(caller, project, probe), 'SPAWN_DATA_OK\n')
        validation = caller / 'validate.lua'
        validation.write_text('''local b=require('build')
local exe=arg[1]
for _, bad in ipairs({false, 4, '', '-', 'a\\0b', '\\255'}) do
  assert(not pcall(b.compile, exe, 'first.fnl', 'should-not-exist.lua', 'first.fnl', bad))
end
assert(not pcall(b.compile, exe, 'first.fnl', 'should-not-exist.lua', 'first.fnl', nil))
''')
        passed(invoke(caller, project, validation, EXE))
        assert not (caller / 'should-not-exist.lua').exists()

        # The public Rust embedding example can load the ordinary module and
        # retain the same workspace without Project or CLI task dispatch.
        shutil.copy2(tool, caller / 'build.fnl')
        embedding = caller / 'embed-build.fnl'
        embedding.write_text('(local b (require :build)) (b.compile (. arg 1) "first.fnl" "embedded.lua")')
        result = subprocess.run([str(ROOT / 'target/debug/examples/embed'), str(embedding), str(EXE)],
                                cwd=caller, input='(values workspace.success workspace.completed)\n,exit\n',
                                capture_output=True, text=True, timeout=10)
        passed(result, 'true\t1\n')
        assert (caller / 'embedded.lua').is_file()

        # Interruption keeps its typed runtime identity and prevents -i handoff.
        ready = caller / 'child-ready'
        fake = caller / 'fixture-compiler'
        fake.write_text('#!' + sys.executable + '\nimport pathlib,time\npathlib.Path(' + repr(str(ready)) + ').touch()\ntime.sleep(30)\n')
        fake.chmod(0o755)
        process = subprocess.Popen([str(EXE), '--project', str(project), '-i', '--task', 'compile',
                                    str(fake), 'first.fnl', 'cancelled.lua'], cwd=caller,
                                   stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            deadline = time.monotonic() + 5
            while not ready.exists():
                assert time.monotonic() < deadline, 'fixture compiler did not start'
                time.sleep(.01)
            process.send_signal(signal.SIGINT)
            stdout, stderr = process.communicate(timeout=5)
            assert process.returncode == 130 and stdout == b'' and b'evaluation interrupted' in stderr
            assert not (caller / 'cancelled.lua').exists()
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()

        # Compile the consumer itself, remove its sources, relocate the project,
        # and use the emitted module through the same built-in process boundary.
        passed(subprocess.run([str(EXE), '--compile', '-o', str(project / 'src/build.lua'), str(tool)],
                              capture_output=True, text=True, timeout=10))
        for fnl in project.rglob('*.fnl'):
            fnl.unlink()
        relocated = root / 'relocated'
        shutil.move(project, relocated)
        passed(invoke(caller, relocated, '--task', 'compile', EXE, 'first.fnl', 'relocated.lua'),
               'Compiled 1 of 1 file(s).\n')
        assert (caller / 'relocated.lua').is_file()
    print('Build checks passed: real schema compilation, inert help, captured macro effects once, live results/help/source, fail-fast/prior artifacts, validation/spawn errors, SIGINT, emitted-module relocation')


if __name__ == '__main__':
    check()
