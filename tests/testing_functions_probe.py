"""Direct source-script checks for the ordinary Fennel test functions."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino test functions café ') as tmp:
        root = Path(tmp)
        project = root / 'project ; ? café'
        caller = root / 'caller'
        caller.mkdir()
        (caller / 'caller.txt').write_text('CALLER_DATA')
        (caller / '.repl.fnl').write_text('(error :STARTUP_RAN)')
        (project / 'testing').mkdir(parents=True)
        (project / 'report').mkdir()
        (project / 'Test').mkdir()
        for name in ('test_tools.fnl', 'summary_tests.fnl'):
            shutil.copy2(ROOT / 'examples/testing' / name, project / 'testing' / name)
        shutil.copy2(ROOT / 'examples/report/summary.fnl', project / 'report/summary.fnl')
        shutil.copy2(ROOT / 'examples/test-summary.fnl', project / 'test-summary.fnl')
        engine = project / 'Test/Builder.lua'
        shutil.copy2(ROOT / 'vendor/testmore/compat/Test/Builder.lua', engine)
        (project / 'caller.txt').write_text('WRONG_ROOT')
        env = dict(os.environ)
        for key in list(env):
            if key.startswith('LUA_INIT'):
                del env[key]
        for key in ('LUA_PATH', 'LUA_CPATH', 'LUA_PATH_5_4', 'LUA_CPATH_5_4'):
            env[key] = '/missing-testing-dependency/?.lua'

        def run(script, *args):
            result = subprocess.run([str(EXE), str(script), *args], cwd=caller, env=env,
                                    capture_output=True, text=True, timeout=10)
            observations.append({'script': str(script.name), 'args': args, 'status': result.returncode,
                                 'stdout': result.stdout, 'stderr': result.stderr})
            return result

        main = project / 'test-summary.fnl'
        result = run(main)
        assert result.returncode == 0 and not result.stdout and not result.stderr, result
        result = run(main, '--help')
        assert result.returncode == 1 and not result.stdout and 'expects no arguments' in result.stderr, result
        inspect = project / 'inspect.fnl'
        inspect.write_text('''(local tools (require :testing.test_tools))
(local suite (require :testing.summary_tests))
(local summary (require :report.summary))
(local workspace (tools.check (suite.cases summary.count)))
(print (workspace.describe))
(print (if (. (workspace.stats) :success) :PASSED :FAILED))
workspace
''')
        source = project / 'testing/summary_tests.fnl'
        original = source.read_text()
        expected = '(t:ok (= stats.lines 2) "missing newline still counts last line")'
        assert original.count(expected) == 1
        source.write_text(original.replace(expected, expected.replace('stats.lines 2', 'stats.lines 99')))
        failed = run(inspect)
        assert failed.returncode == 0 and not failed.stderr, failed
        assert failed.stdout == 'Checked 5 of 5 case(s), 1 failed, 8 assertion(s).\nFAILED\n', failed
        # Expected assertions are data in this slice's quiet data-returning entry.
        failed_data = run(main)
        assert failed_data.returncode == 0 and not failed_data.stdout and not failed_data.stderr, failed_data
        source.write_text(original)
        passed = run(inspect)
        assert passed.returncode == 0 and not passed.stderr, passed
        assert passed.stdout == 'Checked 5 of 5 case(s), 0 failed, 8 assertion(s).\nPASSED\n', passed
        cwd_probe = project / 'cwd.fnl'
        cwd_probe.write_text('''(local tools (require :testing.test_tools))
(local workspace (tools.check [{:name :caller :run (fn [t]
  (local file (assert (io.open "caller.txt" :rb)))
  (local value (file:read :a))
  (assert (file:close))
  (t:ok (= value :CALLER_DATA) "caller-relative data"))}]))
(assert (. (workspace.stats) :success))
(print :CALLER_CWD_OK)
''')
        result = run(cwd_probe)
        assert result.returncode == 0 and result.stdout == 'CALLER_CWD_OK\n' and not result.stderr, result
        engine.write_text("error('ENGINE_EVALUATED',0)")
        inert = project / 'inert.fnl'
        inert.write_text('''(local tools (require :testing.test_tools))
(local suite (require :testing.summary_tests))
(local selected (suite.cases (fn [] (error :CASE_RAN))))
(assert (= 5 (# selected)))
(assert (= nil (. package.loaded :Test.Builder)))
(local help (repl.help tools.check))
(assert (help.text:find "original case functions" 1 true))
(local (ok message) (pcall tools.check [{:name :bad}]))
(assert (and (not ok) (message:find "run must be a function" 1 true)))
(print :INERT_HELP_VALIDATION_OK)
''')
        result = run(inert)
        assert result.returncode == 0 and result.stdout == 'INERT_HELP_VALIDATION_OK\n' and not result.stderr, result
        for mode in ('--check', '--compile'):
            result = subprocess.run([str(EXE), mode, str(main)], cwd=caller, env=env,
                                    capture_output=True, text=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert 'ENGINE_EVALUATED' not in result.stdout, result
        precedence = project / 'preload.fnl'
        precedence.write_text('''(local tools (require :testing.test_tools))
(tset package.preload :Test.Builder (fn [] (error :PRELOAD_WON 0)))
(local (ok message) (pcall tools.check [{:name :never :run (fn [] (error :CASE_RAN))}]))
(assert (and (not ok) (= message :PRELOAD_WON)))
(print :PRELOAD_OK)
''')
        result = run(precedence)
        assert result.returncode == 0 and result.stdout == 'PRELOAD_OK\n' and not result.stderr, result
    destination = os.environ.get('FINO_TESTING_FUNCTIONS_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print(json.dumps(observations, indent=2))
    print('Fennel test functions passed: real failing/corrected suite, quiet live data, caller cwd, lazy help/validation, check/compile and preload precedence')


if __name__ == '__main__':
    check()
