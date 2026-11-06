"""TOML workspace: ordinary script/tasks, inert queries and live source inspection."""
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


def ask(shell, code, expected):
    shell.send(code+'\r' if '\t' in code else '\x1b[200~'+code+'\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino TOML workspace café ') as tmp:
        root = Path(tmp)
        project, caller = root/'tool', root/'caller'
        shutil.copytree(ROOT/'examples/toml', project)
        caller.mkdir()
        (caller/'.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        data = (project/'sample.toml').read_text().replace('"Fino"', '"caller"')
        (caller/'data.toml').write_text(data)
        (project/'data.toml').write_text('name="wrong module cwd"')
        script, module = project/'inspect.fnl', project/'toml_tools.fnl'
        configs = [project/'fino.toml', project/'fennel/fino.fnl']

        def invoke(*args, input=None):
            return subprocess.run([str(EXE), *map(str,args)], cwd=caller, input=input,
                                  capture_output=True, text=True, timeout=20)

        def passed(result, expected=''):
            assert result.returncode==0 and result.stdout==expected and not result.stderr, result

        # Broken task module plus poisoned optional codec and I/O: queries must
        # not import it or dispatch bodies. Fennel setup itself remains executable.
        original = module.read_bytes()
        module.write_text('(error :TASK_MODULE_MUST_NOT_LOAD)')
        config = configs[1]
        config_original = config.read_bytes()
        config.write_text('''(assert (and (= nil (. package.loaded "fino.toml"))
 (= nil (. package.loaded "fino._tinytoml"))))
(tset package.preload "fino.toml" (fn [] (error :CODEC_MUST_NOT_LOAD)))
(set io.open (fn [...] (error :DATA_MUST_NOT_OPEN)))
'''+config_original.decode())
        for selected in configs:
            for args in [('--tasks',), ('--task-help','inspect')]:
                result=invoke('--project',selected,*args)
                assert result.returncode==0 and not result.stderr and 'inspect FILE' in result.stdout, result
        module.write_bytes(original)
        config.write_bytes(config_original)

        probe=project/'import.lua'
        probe.write_text("""
local tools=require('toml_tools')
assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)
assert(type(tools.read)=='function' and type(tools.run)=='function')
""")
        passed(invoke(probe))
        for path in ['data.toml','café two words.toml','--help','-']:
            (caller/path).write_text(data)
            passed(invoke(script,path))
            for selected in configs:
                passed(invoke('--project',selected,'--task','inspect',path))
        commands=[[script]]+[['--project',p,'--task','inspect'] for p in configs]
        (caller/'bad.toml').write_text('x=1\ny=\n')
        (caller/'empty.toml').write_text('')
        (caller/'large.toml').write_bytes(b'#'+b'a'*(16*1024*1024+8))
        for command in commands:
            passed(invoke(*command,'empty.toml'))
            for args,message in [((), 'exactly one'), (('data.toml','extra'), 'exactly one'),
                                 (('missing.toml',), 'missing.toml'),
                                 (('bad.toml',), 'line 2'), (('large.toml',), '16 MiB')]:
                result=invoke(*command,*args)
                assert result.returncode==1 and not result.stdout and message in result.stderr, result
        for source in [script,module,configs[1]]:
            passed(invoke('--check',source))
            result=invoke('--compile',source)
            assert result.returncode==0 and result.stdout and not result.stderr, result
        # Query/static argv is distinct from script/task literal filename argv.
        passed(invoke('--no-init','--no-history','-i',script,'data.toml',
                      input='(values workspace.value.name workspace.path (= workspace (. script-results 1)) script-results.n)\n,exit\n'),
               '"caller"\t"data.toml"\ttrue\t1\n')

        modes=[([str(script),'data.toml'], ROOT/'target/debug/examples/embed'),
               (['--no-history','--color','never','-i',str(script),'data.toml'], None)]
        modes += [(['--no-history','--color','never','--project',str(p),'-i',
                    '--task','inspect','data.toml'], None) for p in configs]
        for args,host in modes:
            shell=Shell(*args,executable=host,repl_flags=host is None,cwd=caller)
            try:
                shell.expect('fnl[1]> ')
                ask(shell,'(values (= workspace (. script-results 1)) script-results.n workspace.value.name)',
                    '\r\ntrue\t1\t"caller"\r\n')
                ask(shell,'(= workspace.en\t workspace.encode)', '\r\ntrue\r\n')
                ask(shell,'(h workspace.encode)', 'current workspace value')
                ask(shell,'(s workspace.encode)', '(fn encode []')
                ask(shell,'(i workspace.value.when)', 'Keys: kind, text')
                ask(shell,'(local toml (require :fino.toml))', '\r\nnil\r\n')
                ask(shell,'(= toml.de\t toml.decode)', '\r\ntrue\r\n')
                ask(shell,'(h toml.temporal)', 'editable plain kind/text')
                ask(shell,'(set workspace.value.when.text "2020-02-29")', '\r\nnil\r\n')
                ask(shell,'(set workspace.value.name "edited")', '\r\nnil\r\n')
                ask(shell,'(let [(text failure) (workspace.encode) again (toml.decode text)] (assert (not failure)) (values again.name again.when.text again.text))',
                    '\r\n"edited"\t"2020-02-29"\t"2024-02-29"\r\n')
                ask(shell,'(set workspace.value.when.text "invalid")', '\r\nnil\r\n')
                ask(shell,'(let [(text failure) (workspace.encode)] (values text failure.kind))',
                    '\r\nnil\t"encode"\r\n')
                shell.close()
            finally:
                shell.cleanup()
        assert (caller/'data.toml').read_text()==data  # encoding never writes back
        assert not (caller/'setup.log').exists()
    print('TOML workspace passed: script/two task forms, literal caller paths, inert queries, read failures, live -i/embedding/help/source/completion/inspection')


if __name__=='__main__':
    check()
