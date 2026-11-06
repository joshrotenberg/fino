"""Real process-module terminal discovery, Ctrl-C, group cleanup and piped output."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import tempfile
import time

from terminal_pty import EXE, ROOT, Shell


def wait_file(path, shell=None):
    end = time.monotonic() + 5
    while time.monotonic() < end:
        try:
            return json.loads(path.read_text())
        except (FileNotFoundError, json.JSONDecodeError):
            if shell and select.select([shell.fd], [], [], 0)[0]:
                data = os.read(shell.fd, 65536)
                shell.pending += data
                shell.transcript += data
            time.sleep(0.01)
    raise AssertionError(f'no child readiness: {path}; {shell.transcript if shell else ""!r}')


def gone(pid):
    end = time.monotonic() + 5
    while time.monotonic() < end:
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return
        time.sleep(0.01)
    raise AssertionError(f'fixture process {pid} survived cancellation')


def ask(shell, code, expected):
    shell.send(code + '\r')
    shell.expect(expected)
    if not expected.endswith(']> '):
        shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fino process café ') as tmp:
        root = Path(tmp)
        worker = root / 'worker.py'
        worker.write_text('''import json, os, pathlib, subprocess, sys, time
if sys.argv[1] == 'desc':
    pathlib.Path(sys.argv[2]).write_text('ready')
    time.sleep(60)
else:
    marker = pathlib.Path(sys.argv[2])
    ready = marker.with_suffix('.desc')
    child = subprocess.Popen([sys.executable, __file__, 'desc', str(ready)], stdin=subprocess.DEVNULL)
    while not ready.exists(): time.sleep(.001)
    marker.write_text(json.dumps({'root':os.getpid(), 'desc':child.pid, 'pgid':os.getpgrp()}))
    time.sleep(60)
''')
        for interactive in [False, True]:
            marker = root / ('repl.json' if interactive else 'script.json')
            # A large supplied input fills stdin while both fixtures sleep.
            # Terminal Ctrl-C must still reach the host evaluator's pump.
            argv = [sys.executable, str(worker), 'root', str(marker)]
            source = root / 'run.lua'
            source.write_text("return require('fino.process').run(" +
                              '{' + ','.join(json.dumps(a, ensure_ascii=False) for a in argv) + '},' +
                              "{input=string.rep('x',1024*1024)})")
            ids = None
            if interactive:
                shell = Shell('--color', 'never', '--no-history')
                try:
                    shell.expect('fnl[1]> ')
                    ask(shell, '(local process (require :fino.process))', 'fnl[2]> ')
                    # Actual Tab completion, then built-in help; both are inert.
                    shell.send('process.r\t')
                    shell.send('\x03')
                    shell.expect('Input cleared.')
                    shell.expect('fnl[2]> ')
                    ask(shell, '(= process.r\t process.run)', '\r\ntrue\r\n')
                    ask(shell, '(h process.run)', 'Run literal argv with bounded byte capture')
                    assert not marker.exists()
                    ask(shell, '(local kept 21)', 'fnl[5]> ')
                    command = '(process.run [' + ' '.join(json.dumps(a, ensure_ascii=False) for a in argv) + '] {:input (string.rep "x" 1048576)})'
                    shell.send('\x1b[200~' + command + '\x1b[201~\r')
                    ids = wait_file(marker, shell)
                    assert ids['pgid'] == ids['root'] != shell.pid
                    shell.send('\x03')
                    shell.expect('Evaluation interrupted.')
                    shell.expect('fnl[5]> ')
                    gone(ids['root'])
                    gone(ids['desc'])
                    ask(shell, '(* kept 2)', '\r\n42\r\n')
                    ask(shell, '(local result (process.run ["/bin/echo" "retained"]))', 'fnl[7]> ')
                    ask(shell, 'result.stdout', '"retained\r\n"')
                    ask(shell, '(i result)', 'Keys: code, stderr, stdin-bytes')
                    shell.close()
                finally:
                    if ids and not shell.reaped:
                        # Only failure recovery, while the owning host is live.
                        try:
                            os.killpg(ids['pgid'], signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                    shell.cleanup()
            else:
                process = subprocess.Popen([str(EXE), str(source)], stdin=subprocess.DEVNULL,
                                           stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                try:
                    ids = wait_file(marker)
                    assert ids['pgid'] == ids['root'] != os.getpgrp()
                    process.send_signal(signal.SIGINT)
                    stdout, stderr = process.communicate(timeout=5)
                    assert process.returncode == 130 and stdout == b'', (process.returncode, stdout, stderr)
                    assert b'evaluation interrupted' in stderr, stderr
                    gone(ids['root'])
                    gone(ids['desc'])
                finally:
                    if process.poll() is None:
                        if ids:
                            try:
                                os.killpg(ids['pgid'], signal.SIGKILL)
                            except ProcessLookupError:
                                pass
                        process.kill()
                        process.wait()

        # Capture never inserts a banner/result dump or decodes arbitrary bytes.
        source = root / 'bytes.lua'
        # NUL in argv is rejected; produce binary bytes in an explicit child shell.
        source.write_text("local r=assert(require('fino.process').run({'/bin/sh','-c',[[printf 'a\\000b']]})); io.write(r.stdout)")
        result = subprocess.run([str(EXE), str(source)], capture_output=True, timeout=5)
        assert result.returncode == 0 and result.stdout == b'a\0b' and result.stderr == b'', result
        retained = root / 'retained.lua'
        retained.write_text("return require('fino.process').run({'/bin/echo','from-script'})")
        shell = Shell('--color', 'never', '--no-history', '-i', str(retained))
        try:
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.suc\t', '\r\ntrue\r\n')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            ask(shell, 'script-results.n', '\r\n2\r\n')
            ask(shell, '(= (. script-results 2) nil)', '\r\ntrue\r\n')
            shell.close()
        finally:
            shell.cleanup()
        repl = subprocess.run([str(EXE), '--no-init', '--color', 'never', '--no-history'],
                              input=b'(local p (require :fino.process))\n(. (p.run ["/bin/echo" "pipe"]) :stdout)\n',
                              capture_output=True, timeout=5)
        assert repl.returncode == 0 and b'pipe' in repl.stdout and not repl.stderr, repl
        shell = Shell(executable=ROOT / 'target/debug/examples/live')
        try:
            shell.expect('fnl[1]> ')
            shell.expect('[heartbeat]')
            shell.send('(do (print :PROCESS_STARTED) ((. (require :fino.process) :run) ["/bin/sleep" "0.3"]) (print :PROCESS_DONE))\r')
            shell.expect('\r\nPROCESS_STARTED\r\n')
            shell.expect('[heartbeat]')
            shell.expect('\r\nPROCESS_DONE\r\n')
            shell.expect('fnl[1]> ')
            shell.close()
        finally:
            shell.cleanup()
    print('Process PTY checks passed: completion/help, retained results, script/REPL Ctrl-C, group cleanup, binary/piped output')


if __name__ == '__main__':
    check()
