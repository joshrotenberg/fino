"""Load/reload workflow in a real PTY; fixtures never invoke providers."""
import json
from pathlib import Path
import re
import tempfile

from terminal_pty import Shell


def prompt(shell):
    shell.expect(']> ')
    return int(re.findall(rb'fnl\[(\d+)\]>', shell.transcript)[-1])


def ask(shell, source, expected):
    shell.send(source + '\r')
    shell.expect(expected)
    return prompt(shell)


def check():
    with tempfile.TemporaryDirectory(prefix='fennel loading ') as tmp:
        root = Path(tmp)
        startup = root / '.repl.fnl'

        def tools(seed, doc, extra=0):
            startup.write_text(f'''(local seed {seed})
(fn greet [x] "{doc}" (+ seed x))
(macro twice [x] `(+ ,x ,x {extra}))
:STARTUP_LOADED
''')

        tools(21, 'Old tools.')
        shell = Shell('--no-history', '--color', 'never', cwd=root)
        try:
            prompt(shell)
            ask(shell, '(local kept 40)', '\r\nnil\r\n')
            ask(shell, ',load', '\r\n"STARTUP_LOADED"\r\n')
            ask(shell, '(twice 21)', '\r\n42\r\n')
            ask(shell, '(local old-greet greet)', '\r\nnil\r\n')
            tools(22, 'New tools.', 1)
            ask(shell, ',loa\t', '\r\n"STARTUP_LOADED"\r\n')
            ask(shell, '(greet 0) (old-greet 0) (twice 21)', '\r\n43\r\n')
            ask(shell, '(h greet)', 'New tools.')
            ask(shell, '(h old-greet)', 'Old tools.')

            # Quotes and Unicode paths; incomplete files are rejected before
            # any form runs, and the following prompt retains its own filename.
            broken = root / 'incomplete café.fnl'
            broken.write_text('(global incomplete_effect 99)\n(+\n')
            shell.send(',load ' + json.dumps(str(broken), ensure_ascii=False) + '\r')
            shell.expect('incomplete file; nothing submitted')
            prompt(shell)
            ask(shell, '_G.incomplete_effect', '\r\nnil\r\n')
            ask(shell, '(+ kept 2)', '\r\n42\r\n')
            partial = root / 'partial.fnl'
            partial.write_text('(local partial-value 42)\n(error :load-broke)\n(print :AFTER_RUNTIME_ERROR)\n')
            shell.send(',load partial.fnl\r')
            shell.expect('Runtime error: load-broke')
            assert b'\r\nAFTER_RUNTIME_ERROR\r\n' in shell.transcript
            shell.expect('partial.fnl:2')
            # File evaluation follows normal REPL form/error recovery semantics.
            prompt(shell)
            ask(shell, 'partial-value', '\r\n42\r\n')
            shell.send('(+ kept nil)\r')
            shell.expect('Runtime error:')
            shell.expect(' --> <repl:')
            prompt(shell)
            for path in ['missing.fnl', 'not-lua.lua']:
                shell.send(',load ' + path + '\r')
                shell.expect('load ' if path.endswith('fnl') else 'repl.load_file handles .lua')
                prompt(shell)

            for language in ['lua', 'fnl']:
                name = 'module_' + language
                module = root / (name + '.' + language)

                def module_source(version, fail=False):
                    if fail:
                        return ("_G.module_effect=7\nerror('module-broke')" if language == 'lua'
                                else '(global module_effect 7)\n(error :module-broke)')
                    return (f"return {{fresh=require('repl').doc(function() return {version} end,{{doc='Version {version}.'}})}}"
                            if language == 'lua' else f'{{:fresh (fn [] "Version {version}." {version})}}')

                module.write_text(module_source(1))
                ask(shell, f'(local old-{language} (require :{name}))', '\r\nnil\r\n')
                ask(shell, f'(h old-{language}.fresh)', 'Version 1.')
                module.write_text(module_source(2))
                before = ask(shell, f'(old-{language}.fresh)', '\r\n1\r\n')
                after = ask(shell, ',reload ' + name, 'existing references unchanged.')
                assert before == after, 'comma reload consumed a result number'
                ask(shell, f'(old-{language}.fresh)', '\r\n1\r\n')
                ask(shell, f'(local current-{language} (require :{name}))', '\r\nnil\r\n')
                ask(shell, f'(current-{language}.fr\t)', '\r\n2\r\n')
                ask(shell, f'(h current-{language}.fresh)', 'Version 2.')
                ask(shell, f'(h old-{language}.fresh)', 'Version 1.')
                module.write_text(module_source(2, fail=True))
                shell.send(',reload ' + name + '\r')
                shell.expect('Runtime error: module-broke')
                shell.expect(name + '.' + language + ':2')
                prompt(shell)
                ask(shell, f'(= current-{language} (require :{name}))', '\r\ntrue\r\n')
                ask(shell, '_G.module_effect', '\r\n7\r\n')
                module.write_text(module_source(3))
                ask(shell, f'(local latest-{language} (repl.reload :{name}))', '\r\nnil\r\n')
                ask(shell, f'(latest-{language}.fresh)', '\r\n3\r\n')

            extension = root / 'extension.fnl'
            extension.write_text('{:name :extension :exports {:tool (fn [] "Installed tool." 42)}}')
            ask(shell, '(do (repl.use (require :extension)) (print :INSTALLED))', '\r\nINSTALLED\r\n')
            extension.write_text('(global extension_effect 99) {:name :extension :exports {:tool (fn [] 99)}}')
            shell.send(',reload extension\r')
            shell.expect('replacement is unsupported')
            prompt(shell)
            ask(shell, '(tool) _G.extension_effect', '\r\nnil\r\n')
            ask(shell, '(h tool)', 'Installed tool.')

            for language in ['lua', 'fnl']:
                chunk = root / ('standalone.' + language)
                chunk.write_text('return nil, false, 42' if language == 'lua' else '(values nil false 42)')
                ask(shell, '(repl.load_file ' + json.dumps(str(chunk)) + ')', '\r\nnil\tfalse\t42\r\n')
            shell.close()
        finally:
            shell.cleanup()
    print('Loading checks passed: startup tools/macros, old/new references and docs, module/file failures, completion, scopes, live session recovery')


if __name__ == '__main__':
    check()
