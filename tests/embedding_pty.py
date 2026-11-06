"""Run the public embedding/script examples, including actual editor/pager use."""
from pathlib import Path
import re
import shlex
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


def ask(shell, source, expected):
    shell.send(source + '\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    script = ROOT / 'examples/summarize.fnl'
    embed = ROOT / 'target/debug/examples/embed'
    with tempfile.TemporaryDirectory(prefix='fennel embedding ') as tmp:
        root = Path(tmp)
        # Examples must not depend on the source-directory cwd, personal startup,
        # a companion compiler, or a separate Lua/Fennel executable.
        (root / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        document = root / 'café input.txt'
        for content, lines, words in [('', 0, 0), ('one', 1, 1), ('one\n', 1, 1),
                                      ('\n\n', 2, 0), ('héllo 🙂\nlast', 2, 3)]:
            document.write_text(content)
            result = subprocess.run([str(EXE), str(script), str(document)], cwd=root,
                                    capture_output=True, text=True, timeout=10)
            expected = f'{document}: {len(content.encode())} bytes, {lines} lines, {words} words\n'
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout == expected, result.stdout
        document.write_text('one two\n')
        result = subprocess.run([str(EXE), str(script)], cwd=root, capture_output=True,
                                text=True, timeout=10)
        assert result.returncode == 1 and 'Usage: summarize.fnl FILE' in result.stderr, result
        assert str(script) in result.stderr and not result.stdout, result
        result = subprocess.run([str(embed), str(script), str(root / 'missing')], cwd=root,
                                capture_output=True, text=True, timeout=10)
        assert result.returncode == 1 and str(script) in result.stderr, result
        assert 'Fino' not in result.stdout, result

        # The shared handoff preserves bare nil bindings and exact return arity.
        for name, source, expected in [('false.lua', 'return false, 42', 'false\t2\t42'),
                                       ('nil.lua', 'return nil, false', 'nil\t2\tfalse'),
                                       ('none.fnl', '(values)', 'nil\t0\tnil')]:
            file = root / name
            file.write_text(source)
            result = subprocess.run([str(embed), str(file)], cwd=root,
                                    input='(values workspace script-results.n (. script-results 2))\n,exit\n', capture_output=True,
                                    text=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout == expected + '\n', result

        pager = root / 'pager fixture'
        capture = root / 'paged.txt'
        pager.write_text('''#!/usr/bin/env python3
from pathlib import Path
import sys
Path(sys.argv[1]).write_bytes(sys.stdin.buffer.read())
print("EMBED_PAGER_DONE", flush=True)
''')
        pager.chmod(0o755)
        editor = root / 'editor fixture'
        editor.write_text('''#!/usr/bin/env python3
from pathlib import Path
import sys
Path(sys.argv[-1]).write_text('(local edited (+ workspace.words 40))')
''')
        editor.chmod(0o755)
        module = root / 'tools.fnl'
        module.write_text('{:answer (fn [] 1)}')
        shell = Shell(str(script), str(document), executable=embed, cwd=root,
                      repl_flags=False, env={'NO_COLOR': '1', 'XDG_STATE_HOME': str(root / 'state'),
                        'PAGER': shlex.join([str(pager), str(capture)]),
                        'VISUAL': shlex.join([str(editor)])})
        try:
            shell.expect(f'{document}: 8 bytes, 1 lines, 2 words')
            shell.expect('fnl[1]> ')
            ask(shell, '(host-version)', '"example Rust host 0.1"')
            ask(shell, '(workspace.descr\t)', f'"{document}: 8 bytes, 1 lines, 2 words"')
            ask(shell, '(h workspace.describe)', 'Describe the current shared statistics table.')
            ask(shell, '(s workspace.describe)', '(fn describe []')
            ask(shell, '(set workspace.words 3)', '\r\nnil\r\n')
            ask(shell, '(workspace.describe)', '1 lines, 3 words"')
            ask(shell, '(set workspace.words 2)', '\r\nnil\r\n')
            ask(shell, '(page workspace {:depth 8 :length false})', 'EMBED_PAGER_DONE')
            assert re.search(r':words\s+2', capture.read_text()), capture.read_text()
            assert re.search(r':bytes\s+8', capture.read_text()), capture.read_text()
            shell.send(',edit\r')
            shell.expect('(local edited (+ workspace.words 40))')
            # Returned source is still just a review buffer. Submit explicitly.
            shell.send('\r')
            shell.expect('\r\nnil\r\n')
            shell.expect(']> ')
            ask(shell, 'edited', '\r\n42\r\n')
            ask(shell, '(local prior (require :tools))', '\r\nnil\r\n')
            module.write_text('{:answer (fn [] 2)}')
            ask(shell, '(local fresh (repl.reload :tools))', '\r\nnil\r\n')
            ask(shell, '(values (prior.answer) (fresh.answer))', '\r\n1\t2\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert 'INIT_MUST_NOT_RUN' not in shell.transcript.decode()
        # The embedding sample opts out of persistent history.
        assert not (root / 'state').exists()
    print('Embedding checks passed: public script/host examples, Unicode/empty files, return identity, diagnostics, live completion/help/source, editor/pager and module reload')


if __name__ == '__main__':
    check()
