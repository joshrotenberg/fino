"""Multi-file report: module/CLI separation, live values and relocated artifacts."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from terminal_pty import EXE, ROOT, Shell


def run(cwd, *args, input=None, env=None):
    return subprocess.run([str(EXE), *map(str, args)], cwd=cwd, input=input,
                          env=env, capture_output=True, text=True, timeout=10)


def success(result, expected):
    assert result.returncode == 0 and not result.stderr, result
    assert result.stdout == expected, result


def ask(shell, code, expected):
    shell.send(code + '\r')
    shell.expect(expected)
    shell.expect(']> ')


def help_result(result):
    assert result.returncode == 0 and not result.stderr, result
    assert result.stdout.startswith('Usage: summarize.fnl [-h] [--format FORMAT] [FILE] ...\n'), result
    assert '-h, --help' in result.stdout and '\n   FILE' in result.stdout, result
    assert '_fino_operands' not in result.stdout, result
    return result.stdout


def check():
    with tempfile.TemporaryDirectory(prefix='fino report café ') as tmp:
        root = Path(tmp)
        project, caller = root / 'tool', root / 'caller'
        project.mkdir()
        caller.mkdir()
        shutil.copy2(ROOT / 'examples/summarize.fnl', project / 'summarize.fnl')
        shutil.copytree(ROOT / 'examples/report', project / 'report')
        script = project / 'summarize.fnl'
        # Data paths remain relative to the caller, not the module root.
        (caller / 'first.txt').write_bytes(b'one two\nlast')
        (caller / 'second.txt').write_text('héllo 🙂\n')
        (caller / 'empty.txt').write_bytes(b'')
        (caller / 'binary.txt').write_bytes(b'\x00\xff X\r\n')
        (caller / 'café two words.txt').write_bytes(b'word\n')
        (caller / '--help').write_bytes(b'word\n')
        (caller / '-').write_bytes(b'word\n')
        (caller / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        expected = ('first.txt: 12 bytes, 2 lines, 3 words\n'
                    'second.txt: 12 bytes, 1 lines, 2 words\n'
                    'TOTAL: 24 bytes, 3 lines, 5 words\n')
        success(run(caller, script, 'first.txt', 'second.txt'), expected)
        success(run(caller, script, 'empty.txt'), 'empty.txt: 0 bytes, 0 lines, 0 words\n')
        success(run(caller, script, 'binary.txt'), 'binary.txt: 6 bytes, 1 lines, 2 words\n')
        success(run(caller, script, 'first.txt', 'first.txt'),
                'first.txt: 12 bytes, 2 lines, 3 words\n' * 2 +
                'TOTAL: 24 bytes, 4 lines, 6 words\n')
        success(run(caller, script, 'café two words.txt'),
                'café two words.txt: 5 bytes, 1 lines, 1 words\n')
        success(run(caller, script, '--', '--help'), '--help: 5 bytes, 1 lines, 1 words\n')
        success(run(caller, script, '-'), '-: 5 bytes, 1 lines, 1 words\n')
        help_text = help_result(run(caller, script, '--help'))
        success(run(caller, script, 'missing.txt', '-h'), help_text)
        # The ordinary task and library APIs still accept positional filenames.
        success(run(caller, '--project', ROOT / 'examples/project', '--task', 'report', '--help'),
                '--help: 5 bytes, 1 lines, 1 words\n')
        for args, message in [((), 'Usage: summarize.fnl FILE [FILE ...]'),
                              (('first.txt', 'missing.txt'), 'missing.txt'),
                              (('first.txt', '--unknown'), 'unknown option'),
                              (('--help', '--unknown'), 'unknown option'),
                              (('-h', '--help'), 'must be used at most'),
                              (('--help=yes',), 'does not take arguments'),
                              (('--format', 'yaml'), '--format must be text or json')]:
            failed = run(caller, script, *args)
            assert failed.returncode == 1 and not failed.stdout, failed
            assert message in failed.stderr and 'fnl[' not in failed.stderr, failed

        # Import needs neither argv nor data files and must not launch the CLI.
        probe = project / 'probe.fnl'
        probe.write_text('''(local s (require :report.summary))
(local counts (s.count "one two" :memory))
(print :LOADED counts.bytes counts.lines counts.words)
''')
        success(run(caller, probe), 'LOADED\t7\t1\t2\n')
        invalid = project / 'invalid.fnl'
        invalid.write_text('(local s (require :report.summary)) (s.report [])')
        failed = run(caller, invalid)
        assert failed.returncode == 1 and not failed.stdout, failed
        assert 'summary.report expects at least one filename' in failed.stderr, failed

        # Real shebang invocation through an isolated PATH, from another cwd.
        binary_dir = root / 'bin'
        binary_dir.mkdir()
        shutil.copy2(EXE, binary_dir / 'fino')
        script.chmod(0o755)
        env = dict(os.environ, PATH=str(binary_dir) + os.pathsep + os.environ['PATH'])
        result = subprocess.run([str(script), 'first.txt', 'second.txt'], cwd=caller,
                                env=env, capture_output=True, text=True, timeout=10)
        success(result, expected)
        result = subprocess.run([str(script), '--format=json', 'first.txt', 'second.txt'],
                                cwd=caller, env=env, capture_output=True, text=True, timeout=10)
        assert result.returncode == 0 and not result.stderr, result
        json_expected = {'files': [
            {'file': 'first.txt', 'bytes': 12, 'lines': 2, 'words': 3},
            {'file': 'second.txt', 'bytes': 12, 'lines': 1, 'words': 2}],
            'totals': {'bytes': 24, 'lines': 3, 'words': 5}}
        assert json.loads(result.stdout) == json_expected, result
        result = subprocess.run([str(script), '-h'], cwd=caller, env=env,
                                capture_output=True, text=True, timeout=10)
        success(result, help_text)

        # Help is a successful zero-return script, including the public host.
        for embedded in [False, True]:
            if embedded:
                shell = Shell(str(script), '--help', executable=ROOT / 'target/debug/examples/embed',
                              repl_flags=False, cwd=caller)
            else:
                shell = Shell('--no-history', '--color', 'never', '-i', str(script), '--help', cwd=caller)
            try:
                shell.expect('Usage: summarize.fnl')
                shell.expect('fnl[1]> ')
                ask(shell, '(values workspace script-results.n (. package.loaded :report.summary))',
                    '\r\nnil\t0\tnil\r\n')
                ask(shell, '(h (. (require :fino.cli) :help))', 'without parsing argv')
                shell.close()
            finally:
                shell.cleanup()

        shell = Shell('--no-history', '--color', 'never', '-i', str(script),
                      'first.txt', 'second.txt', cwd=caller)
        try:
            shell.expect('TOTAL: 24 bytes, 3 lines, 5 words')
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.by\t', '\r\n24\r\n')
            ask(shell, '(h workspace.refresh)', 'Recompute totals from the current in-memory rows')
            ask(shell, '(s workspace.refresh)', '(fn refresh []')
            ask(shell, '(i (. workspace.files 2))', ':words 2')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            ask(shell, 'script-results.n', '\r\n1\r\n')
            # The cached module works after the temporary script root unwinds.
            ask(shell, '(local s (require :report.summary))', '\r\nnil\r\n')
            ask(shell, '(h s.count)', 'Count bytes, lines and ASCII-whitespace-separated words')
            ask(shell, '(set (. workspace.files 1 :words) 7)', '\r\nnil\r\n')
            ask(shell, '(do (workspace.refresh) workspace.words)', '\r\n9\r\n')
            ask(shell, '(workspace.describe)', 'TOTAL: 24 bytes, 3 lines, 9 words')
            shell.close()
        finally:
            shell.cleanup()

        for source in [script, project / 'report/summary.fnl']:
            success(run(caller, '--check', source), '')
        # Compile each module explicitly. --compile does not bundle dependencies.
        artifact = root / 'artifact'
        (artifact / 'report').mkdir(parents=True)
        for source, output in [(script, artifact / 'summarize.lua'),
                               (project / 'report/summary.fnl', artifact / 'report/summary.lua')]:
            success(run(caller, '--compile', '-o', output, source), '')
        # Emit Lua only: carry the adapter, unchanged engine and provenance too.
        (artifact / 'fino').mkdir()
        dependencies = [(ROOT / 'lua/fino/cli.lua', 'fino/cli.lua'),
                        (ROOT / 'vendor/argparse/argparse.lua', 'fino/_argparse.lua'),
                        (ROOT / 'vendor/argparse/LICENSE', 'ARGPARSE-LICENSE'),
                        (ROOT / 'vendor/argparse/README.md', 'ARGPARSE-README.md'),
                        (ROOT / 'vendor/argparse/manifest.json', 'ARGPARSE-manifest.json'),
                        (ROOT / 'lua/fino/json.lua', 'fino/json.lua'),
                        (ROOT / 'vendor/lunajson/decoder.lua', 'fino/_lunajson_decoder.lua'),
                        (ROOT / 'vendor/lunajson/encoder.lua', 'fino/_lunajson_encoder.lua'),
                        (ROOT / 'vendor/lunajson/LICENSE', 'LUNAJSON-LICENSE'),
                        (ROOT / 'vendor/lunajson/README.md', 'LUNAJSON-README.md'),
                        (ROOT / 'vendor/lunajson/CHANGELOG.md', 'LUNAJSON-CHANGELOG.md'),
                        (ROOT / 'vendor/lunajson/manifest.json', 'LUNAJSON-manifest.json')]
        for source, name in dependencies:
            shutil.copy2(source, artifact / name)
        relocated = root / 'relocated artifact'
        artifact.rename(relocated)
        shutil.rmtree(project)
        for source, name in dependencies:
            assert (relocated / name).read_bytes() == source.read_bytes(), name
        success(run(caller, relocated / 'summarize.lua', 'first.txt', 'second.txt'), expected)
        result = run(caller, relocated / 'summarize.lua', '--format=json', 'first.txt', 'second.txt')
        assert result.returncode == 0 and not result.stderr and json.loads(result.stdout) == json_expected, result
        # When available, ordinary Lua also runs the source-free artifact. Its
        # standard loader needs an explicit path; Fino supplies script-root lookup.
        lua = shutil.which('lua')
        if lua:
            lua_env = dict(os.environ, LUA_PATH=str(relocated / '?.lua'),
                           LUA_PATH_5_4=str(relocated / '?.lua'), LUA_PATH_5_5=str(relocated / '?.lua'),
                           LUA_CPATH='/no-native/?.so', LUA_CPATH_5_4='/no-native/?.so',
                           LUA_CPATH_5_5='/no-native/?.so')
            result = subprocess.run([lua, str(relocated / 'summarize.lua'),
                                     'first.txt', 'second.txt'], cwd=caller,
                                    env=lua_env, capture_output=True, text=True, timeout=10)
            success(result, expected)
            result = subprocess.run([lua, str(relocated / 'summarize.lua'), '--format=json',
                                     'first.txt', 'second.txt'], cwd=caller,
                                    env=lua_env, capture_output=True, text=True, timeout=10)
            assert result.returncode == 0 and not result.stderr and json.loads(result.stdout) == json_expected, result
            for args, output in [(('--', '--help'), '--help: 5 bytes, 1 lines, 1 words\n'),
                                 (('-h',), help_text)]:
                result = subprocess.run([lua, str(relocated / 'summarize.lua'), *args], cwd=caller,
                                        env=lua_env, capture_output=True, text=True, timeout=10)
                success(result, output)
            # Neither help nor an invalid argv needs even the report module.
            report = relocated / 'report'
            report.rename(relocated / 'unavailable-report')
            for exe, extra_env in [(str(EXE), None), (lua, lua_env)]:
                for args, message in [(('--help',), None), ((), 'Usage: summarize.fnl FILE'),
                                      (('missing', '--unknown'), 'unknown option')]:
                    r = subprocess.run([exe, str(relocated / 'summarize.lua'), *args], cwd=caller,
                                       env=extra_env, capture_output=True, text=True, timeout=10)
                    if message is None:
                        success(r, help_text)
                    else:
                        assert r.returncode == 1 and not r.stdout and message in r.stderr, r
            (relocated / 'unavailable-report').rename(report)
            version = subprocess.run([lua, '-e', 'print(_VERSION)'], capture_output=True,
                                     text=True, check=True).stdout.strip()
            print('Standalone artifact checked with', version)
        else:
            print('Standalone Lua unavailable; relocated artifact checked with Fino only')
        samples = []
        for _ in range(5):
            start = time.perf_counter()
            success(run(caller, relocated / 'summarize.lua', 'first.txt', 'second.txt'), expected)
            samples.append(round((time.perf_counter() - start) * 1000, 3))
        print('Compiled-report wall milliseconds (5 local subprocess samples, not a benchmark):',
              json.dumps(samples))
    print('Reporting checks passed: counts/order/failures, inert help/options, positional tasks, PATH/cwd, zero-return help/embedding, live identity/help/source/completion/inspection, complete compiled Lua relocation')


if __name__ == '__main__':
    check()
