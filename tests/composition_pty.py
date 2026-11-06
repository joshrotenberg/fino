"""Real ordinary-function task composition, value identity and partial effects."""
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


def run(cwd, project, *args):
    return subprocess.run([str(EXE), '--project', str(project), *args], cwd=cwd,
                          capture_output=True, text=True, timeout=10)


def good(result, text):
    assert result.returncode == 0 and not result.stderr, result
    assert result.stdout == text, result


def ask(shell, code, expected):
    shell.send(code + '\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino composition café ') as tmp:
        root = Path(tmp)
        project = root / 'examples/project'
        shutil.copytree(ROOT / 'examples/project', project)
        shutil.copytree(ROOT / 'examples/report', root / 'examples/report')
        caller = root / 'caller'
        caller.mkdir()
        (caller / 'left.txt').write_bytes(b'one two\n')
        (caller / 'right.txt').write_bytes(b'three\nfour five')
        (caller / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        left = 'left.txt: 8 bytes, 1 lines, 2 words\n'
        right = 'right.txt: 15 bytes, 2 lines, 3 words\n'
        delta = 'DELTA (right - left): +7 bytes, +1 lines, +1 words\n'
        # Even broken runtime dependencies do not compromise listing/help.
        library = root / 'examples/report/summary.fnl'
        original = library.read_bytes()
        library.write_text('(error :IMPORT_MUST_NOT_RUN)')
        try:
            listing = run(caller, project, '--tasks')
            assert listing.returncode == 0 and not listing.stderr, listing
            assert 'compare LEFT RIGHT' in listing.stdout, listing
            help_result = run(caller, project, '--task-help', 'compare')
            assert help_result.returncode == 0 and not help_result.stderr, help_result
            assert 'Function: tasks.compare' in help_result.stdout, help_result
        finally:
            library.write_bytes(original)
        good(run(caller, project, '--task', 'compare', 'left.txt', 'right.txt'), left + right + delta)
        good(run(caller, project, '--task', 'compare', 'right.txt', 'left.txt'),
             right + left + 'DELTA (right - left): -7 bytes, -1 lines, -1 words\n')
        good(run(caller, project, '--task', 'compare', 'left.txt', 'left.txt'),
             left + left + 'DELTA (right - left): +0 bytes, +0 lines, +0 words\n')
        for filenames, prior in [(('missing', 'right.txt'), ''), (('left.txt', 'missing'), left),
                                 (('left.txt',), ''), (('left.txt', 'right.txt', 'extra'), '')]:
            failed = run(caller, project, '--task', 'compare', *filenames)
            assert failed.returncode == 1 and failed.stdout == prior, failed
            assert 'DELTA' not in failed.stdout and 'INIT_MUST_NOT_RUN' not in failed.stderr, failed
            assert ('missing' if 'missing' in filenames else 'exactly LEFT RIGHT') in failed.stderr, failed

        # Reusable composition is pure over supplied tables, retaining references.
        probe = caller / 'probe.fnl'
        probe.write_text('''(local tasks (require :tasks))
(local left {:bytes 8 :lines 1 :words 2})
(local right {:bytes 15 :lines 2 :words 3})
(local result (tasks.compare-reports left right))
(assert (rawequal left result.left))
(assert (rawequal right result.right))
(assert (= 7 result.delta.bytes))
(set left.bytes 0)
(assert (= 7 result.delta.bytes))
(assert (= 15 (. (tasks.compare-reports left right) :delta :bytes)))
(print :PURE_OK)
''')
        good(run(caller, project, probe), 'PURE_OK\n')
        shell = Shell('--no-history', '--color', 'never', '--project', str(project),
                      '-i', '--task', 'compare', 'left.txt', 'right.txt', cwd=caller)
        try:
            shell.expect(delta.strip())
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.del\t', ':bytes 7')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            ask(shell, 'script-results.n', '\r\n1\r\n')
            ask(shell, '(local tasks (require :tasks))', '\r\nnil\r\n')
            ask(shell, '(h tasks.compare)', 'Report LEFT, then RIGHT, then compare')
            ask(shell, '(h tasks.compare-reports)', 'Compare existing workspaces without I/O')
            ask(shell, '(s tasks.compare)', '(fn compare [left-file right-file ...]')
            ask(shell, '(i workspace.left.files)', ':bytes 8')
            ask(shell, '(set workspace.left.bytes 0)', '\r\nnil\r\n')
            ask(shell, 'workspace.delta.bytes', '\r\n7\r\n')
            ask(shell, '(local recomputed (tasks.compare-reports workspace.left workspace.right))', '\r\nnil\r\n')
            ask(shell, '(= recomputed.left workspace.left)', '\r\ntrue\r\n')
            ask(shell, 'recomputed.delta.bytes', '\r\n15\r\n')
            shell.close()
        finally:
            shell.cleanup()
        # The same ordinary functions compile without a task-specific runtime.
        compiled = root / 'compiled'
        compiled_project = compiled / 'project'
        (compiled_project / 'src').mkdir(parents=True)
        (compiled / 'report').mkdir()
        shutil.copy2(project / 'fino.toml', compiled_project / 'fino.toml')
        for source, output in [(project / 'src/tasks.fnl', compiled_project / 'src/tasks.lua'),
                               (library, compiled / 'report/summary.lua')]:
            result = subprocess.run([str(EXE), '--compile', '-o', str(output), str(source)],
                                    cwd=caller, capture_output=True, text=True, timeout=10)
            good(result, '')
        shutil.rmtree(root / 'examples')
        assert not list(compiled.rglob('*.fnl'))
        good(run(caller, compiled_project, '--task', 'compare', 'left.txt', 'right.txt'),
             left + right + delta)
        failed = run(caller, compiled_project, '--task', 'compare', 'left.txt', 'missing')
        assert failed.returncode == 1 and failed.stdout == left, failed
        lua = shutil.which('lua')
        if lua:
            code = 'package.path=arg[1]..";"..package.path; local tasks=require("tasks"); local r=tasks.compare("left.txt","right.txt"); assert(r.delta.bytes==7)'
            launcher = compiled / 'compare.lua'
            launcher.write_text(code)
            result = subprocess.run([lua, str(launcher),
                                     str(compiled_project / 'src/?.lua') + ';' + str(compiled / '?.lua')],
                                    cwd=caller, capture_output=True, text=True, timeout=10)
            good(result, left + right + delta)
            print('Ordinary Lua composition checked')
    print('Composition checks passed: ordinary serial calls, order/deltas, inert help, fail-fast and preserved output, pure reuse, live identity/snapshots/help/source, source-free compiled delivery')


if __name__ == '__main__':
    check()
