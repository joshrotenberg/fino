"""JSON across scripts/tasks/REPL/embedding and explicit ordinary-Lua delivery."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino JSON café ') as tmp:
        root = Path(tmp)
        project, caller = root / 'JSON project', root / 'elsewhere'
        shutil.copytree(ROOT / 'examples/json', project)
        caller.mkdir()

        def invoke(*args, input=None):
            return subprocess.run([str(EXE), *map(str, args)], cwd=caller, input=input,
                                  capture_output=True, text=True, timeout=15)

        def passed(result, expected=''):
            assert result.returncode == 0 and result.stdout == expected and not result.stderr, result

        # Static task help must not execute the consumer or initialize JSON.
        consumer = project / 'json_tools.fnl'
        original = consumer.read_bytes()
        consumer.write_text('(error :JSON_HELP_MUST_NOT_LOAD)')
        for args, text in [(('--tasks',), 'decode JSON'),
                           (('--task-help', 'decode'), 'Function: json_tools.run')]:
            r = invoke('--project', project, *args)
            assert r.returncode == 0 and text in r.stdout and not r.stderr, r
        consumer.write_bytes(original)
        data = '{"items":[null,{},[],false],"name":"café 🙂"}'
        passed(invoke('--project', project, '--task', 'decode', data))
        passed(invoke(project / 'inspect.fnl', 'false'))
        passed(invoke(project / 'inspect.fnl', 'null'))
        for args in [[], [data, 'extra']]:
            failed = invoke(project / 'inspect.fnl', *args)
            assert failed.returncode == 1 and not failed.stdout, failed
        for source in [project / 'inspect.fnl', consumer]:
            passed(invoke('--check', source))
        bad = invoke('--project', project, '-i', '--task', 'decode', '{broken')
        assert bad.returncode == 1 and not bad.stdout and 'parse error' in bad.stderr, bad

        # Returned failures keep the second slot; successful false is not failure.
        nil_script = caller / 'values.lua'
        nil_script.write_text('return require("fino.json").decode(arg[1])')
        passed(invoke('--no-init', '--no-history', '-i', nil_script, 'false',
                      input='(values workspace script-results.n (. script-results 2))\n,exit\n'),
               'false\t2\tnil\n')
        r = invoke('--no-init', '--no-history', '-i', nil_script, '[',
                   input='(values workspace script-results.n (. script-results 2 :kind))\n,exit\n')
        passed(r, 'nil\t2\t"decode"\n')

        for embedded, task in [(False, False), (False, True), (True, False)]:
            if embedded:
                shell = Shell(str(project / 'inspect.fnl'), data,
                              executable=ROOT / 'target/debug/examples/embed', repl_flags=False, cwd=caller)
            elif task:
                shell = Shell('--no-history', '--color', 'never', '--project', str(project),
                              '-i', '--task', 'decode', data, cwd=caller)
            else:
                shell = Shell('--no-history', '--color', 'never', '-i',
                              str(project / 'inspect.fnl'), data, cwd=caller)
            try:
                shell.expect('fnl[1]> ')
                ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
                ask(shell, '(local json (require :fino.json))', '\r\nnil\r\n')
                ask(shell, '(= json.en\t json.encode)', '\r\ntrue\r\n')
                ask(shell, '(h json.decode)', 'one complete UTF-8 JSON document')
                ask(shell, '(h json.array)', 'ordinary Lua array')
                ask(shell, '(h workspace.encode)', 'current workspace value')
                ask(shell, '(s workspace.encode)', '(fn encode []')
                ask(shell, '(i workspace.value.items)', 'Keys: 1, 2, 3, 4')
                ask(shell, '(values (length workspace.value.items) (= (. workspace.value.items 1) json.null))',
                    '\r\n4\ttrue\r\n')
                ask(shell, '(set workspace.value.name :edited)', '\r\nnil\r\n')
                ask(shell, '(let [(text failure) (workspace.encode)] (assert (not failure)) (. (json.decode text) :name))',
                    '\r\n"edited"\r\n')
                shell.close()
            finally:
                shell.cleanup()

        # A complete source-free tree for ordinary Lua has no Fino/repl compiler
        # dependency; notices/pin evidence are retained explicitly.
        artifact = root / 'artifact'
        (artifact / 'fino').mkdir(parents=True)
        copies = [(ROOT / 'lua/fino/json.lua', 'fino/json.lua'),
                  (ROOT / 'vendor/lunajson/decoder.lua', 'fino/_lunajson_decoder.lua'),
                  (ROOT / 'vendor/lunajson/encoder.lua', 'fino/_lunajson_encoder.lua'),
                  (ROOT / 'vendor/lunajson/LICENSE', 'LUNAJSON-LICENSE'),
                  (ROOT / 'vendor/lunajson/README.md', 'LUNAJSON-README.md'),
                  (ROOT / 'vendor/lunajson/CHANGELOG.md', 'LUNAJSON-CHANGELOG.md'),
                  (ROOT / 'vendor/lunajson/manifest.json', 'LUNAJSON-manifest.json'),
                  (ROOT / 'tests/fixtures/json_api.lua', 'corpus.lua')]
        copies.append((ROOT / 'tests/fixtures/json_locale_probe.lua', 'locale.lua'))
        for source, name in copies:
            shutil.copy2(source, artifact / name)
            assert (artifact / name).read_bytes() == source.read_bytes()
        for source, output in [(consumer, artifact / 'json_tools.lua'),
                               (project / 'inspect.fnl', artifact / 'inspect.lua')]:
            passed(invoke('--compile', '-o', output, source))
        relocated = root / 'relocated artifact'
        artifact.rename(relocated)
        shutil.rmtree(project)
        passed(invoke(relocated / 'inspect.lua', data))
        expected = 'JSON_API: explicit null/containers, strict UTF-8/data boundaries, fixed arity, no callbacks/I/O, limits and round trips\n'
        passed(invoke(relocated / 'corpus.lua'), expected)
        locale_result = invoke(relocated / 'locale.lua')
        assert locale_result.returncode == 0 and not locale_result.stderr, locale_result
        assert locale_result.stdout.startswith('JSON_LOCALE:'), locale_result
        print('Fino Lua:', locale_result.stdout.strip())
        lua = shutil.which('lua')
        assert lua, 'ordinary Lua required to establish the selected delivery qualification'
        env = dict(os.environ, LUA_PATH=str(relocated / '?.lua'), LUA_PATH_5_4=str(relocated / '?.lua'),
                   LUA_PATH_5_5=str(relocated / '?.lua'), LUA_CPATH='/no-native/?.so',
                   LUA_CPATH_5_4='/no-native/?.so', LUA_CPATH_5_5='/no-native/?.so')
        for source, args, output in [(relocated / 'corpus.lua', [], expected),
                                      (relocated / 'inspect.lua', [data], '')]:
            r = subprocess.run([lua, str(source), *args], cwd=caller, env=env,
                               capture_output=True, text=True, timeout=15)
            passed(r, output)
        locale_result = subprocess.run([lua, str(relocated / 'locale.lua')], cwd=caller, env=env,
                                       capture_output=True, text=True, timeout=10)
        assert locale_result.returncode == 0 and not locale_result.stderr, locale_result
        assert locale_result.stdout.startswith('JSON_LOCALE:'), locale_result
        print('Ordinary Lua:', locale_result.stdout.strip())
        # Cross-check an actual produced document with Python's independent reader.
        output_script = relocated / 'output.lua'
        output_script.write_text('''local j=require('fino.json')
local text,e=j.encode({items=j.array({j.null,j.object(),j.array(),false}),name='café 🙂'})
assert(text,e and e.message);io.write(text)
''')
        r = subprocess.run([lua, str(output_script)], cwd=caller, env=env,
                           capture_output=True, text=True, timeout=15)
        assert r.returncode == 0 and not r.stderr, r
        assert json.loads(r.stdout) == {'items': [None, {}, [], False], 'name': 'café 🙂'}
        for source, name in copies:
            assert hashlib.sha256((relocated / name).read_bytes()).digest() == hashlib.sha256(source.read_bytes()).digest()
    print('JSON checks passed: scripts/tasks/REPL/embedding, fixed arity/live mutation/metadata, strict corpus, independent reader and complete source-free ordinary-Lua delivery')


if __name__ == '__main__':
    check()
