"""Rendering preferences in a real terminal, pager, startup, and batch modes."""
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

from terminal_pty import ROOT, Shell


def prompt(shell):
    shell.expect(']> ')
    return int(re.findall(rb'fnl\[(\d+)\]>', shell.transcript)[-1])


def ask(shell, source, expected):
    shell.send(source + '\r')
    shell.expect(expected)
    return prompt(shell)


def check():
    with tempfile.TemporaryDirectory(prefix='fennel rendering ') as tmp:
        root = Path(tmp)
        init = root / 'preferences.fnl'
        init.write_text('''(repl.configure_render {:depth 2 :length 16})
(local data {:a {:b {:c 42}}})
(macro twice [x] `(+ ,x ,x))
''')
        capture = root / 'pager capture'
        capture.write_text('''#!/usr/bin/env python3
import sys
from pathlib import Path
Path(sys.argv[1]).write_bytes(sys.stdin.buffer.read())
print("RENDER_PAGER_DONE", flush=True)
''')
        capture.chmod(0o755)
        output = root / 'captured'
        shell = Shell('--color', 'never', '--no-history', '--init', str(init),
                      cwd=root, env={'PAGER': shlex.join([str(capture), str(output)])})
        try:
            assert prompt(shell) == 1
            ask(shell, 'data', '\r\n{:a {...}}\r\n')
            ask(shell, '(repl.render (v 1) {:depth 8 :length false})', '\r\n{:a {:b {:c 42}}}\r\n')
            ask(shell, '(= data (v 1))', '\r\ntrue\r\n')
            ask(shell, '(local text (string.rep "🙂" 30))', '\r\nnil\r\n')
            ask(shell, 'text', '\r\n"' + '🙂' * 15 + '\r\n... <rendering truncated: length 16;')
            before = int(re.findall(rb'fnl\[(\d+)\]>', shell.transcript)[-1])
            assert ask(shell, '(page (v 1) {:depth 8 :length false})', 'RENDER_PAGER_DONE') == before
            assert output.read_text() == '{:a {:b {:c 42}}}\n'
            ask(shell, '(page (h))', 'RENDER_PAGER_DONE')
            assert 'rendering truncated: length 16' in output.read_text()
            ask(shell, '(page (h) {:length false})', 'RENDER_PAGER_DONE')
            assert 'Ctrl-R searches history.' in output.read_text()
            assert 'rendering truncated' not in output.read_text()
            ask(shell, '(i data {:depth 8 :length false})', 'Value: {:a {:b {:c 42}}}')
            before = int(re.findall(rb'fnl\[(\d+)\]>', shell.transcript)[-1])
            assert ask(shell, '(repl.configure_render {:length 0})', 'positive integer or false') == before
            ask(shell, '(twice 21)', '\r\n42\r\n')
            # Completion remains live after failed configuration and paging.
            shell.send('(repl.configure_r\t {:depth 8 :length false})\r')
            prompt(shell)
            ask(shell, 'data', '\r\n{:a {:b {:c 42}}}\r\n')
            shell.close()
        finally:
            shell.cleanup()

        binary = ROOT / 'target/debug/fino'
        for name, source in [
            ('render.lua', "repl.configure_render{length=4}; print('PRINT_UNCHANGED'); repl.page('é🙂漢xyz'); repl.page('é🙂漢xyz', {length=false})"),
            ('render.fnl', '(repl.configure_render {:length 4}) (print "PRINT_UNCHANGED") (page "é🙂漢xyz") (page "é🙂漢xyz" {:length false})'),
        ]:
            (root / name).write_text(source)
            result = subprocess.run([str(binary), '--color', 'never', name], cwd=root,
                                    capture_output=True, env={'PAGER': '"malformed'}, timeout=10)
            assert result.returncode == 0, result.stderr
            assert result.stderr == b'', result.stderr
            text = result.stdout.decode()
            assert text.startswith('PRINT_UNCHANGED\n"é🙂漢\n... <rendering truncated: length 4;'), text
            assert text.endswith('"é🙂漢xyz"\n'), text
            assert '\x1b' not in text

        result = subprocess.run([str(binary), '--no-init', '--color', 'never'], cwd=root,
                                input='(repl.configure_render {:length 4})\n"é🙂漢xyz"\n(page "é🙂漢xyz" {:length false})\n',
                                text=True, capture_output=True, timeout=10)
        assert result.returncode == 0 and not result.stderr, result
        assert 'rendering truncated: length 4' in result.stdout
        assert result.stdout.endswith('"é🙂漢xyz"\n\n'), repr(result.stdout)
        assert 'fnl[' not in result.stdout and '\x1b' not in result.stdout
    print('Rendering checks passed: startup, depth/Unicode limits, explicit detail, live values, pager capture, recovery/completion, scripts and piped output')


if __name__ == '__main__':
    check()
