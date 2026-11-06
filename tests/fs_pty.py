"""Directory preparation as ordinary code: actual paths, tasks, compiler and REPL."""
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


def invoke(cwd, project, *args):
    return subprocess.run([str(EXE), '--project', str(project), *map(str, args)],
                          cwd=cwd, capture_output=True, text=True, timeout=10)


def passed(result, output=''):
    assert result.returncode == 0 and result.stdout == output and not result.stderr, result


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino fs café ') as tmp:
        root = Path(tmp)
        caller = root / 'caller'
        caller.mkdir()
        project = root / 'project'
        shutil.copytree(ROOT / 'examples/project', project)
        tool = project / 'src/prepare.fnl'
        original = tool.read_bytes()
        tool.write_text('(error :IMPORT_MUST_NOT_RUN)')
        try:
            help_result = invoke(caller, project, '--task-help', 'prepare')
            assert help_result.returncode == 0 and 'Function: prepare.run' in help_result.stdout
            listing = invoke(caller, project, '--tasks')
            assert listing.returncode == 0 and 'prepare DIR [DIR]...' in listing.stdout
        finally:
            tool.write_bytes(original)
        (caller / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        passed(invoke(caller, project, '--language', 'lua', '-e',
                      'require("fino.fs").mkdir=function() error("IMPORT_EFFECT") end; require("prepare")'))

        # Explicit preparation removes real compiler-parent friction without
        # changing the compiler or its default consumer.
        (caller / 'input.fnl').write_text('{:answer 42}')
        output = 'artifact parents/report/result.lua'
        failed = invoke(caller, project, '--task', 'compile', EXE, 'input.fnl', output)
        assert failed.returncode == 1 and not (caller / 'artifact parents').exists(), failed
        passed(invoke(caller, project, '--task', 'prepare', 'artifact parents/report'),
               'Prepared 1 of 1 directories.\n')
        passed(invoke(caller, project, '--task', 'prepare', 'artifact parents/report'),
               'Prepared 1 of 1 directories.\n')
        passed(invoke(caller, project, '--task', 'compile', EXE, 'input.fnl', output),
               'Compiled 1 of 1 file(s).\n')
        passed(invoke(caller, project, '--language', 'lua', '-e',
                      'assert(dofile(arg[1]).answer==42)', output))
        assert not (project / 'artifact parents').exists()

        # Whole-list validation precedes the first directory effect.
        for args in [[], ['before-validation', '']]:
            bad = invoke(caller, project, '--task', 'prepare', *args)
            assert bad.returncode == 1 and not bad.stdout, bad
            assert not (caller / 'before-validation').exists()
        passed(invoke(caller, project, '--language', 'lua', '-e', '''
local p=require('prepare')
for _,value in ipairs({false,4,'','bad\\0','\\255'}) do
  assert(not pcall(p.directories,'before-validation',value))
end
assert(not pcall(p.directories,'before-validation',nil))
'''))
        assert not (caller / 'before-validation').exists()

        # Failure is ordinary retained data: prior directories survive, later
        # requests are skipped, and a task wrapper chooses the nonzero status.
        (caller / 'block').write_text('retained')
        code = '(local p (require :prepare)) (p.directories "earlier/deep" "block/child" "never")'
        shell = Shell('--no-history', '--color', 'never', '--project', str(project),
                      '-i', '-e', code, cwd=caller)
        try:
            shell.expect('fnl[1]> ')
            ask(shell, '(values workspace.success workspace.completed workspace.total)',
                '\r\nfalse\t1\t3\r\n')
            ask(shell, '(= workspace.failed (. workspace.steps 2))', '\r\ntrue\r\n')
            ask(shell, 'workspace.failed.failure.kind', '"not-directory"')
            ask(shell, '(h workspace.describe)', "Describe this preparation's current results")
            ask(shell, '(i workspace.failed.failure)', 'operation')
            shell.close()
        finally:
            shell.cleanup()
        assert (caller / 'earlier/deep').is_dir() and not (caller / 'never').exists()
        assert (caller / 'block').read_text() == 'retained'
        bad = invoke(caller, project, '-i', '--task', 'prepare', 'block/child', 'also-never')
        assert bad.returncode == 1 and not bad.stdout and 'Preparation stopped' in bad.stderr, bad
        assert not (caller / 'also-never').exists()

        # Script and embedding paths both retain live workspace/function metadata.
        bridge = project / 'src/prepare-script.fnl'
        bridge.write_text('(local p (require :prepare)) (p.directories (. arg 1))')
        for embedded in [False, True]:
            directory = 'embedded/deep' if embedded else 'interactive/deep'
            if embedded:
                shell = Shell(str(bridge), directory, executable=ROOT / 'target/debug/examples/embed',
                              repl_flags=False, cwd=caller)
            else:
                shell = Shell('--no-history', '--color', 'never', '--project', str(project), '-i',
                              '--task', 'prepare', directory, cwd=caller)
            try:
                shell.expect('fnl[1]> ')
                ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
                ask(shell, 'workspace.comp\t', '\r\n1\r\n')
                ask(shell, '(local fs (require :fino.fs))', '\r\nnil\r\n')
                ask(shell, '(= fs.m\t fs.mkdir)', '\r\ntrue\r\n')
                ask(shell, '(h fs.mkdir)', 'Create a directory explicitly.')
                ask(shell, '(h workspace.describe)', "Describe this preparation's current results")
                ask(shell, '(s workspace.describe)', '(fn describe []')
                shell.close()
            finally:
                shell.cleanup()
            assert (caller / directory).is_dir() and not (project / directory).exists()

        # Actual process umask, native permission failure and unchanged old modes.
        primitive = root / 'mkdir.lua'
        primitive.write_text('''local fs=require('fino.fs')
assert(fs.mkdir('umask parent/leaf',{parents=true}))
assert(fs.mkdir('strict'))
assert(fs.mkdir('existing',{parents=true}))
''')
        (caller / 'existing').mkdir(mode=0o700)
        result = subprocess.run([str(EXE), str(primitive)], cwd=caller, capture_output=True,
                                text=True, timeout=10, preexec_fn=lambda: os.umask(0o027))
        passed(result)
        for path in ['umask parent', 'umask parent/leaf', 'strict']:
            assert stat.S_IMODE((caller / path).stat().st_mode) == 0o750, path
        assert stat.S_IMODE((caller / 'existing').stat().st_mode) == 0o700
        protected = caller / 'protected'
        protected.mkdir(mode=0o500)
        try:
            if os.geteuid() != 0:
                passed(invoke(caller, project, '--language', 'lua', '-e', '''
local ok,e=require('fino.fs').mkdir('protected/child')
assert(ok==nil and e.kind=='permission-denied' and e['os-code'])
'''))
                assert not (protected / 'child').exists()
        finally:
            protected.chmod(0o700)

        piped = subprocess.run([str(EXE), '-'], cwd=caller, capture_output=True, text=True,
                               input='(assert ((. (require :fino.fs) :mkdir) "piped/deep" {:parents true}))',
                               timeout=10)
        passed(piped)
        assert (caller / 'piped/deep').is_dir()

        # Emitted preparation Lua relocates without its Fennel source; it still
        # requires the Fino host primitive, not an implicit filesystem bundle.
        relocated = root / 'relocated'
        relocated.mkdir()
        passed(invoke(caller, project, '--compile', '-o', relocated / 'prepare.lua', tool))
        tool.unlink()
        (relocated / 'fino.toml').write_text('version=1\n[tasks.prepare]\nmodule="prepare"\nfunction="run"\n')
        passed(invoke(caller, relocated, '--task', 'prepare', 'relocated/deep'),
               'Prepared 1 of 1 directories.\n')
        assert (caller / 'relocated/deep').is_dir() and not (relocated / 'relocated').exists()
    print('Filesystem checks passed: explicit compiler preparation, static discovery, caller paths, validation/effects, live REPL/embedding metadata, native permissions/umask, piped scripts and relocated Lua')


if __name__ == '__main__':
    check()
