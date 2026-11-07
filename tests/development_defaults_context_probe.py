"""T3-A process proof of existing config context, before facade implementation."""
if not __debug__:
    raise SystemExit("Acceptance checks require enabled Python assertions. Remove -O/-OO and set PYTHONOPTIMIZE=0.")

import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXE = ROOT / 'target/debug/fino'


def check():
    with tempfile.TemporaryDirectory(prefix='fino defaults café ; % ? ') as tmp:
        root = Path(tmp)
        checkout = root / 'checkout with \\ literal'
        project = checkout / 'dev/fennel'
        project.mkdir(parents=True)
        config = project / 'fino.fnl'
        config.write_bytes((ROOT / 'tests/fixtures/development_defaults_context.fnl').read_bytes())
        (checkout / 'dev/fino_dev.fnl').write_text('(error :OPTIONAL_MODULE_MUST_NOT_LOAD)')
        caller = root / 'other cwd'
        caller.mkdir()
        (caller / '.repl.fnl').write_text('(error :STARTUP_MUST_NOT_RUN)')
        (caller / 'data.txt').write_text('CALLER_DATA')
        (checkout / 'data.txt').write_text('WRONG_CHECKOUT_DATA')
        file_alias = caller / 'renamed.fnl'
        file_alias.symlink_to(config)
        directory_alias = caller / 'linked-directory'
        directory_alias.symlink_to(project, target_is_directory=True)
        nested = project / 'nested/deeper'
        nested.mkdir(parents=True)
        env = dict(os.environ, PATH='', LUA_PATH='/missing/?.lua', LUA_CPATH='/missing/?.so')

        def run(cwd, *args, input=None):
            return subprocess.run([str(EXE), '--no-history', *map(str, args)], cwd=cwd,
                                  env=env, input=input, text=True, capture_output=True, timeout=15)

        targets = [config, project, file_alias, directory_alias,
                   os.path.relpath(config, caller), os.path.relpath(directory_alias, caller)]
        expected = 'CONTEXT\t' + str(config.resolve()) + '\t' + str(checkout.resolve()) + '\t<task:context>'
        count = 0
        for target in targets:
            for query in [('--tasks',), ('--task-help', 'context'), ('--task-help', 'optional')]:
                result = run(caller, '--project', target, *query)
                assert result.returncode == 0 and not result.stderr, result
                assert str(config.resolve()) in result.stdout and 'CONTEXT\t' not in result.stdout, result
                assert 'OPTIONAL_MODULE_MUST_NOT_LOAD' not in result.stdout, result
                count += 1
            literal = ['two words', '--help', 'cargo ; literal']
            result = run(caller, '--project', target, '--task', 'context', *literal)
            assert result.returncode == 0 and result.stdout == expected + '\t' + '\t'.join(literal) + '\n' and not result.stderr, result
            # Explicit project setup neither changes caller data cwd nor loads optional modules.
            result = run(caller, '--project', target, '-e', '''
(assert (= nil (. package.loaded :fino_dev)))
(local f (assert (io.open "data.txt" :rb)))
(print (f:read :*a)) (assert (f:close))
''')
            assert result.returncode == 0 and result.stdout == 'CALLER_DATA\n' and not result.stderr, result
            count += 2

        # Nearest discovery uses the same resolved config context, not nested cwd.
        result = run(nested, '--task', 'context')
        assert result.returncode == 0 and result.stdout == expected + '\n' and not result.stderr, result
        result = run(caller, '--no-init', '--project', file_alias, '-i', '--task', 'context',
                     input='(values (= workspace (. script-results 1)) workspace.calls script-results.n)\n'
                           '(values (= workspace.config (. (. script-results 3) 0)) (= (. arg 0) "<task:context>"))\n,exit\n')
        assert result.returncode == 0 and not result.stderr, result
        assert result.stdout == expected + '\ntrue\t1\t7\ntrue\ttrue\n', result
        print(f'Development defaults context passed: {count + 2} process cases; canonical file/directory aliases, other cwd, inert queries, literal argv, caller data and live captured context')


if __name__ == '__main__':
    check()
