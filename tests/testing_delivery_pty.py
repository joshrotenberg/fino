"""Copied Fino and explicit source-free test delivery in two isolated Lua hosts."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from reporting_pty import ask, success
from terminal_pty import EXE, ROOT, Shell


SUMMARY = 'Checked 5 of 5 case(s), 0 failed, 8 assertion(s).\n'
MODULES = ('test-summary', 'testing/test_tools', 'testing/summary_tests',
           'testing/tasks', 'report/summary')
NOTICES = {'FENNEL-LICENSE': 'vendor/FENNEL-LICENSE',
           'ARGPARSE-LICENSE': 'vendor/argparse/LICENSE',
           'LUNAJSON-LICENSE': 'vendor/lunajson/LICENSE',
           'TINYTOML-LICENSE': 'vendor/tinytoml/LICENSE'}


def check():
    lua = shutil.which('lua')
    assert lua, 'ordinary Lua is required for test-caller delivery acceptance'
    observations = []
    destination = os.environ.get('FINO_TESTING_DELIVERY_EVIDENCE')
    with tempfile.TemporaryDirectory(prefix='fino test delivery café ') as tmp:
        root = Path(tmp)
        source, caller, artifact = root/'source ; ? café', root/'caller', root/'artifact'
        caller.mkdir()
        (caller/'caller.txt').write_text('CALLER_DATA')
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')
        project = source/'examples/testing'
        shutil.copytree(ROOT/'examples/testing', project)
        (source/'examples/report').mkdir()
        shutil.copy2(ROOT/'examples/report/summary.fnl', source/'examples/report/summary.fnl')
        shutil.copy2(ROOT/'examples/test-summary.fnl', source/'examples/test-summary.fnl')
        copied = root/'fino'
        shutil.copy2(EXE, copied)
        assert copied.read_bytes() == EXE.read_bytes()
        env = dict(os.environ, TERM='xterm-256color')
        for key in list(env):
            if key.startswith(('LUA_INIT', 'LUA_PATH', 'LUA_CPATH')):
                del env[key]
        for key in ('LUA_PATH', 'LUA_PATH_5_4', 'LUA_PATH_5_5', 'LUA_CPATH',
                    'LUA_CPATH_5_4', 'LUA_CPATH_5_5', 'FENNEL_PATH', 'FENNEL_MACRO_PATH'):
            env[key] = '/missing-test-delivery/?.lua'

        def invoke(executable, *args, environment=env, input=None):
            result = subprocess.run([str(executable), *map(str, args)], cwd=caller,
                                    env=environment, input=input, capture_output=True,
                                    text=True, timeout=20)
            observations.append({'executable': str(executable), 'args': list(map(str, args)),
                                 'status': result.returncode, 'stdout': result.stdout,
                                 'stderr': result.stderr})
            if destination:
                Path(destination).write_text(json.dumps(observations, indent=2)+'\n')
            return result

        configs = [project/'fino.toml', project/'fennel/fino.fnl']
        task = project/'tasks.fnl'
        original_task = task.read_bytes()
        task.write_text('(error :QUERY_IMPORTED_TASK)')
        for config in configs:
            for query in [('--tasks',), ('--task-help', 'test')]:
                result = invoke(copied, '--project', config, *query)
                assert result.returncode == 0 and not result.stderr and 'test' in result.stdout, result
        task.write_bytes(original_task)
        shutil.copytree(ROOT/'vendor/testmore', source/'vendor/testmore')
        for relative in NOTICES.values():
            target = source/relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT/relative, target)
        for config in configs:
            success(invoke(copied, '--project', config, '--task', 'test'), SUMMARY)
        success(invoke(copied, '--project', configs[0], source/'examples/test-summary.fnl'), '')

        # The runtime engine is unavailable to source checking/compilation.
        engine = source/'vendor/testmore/compat/Test/Builder.lua'
        original_engine = engine.read_bytes()
        engine.write_text("error('ENGINE_EVALUATED',0)")
        success(invoke(copied, '--check', source/'examples/test-summary.fnl'), '')
        compiled = invoke(copied, '--compile', source/'examples/test-summary.fnl')
        assert compiled.returncode == 0 and compiled.stdout and not compiled.stderr, compiled
        engine.write_bytes(original_engine)
        stage = re.search(r'<!-- fino-testing:stage -->\s*```sh\n(.*?)\n```',
                          (ROOT/'examples/testing/README.md').read_text(), re.S).group(1)
        prepared = subprocess.run(['/bin/sh', '-eu', '-c', stage], cwd=caller,
                                  env=dict(env, FINO_SOURCE=str(source), FINO_BINARY=str(copied),
                                           FINO_TESTING_OUT=str(artifact)),
                                  capture_output=True, text=True, timeout=30)
        success(prepared, '')
        staged = {str(p.relative_to(artifact)): hashlib.sha256(p.read_bytes()).hexdigest()
                  for p in artifact.rglob('*') if p.is_file()}
        broken = root/'broken destination'
        broken.symlink_to(root/'missing destination')
        for destination_path in (artifact, broken):
            rejected = subprocess.run(['/bin/sh', '-c', stage], cwd=caller,
                                      env=dict(env, FINO_SOURCE=str(source), FINO_BINARY=str(copied),
                                               FINO_TESTING_OUT=str(destination_path)),
                                      capture_output=True, text=True, timeout=10)
            assert rejected.returncode == 1 and not rejected.stdout and not rejected.stderr, rejected
        assert staged == {str(p.relative_to(artifact)): hashlib.sha256(p.read_bytes()).hexdigest()
                          for p in artifact.rglob('*') if p.is_file()}
        assert broken.is_symlink() and not broken.exists()
        for binary in (root/'missing fino', caller/'caller.txt'):
            untouched = root/'unused output'
            rejected = subprocess.run(['/bin/sh', '-c', stage], cwd=caller,
                                      env=dict(env, FINO_SOURCE=str(source), FINO_BINARY=str(binary),
                                               FINO_TESTING_OUT=str(untouched)),
                                      capture_output=True, text=True, timeout=10)
            assert rejected.returncode == 1 and not untouched.exists(), rejected
        tools_source = project/'test_tools.fnl'
        original_tools = tools_source.read_bytes()
        partial = root/'partial output'
        tools_source.write_text('(fn')
        try:
            interrupted_stage = subprocess.run(['/bin/sh', '-c', stage], cwd=caller,
                                               env=dict(env, FINO_SOURCE=str(source), FINO_BINARY=str(copied),
                                                        FINO_TESTING_OUT=str(partial)),
                                               capture_output=True, text=True, timeout=20)
        finally:
            tools_source.write_bytes(original_tools)
        assert interrupted_stage.returncode == 1 and interrupted_stage.stderr, interrupted_stage
        assert (partial/'examples/test-summary.lua').is_file()
        assert (partial/'vendor/testmore/COPYRIGHT').is_file()
        assert not (partial/'examples/testing/test_tools.lua').exists()
        assert not (partial/'examples/testing/summary_tests.lua').exists()
        observations.append({'partial_stage_status': interrupted_stage.returncode,
                             'earlier_artifacts_retained': True, 'later_compiles_skipped': True,
                             'stderr': interrupted_stage.stderr})
        assert sorted(str(p.relative_to(artifact/'examples')) for p in (artifact/'examples').rglob('*.lua')) == sorted(name+'.lua' for name in MODULES)
        shutil.copy2(ROOT/'tests/fixtures/testing_delivery.lua', artifact/'examples/exercise.lua')
        (artifact/'examples/task.lua').write_text("return require('testing.tasks').test()\n")
        (artifact/'examples/data.lua').write_text('''
local w=require('testing.test_tools').check(
  require('testing.summary_tests').cases(require('report.summary').count))
assert(w.stats().failed==tonumber(arg[1]))
print('DATA_FAILURES='..w.stats().failed)
return w
''')

        def portable(tree):
            return dict(env, LUA_PATH=str(tree/'examples/?.lua')+';'+str(tree/'vendor/testmore/compat/?.lua'),
                        LUA_PATH_5_4=str(tree/'examples/?.lua')+';'+str(tree/'vendor/testmore/compat/?.lua'),
                        LUA_PATH_5_5=str(tree/'examples/?.lua')+';'+str(tree/'vendor/testmore/compat/?.lua'))

        suite = project/'summary_tests.fnl'
        original_suite = suite.read_text()
        expected = '(t:ok (= stats.lines 2) "missing newline still counts last line")'
        assert original_suite.count(expected) == 1
        suite.write_text(original_suite.replace(expected, expected.replace('stats.lines 2', 'stats.lines 99')))
        success(invoke(copied, '--compile', '-o', artifact/'examples/testing/summary_tests.lua', suite), '')
        for executable in (copied, lua):
            success(invoke(executable, artifact/'examples/test-summary.lua', environment=portable(artifact)), '')
            success(invoke(executable, artifact/'examples/data.lua', '1', environment=portable(artifact)), 'DATA_FAILURES=1\n')
            failed = invoke(executable, artifact/'examples/task.lua', environment=portable(artifact))
            assert failed.returncode == 1 and not failed.stdout and '1 failed' in failed.stderr, failed
        failed = invoke(copied, '--project', artifact/'examples/testing', '--task', 'test')
        assert failed.returncode == 1 and not failed.stdout and '1 failed' in failed.stderr, failed
        suite.write_text(original_suite)
        success(invoke(copied, '--compile', '-o', artifact/'examples/testing/summary_tests.lua', suite), '')

        relocated = root/'relocated artifact ; ? café'
        artifact.rename(relocated)
        # Lua's package.path uses ; and ? as syntax, so use an ordinary alias.
        lookup = root/'modules'
        lookup.symlink_to(relocated, target_is_directory=True)
        # Remove ONLY this temporary copy, never ROOT or its actual examples.
        shutil.rmtree(source)
        assert not source.exists() and not list(relocated.rglob('*.fnl'))
        for original in (ROOT/'vendor/testmore').rglob('*'):
            if original.is_file():
                assert (relocated/'vendor/testmore'/original.relative_to(ROOT/'vendor/testmore')).read_bytes() == original.read_bytes()
        for name, relative in NOTICES.items():
            assert (relocated/'notices'/name).read_bytes() == (ROOT/relative).read_bytes()
        manifest = json.loads((relocated/'vendor/testmore/compat/manifest.json').read_text())
        for name, key in [('Test/Builder.lua', 'derived_sha256'), ('host-streams.patch', 'patch_sha256')]:
            assert hashlib.sha256((relocated/'vendor/testmore/compat'/name).read_bytes()).hexdigest() == manifest[key]
        environment = portable(lookup)
        for executable in (copied, lua):
            success(invoke(executable, relocated/'examples/test-summary.lua', environment=environment), '')
            success(invoke(executable, relocated/'examples/data.lua', '0', environment=environment), 'DATA_FAILURES=0\n')
            success(invoke(executable, relocated/'examples/task.lua', environment=environment), SUMMARY)
            result = invoke(executable, relocated/'examples/exercise.lua', environment=environment)
            assert result.returncode == 0 and not result.stderr and result.stdout.startswith('TESTING_DELIVERY_OK Lua 5.'), result
        success(invoke(copied, '--project', relocated/'examples/testing', '--task', 'test'), SUMMARY)
        read_fd, write_fd = os.pipe()
        os.close(read_fd)
        try:
            closed = subprocess.run([str(copied), '--project', str(relocated/'examples/testing'), '--task', 'test'],
                                    cwd=caller, env=environment, stdout=write_fd, stderr=subprocess.PIPE, timeout=20)
        finally:
            os.close(write_fd)
        assert closed.returncode == 1 and b'Broken pipe' in closed.stderr and b'panicked' not in closed.stderr, closed
        observations.append({'compiled_closed_reader_status': closed.returncode,
                             'stderr': closed.stderr.decode(errors='replace')})
        success(invoke(copied, '--no-init', '--no-history', '-i', relocated/'examples/test-summary.lua',
                       environment=environment, input='(values (= workspace (. script-results 1)) (. (workspace.stats) :assertions))\n,exit\n'),
                'true\t8\n')

        (caller/'signal.lua').write_text('''
local tools=require('testing.test_tools')
local ok,err=pcall(tools.check,{{name='interrupt',run=function(t)
  delivery_child=t.data;t:ok(true,'prior effect')
  assert(io.stdout:write('COMPILED_TEST_READY\\n'));assert(io.stdout:flush())
  while true do end
end}})
if not ok then error(err,0) end
error('INTERRUPTION_DID_NOT_STOP')
''')
        shell = Shell('--no-history', '--color', 'never', '--project', str(relocated/'examples/testing'),
                      '-i', '--task', 'test', executable=copied, cwd=caller, env=environment)
        try:
            shell.expect(SUMMARY.replace('\n', '\r\n'));shell.expect('fnl[1]> ')
            ask(shell, '(values (= workspace (. script-results 1)) (. (workspace.stats) :assertions))', 'true\t8\r\n')
            ask(shell, '(set (. workspace.cases 1 :data :curr_test) 7)', 'nil\r\n')
            ask(shell, '(. (workspace.stats) :assertions)', '12\r\n')
            shell.send('(dofile "signal.lua")\r');shell.expect('\r\nCOMPILED_TEST_READY\r\n')
            shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            ask(shell, '(values (. (. _G :delivery_child) :curr_test) (. (workspace.stats) :assertions))', '1\t12\r\n')
            ask(shell, '(let [fresh ((. (require :testing.tasks) :test))] (. (fresh.stats) :success))', 'true\r\n')
            shell.close()
        finally:
            shell.cleanup()
        observations.append({'compiled_signal_transcript': shell.transcript.decode(errors='replace')})
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2)+'\n')
    print('Test delivery passed: copied Fino, both source task forms, isolated compiled Lua 5.4/5.5, real failure/correction, live identities/errors/output, complete pin/notices/patch tree and compiled SIGINT recovery')


if __name__ == '__main__':
    check()
