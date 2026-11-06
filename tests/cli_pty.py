"""CLI adapter in real REPLs, embedding, piped scripts and standalone delivery."""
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
    with tempfile.TemporaryDirectory(prefix='fino cli café ') as tmp:
        root = Path(tmp)
        (root / 'fino').mkdir()
        for source, name in [(ROOT / 'lua/fino/cli.lua', 'fino/cli.lua'),
                             (ROOT / 'vendor/argparse/argparse.lua', 'fino/_argparse.lua'),
                             (ROOT / 'vendor/argparse/LICENSE', 'ARGPARSE-LICENSE'),
                             (ROOT / 'vendor/argparse/manifest.json', 'ARGPARSE-manifest.json'),
                             (ROOT / 'tests/fixtures/cli_api.lua', 'probe.lua')]:
            shutil.copy2(source, root / name)
            assert (root / name).read_bytes() == source.read_bytes()
        expected = 'CLI_API: inert parse/help, explicit argv, fixed arity, returned failures, raw validation\n'
        result = subprocess.run([str(EXE), str(root / 'probe.lua')], cwd=root,
                                capture_output=True, text=True, timeout=10)
        assert result.returncode == 0 and result.stdout == expected and not result.stderr, result
        lua = shutil.which('lua')
        if lua:
            env = dict(os.environ, LUA_PATH=str(root / '?.lua'), LUA_PATH_5_5=str(root / '?.lua'),
                       LUA_PATH_5_4=str(root / '?.lua'), LUA_CPATH='/no-native/?.so')
            result = subprocess.run([lua, str(root / 'probe.lua')], cwd=root,
                                    env=env, capture_output=True, text=True, timeout=10)
            assert result.returncode == 0 and result.stdout == expected and not result.stderr, result

        source = root / 'parse.lua'
        source.write_text('''local cli=require('fino.cli')
local spec={name='demo',operand='FILE',options={{name='help',short='h',kind='flag'}}}
local result,failure=cli.parse(spec,arg)
return result,failure
''')
        for embedded in [False, True]:
            if embedded:
                shell = Shell(str(source), '--help', executable=ROOT / 'target/debug/examples/embed',
                              repl_flags=False, cwd=root)
            else:
                shell = Shell('--no-history', '--color', 'never', '-i', str(source), '--help', cwd=root)
            try:
                shell.expect('fnl[1]> ')
                ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
                ask(shell, '(values script-results.n workspace.options.help)', '\r\n2\ttrue\r\n')
                ask(shell, '(local cli (require :fino.cli))', '\r\nnil\r\n')
                ask(shell, '(= cli.p\t cli.parse)', '\r\ntrue\r\n')
                ask(shell, '(h cli.parse)', 'no printing or host exit')
                ask(shell, '(h cli.help)', 'without parsing argv')
                ask(shell, '(i workspace.options)', ':help true')
                ask(shell, '(cli.help {:name "demo"})', 'Usage: demo')
                shell.close()
            finally:
                shell.cleanup()

        # Expected failures are data, without forcing an exit or hiding arity.
        shell = Shell('--no-history', '--color', 'never', '-i', str(source), '--unknown', cwd=root)
        try:
            shell.expect('fnl[1]> ')
            ask(shell, '(values workspace script-results.n (. script-results 2 :kind))',
                '\r\nnil\t2\t"argument"\r\n')
            shell.close()
        finally:
            shell.cleanup()

        piped = subprocess.run([str(EXE), '--language', 'lua', '-'], cwd=root,
                               input='local c=require("fino.cli"); assert(c.parse({name="pipe"},{})); print("PIPE_OK")',
                               capture_output=True, text=True, timeout=10)
        assert piped.returncode == 0 and piped.stdout == 'PIPE_OK\n' and not piped.stderr, piped
        # Only the reporting entry interprets options; -- protects literal names.
        literal = root / '--help'
        literal.write_text('word\n')
        result = subprocess.run([str(EXE), str(ROOT / 'examples/summarize.fnl'), '--help'],
                                cwd=root, capture_output=True, text=True, timeout=10)
        assert result.returncode == 0 and not result.stderr, result
        assert result.stdout.startswith('Usage: summarize.fnl') and '--help:' not in result.stdout, result
        result = subprocess.run([str(EXE), str(ROOT / 'examples/summarize.fnl'), '--', '--help'],
                                cwd=root, capture_output=True, text=True, timeout=10)
        assert result.returncode == 0 and result.stdout == '--help: 5 bytes, 1 lines, 1 words\n', result
    print('CLI adapter checks passed: inert API corpus, relocated Lua dependency tree, live help/completion/results, embedding, piped input and explicit report options')


if __name__ == '__main__':
    check()
