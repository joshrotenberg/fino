"""File-defined Fennel function metadata in the CLI, real terminal and embedding."""
from pathlib import Path
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


SOURCE = '''#!/usr/bin/env fino
(local state {:calls 0})
(fn greet [name ...]
  "Say hello with the live call counter."
  (set state.calls (+ state.calls 1))
  (values (.. "Hello, " name "!") nil ...))
(fn factory [prefix]
  "Construct a returned helper."
  (fn [suffix] "Join the captured prefix and suffix." (.. prefix suffix)))
(fn fail [message] "Raise the supplied message." (error message))
(print :SCRIPT_ONCE)
(values {: state : greet :alias greet :inner (factory "captured-") : fail} nil false nil)
'''


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino script help café ') as tmp:
        root = Path(tmp)
        script = root / 'helpers'
        script.write_text(SOURCE)
        (root / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        shell = Shell('--no-history', '--color', 'never', '-i', str(script), cwd=root)
        try:
            shell.expect('SCRIPT_ONCE\r\n')
            shell.expect('fnl[1]> ')
            ask(shell, '(h workspace.gre\t)', 'Say hello with the live call counter.')
            ask(shell, '(h workspace.alias)', 'name ...')
            ask(shell, '(h workspace.inner)', 'Join the captured prefix and suffix.')
            ask(shell, '(repl.search "Say hello")', 'workspace.greet [function]')
            ask(shell, '(= workspace.greet workspace.alias)', '\r\ntrue\r\n')
            ask(shell, 'workspace.state.calls', '\r\n0\r\n')
            ask(shell, '(values script-results.n (. script-results 2) (. script-results 3) (. script-results 4))',
                '\r\n4\tnil\tfalse\tnil\r\n')
            script.write_text('(error :NEW_SOURCE_MUST_NOT_RUN)')
            ask(shell, '(h workspace.greet)', 'Say hello with the live call counter.')
            ask(shell, '(s workspace.greet)', '(fn greet [name ...]')
            script.unlink()
            ask(shell, '(h workspace.inner)', 'Join the captured prefix and suffix.')
            ask(shell, '(workspace.fail :EXPECTED_SCRIPT_FAILURE)', 'Runtime error: EXPECTED_SCRIPT_FAILURE')
            ask(shell, '(workspace.greet :Ada :tail)', '\r\n"Hello, Ada!"\tnil\t"tail"\r\n')
            ask(shell, '(workspace.inner :value)', '\r\n"captured-value"\r\n')
            ask(shell, 'workspace.state.calls', '\r\n1\r\n')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert shell.transcript.count(b'SCRIPT_ONCE\r\n') == 1
        assert b'INIT_MUST_NOT_RUN' not in shell.transcript
        # The same Runtime path in a host, not a CLI-only metadata installation.
        script.write_text(SOURCE)
        shell = Shell(str(script), executable=ROOT / 'target/debug/examples/embed',
                      repl_flags=False, cwd=root, env={'NO_COLOR': '1'})
        try:
            shell.expect('SCRIPT_ONCE\r\n')
            shell.expect('fnl[1]> ')
            ask(shell, '(h workspace.greet)', 'Say hello with the live call counter.')
            ask(shell, '(h workspace.inner)', 'Join the captured prefix and suffix.')
            ask(shell, 'workspace.state.calls', '\r\n0\r\n')
            ask(shell, '(host-version)', 'example Rust host 0.1')
            shell.close()
        finally:
            shell.cleanup()
        # Piped continuation and the stdin/inline execution modes share docs.
        result = subprocess.run([str(EXE), '--no-init', '--no-history', '-i', str(script)], cwd=root,
                                input='(h workspace.greet)\nworkspace.state.calls\n,exit\n',
                                capture_output=True, text=True, timeout=10)
        assert result.returncode == 0 and not result.stderr, result
        assert 'Say hello with the live call counter.' in result.stdout and result.stdout.endswith('0\n'), result
        source = '(local helper (fn [value] "Whole-source documentation." value)) (page (h helper))'
        for args, stdin in [(['-e', source], None), (['-'], source)]:
            result = subprocess.run([str(EXE), *args], cwd=root, input=stdin,
                                    capture_output=True, text=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert 'value)' in result.stdout and 'Whole-source documentation.' in result.stdout, result
    print('Script metadata checks passed: direct definitions, Tab/help/search/source, aliases/closures, no introspection effects, exact returns, recovery, embedding, pipe/stdin/inline')


if __name__ == '__main__':
    check()
