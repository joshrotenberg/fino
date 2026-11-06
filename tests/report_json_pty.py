"""Whole-report data output, real pipe failures and live JSON workspaces."""
import json
from pathlib import Path
import resource
import select
import signal
import subprocess
import tempfile

from cli_output_pty import closed_pipe
from terminal_pty import EXE, ROOT, Shell
from reporting_pty import ask, run


def document(result, expected):
    assert result.returncode == 0 and not result.stderr, result
    assert result.stdout.endswith('\n') and result.stdout.count('\n') == 1, result
    assert json.loads(result.stdout) == expected, result


def check():
    script = ROOT / 'examples/summarize.fnl'
    with tempfile.TemporaryDirectory(prefix='fino json report café ') as tmp:
        caller = Path(tmp)
        names = ['quote" newline\n café.txt', '--format', 'binary.txt', 'empty.txt']
        contents = [b'one two\n', b'three', b'\x00\xff X\r\n', b'']
        counts = [(8, 1, 2), (5, 1, 1), (6, 1, 2), (0, 0, 0)]
        for name, data in zip(names, contents):
            (caller / name).write_bytes(data)
        order = [0, 1, 2, 3, 0]
        rows = [dict(zip(['file', 'bytes', 'lines', 'words'], [names[i], *counts[i]])) for i in order]
        expected = {'files': rows, 'totals': {'bytes': 27, 'lines': 4, 'words': 7}}
        command = [str(script), '--format=json', '--', *[names[i] for i in order]]
        document(run(caller, *command), expected)
        document(run(caller, script, '--format', 'json', names[3]),
                 {'files': [rows[3]], 'totals': {'bytes': 0, 'lines': 0, 'words': 0}})
        # --format remains an ordinary literal operand in positional task APIs.
        text = run(caller, '--project', ROOT / 'examples/project', '--task', 'report', '--format')
        assert text.returncode == 0 and not text.stderr and text.stdout == '--format: 5 bytes, 1 lines, 1 words\n', text
        for args in [command + ['missing'], [str(script), '--format=json', 'missing']]:
            failed = run(caller, *args)
            assert failed.returncode == 1 and not failed.stdout and 'missing' in failed.stderr, failed

        # A genuine producer/consumer pipe, decoded by an independent runtime.
        producer = subprocess.Popen([str(EXE), *command], cwd=caller,
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            consumer = subprocess.run(['python3', '-c',
                'import json,sys; d=json.load(sys.stdin); assert len(d["files"])==5; '
                'assert d["totals"]["words"]==7; print("JSON_PIPE_OK")'],
                stdin=producer.stdout, capture_output=True, text=True, timeout=10)
            producer.stdout.close()
            producer.stdout = None
            error = producer.communicate(timeout=10)[1]
            assert producer.returncode == 0 and not error, (producer.returncode, error)
            assert consumer.returncode == 0 and consumer.stdout == 'JSON_PIPE_OK\n' and not consumer.stderr, consumer
        finally:
            if producer.poll() is None:
                producer.kill()
                producer.communicate()

        for format in ['text', 'json']:
            args = ['-i', str(script), '--format=' + format, 'empty.txt']
            status, error = closed_pipe(args, caller)
            assert status == 1 and b'Broken pipe' in error and b'panicked' not in error, (status, error)
            # Large data forces writes after the consumer has read a prefix and
            # closed its end, instead of accidentally fitting in the pipe buffer.
            large = 'long-' + 'x' * 180
            (caller / large).write_bytes(b'x')
            child = subprocess.Popen([str(EXE), '-i', str(script), '--format=' + format,
                                      *([large] * 2000)], cwd=caller,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            try:
                assert select.select([child.stdout], [], [], 20)[0], 'no data'
                assert child.stdout.read(1)
                child.stdout.close()
                child.stdout = None
                _, error = child.communicate(timeout=20)
                assert child.returncode == 1 and b'Broken pipe' in error, error
                assert b'panicked' not in error and b'fnl[' not in error, error
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
                if child.stdout is not None:
                    child.stdout.close()
                child.stderr.close()

            def reject_file_writes():
                signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
                resource.setrlimit(resource.RLIMIT_FSIZE, (0, 0))

            with (caller / 'rejected-output').open('wb') as output:
                failed = subprocess.run([str(EXE), *args], cwd=caller, stdout=output,
                                        stderr=subprocess.PIPE, timeout=10,
                                        preexec_fn=reject_file_writes)
            assert failed.returncode == 1 and b'report output' in failed.stderr, failed
            assert (caller / 'rejected-output').read_bytes() == b''

        for embedded in [False, True]:
            if embedded:
                shell = Shell(str(script), '--format=json', 'empty.txt',
                              executable=ROOT / 'target/debug/examples/embed',
                              repl_flags=False, cwd=caller)
            else:
                shell = Shell('--no-history', '--color', 'never', '-i', str(script),
                              '--format=json', 'empty.txt', cwd=caller)
            try:
                shell.expect('"files":')
                shell.expect('fnl[1]> ')
                ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
                ask(shell, 'script-results.n', '\r\n1\r\n')
                ask(shell, '(h workspace.json)', 'Encode a fresh snapshot')
                ask(shell, '(s workspace.data)', '(fn data []')
                ask(shell, '(h workspace.da\t)', 'Snapshot current rows')
                ask(shell, '(local snapshot (workspace.data))', '\r\nnil\r\n')
                ask(shell, '(set (. workspace.files 1 :words) 7)', '\r\nnil\r\n')
                ask(shell, '(values (. snapshot.files 1 :words) workspace.words)', '\r\n0\t0\r\n')
                ask(shell, '(local (text failure) (workspace.json))', '\r\nnil\r\n')
                ask(shell, '(local (value err) ((. (require :fino.json) :decode) text))', '\r\nnil\r\n')
                ask(shell, '(values (. value.files 1 :words) value.totals.words)', '\r\n7\t0\r\n')
                ask(shell, '(= (workspace.refresh) workspace)', '\r\ntrue\r\n')
                ask(shell, 'workspace.words', '\r\n7\r\n')
                ask(shell, '(i workspace)', 'Keys:')
                shell.close()
            finally:
                shell.cleanup()
    print('Report JSON checks passed: independent reader/pipeline, escaped labels/order/duplicates/binary counts, positional tasks, input/closed/early/non-pipe failures, live snapshot/metadata/identity in -i and embedding')


if __name__ == '__main__':
    check()
