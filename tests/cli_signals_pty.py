"""Actual CLI SIGINT phases, connected unread pipes and frontend scope ownership."""
import json
import os
from pathlib import Path
import pty
import select
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import termios
import time

from terminal_pty import EXE, Shell
from process_pty import gone, wait_file as wait_group


def check():
    assert EXE.is_file(), 'run cargo build --offline --locked --all-targets first'
    observations = []
    evidence = os.environ.get('FINO_CLI_SIGNALS_EVIDENCE')

    def record(value):
        observations.append(value)
        if evidence:
            Path(evidence).write_text(json.dumps(observations, indent=2) + '\n')

    with tempfile.TemporaryDirectory(prefix='fino CLI signals café ') as tmp:
        root = Path(tmp)
        copied = root / 'fino'
        shutil.copy2(EXE, copied)
        env = dict(os.environ, TERM='xterm-256color', LC_ALL='C')

        def start(*args):
            return subprocess.Popen([str(copied), '--no-init', '--no-history', *map(str, args)],
                                    cwd=root, env=env, start_new_session=True,
                                    stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE)

        def cleanup(child):
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait()
            for stream in (child.stdin, child.stdout, child.stderr):
                if stream:
                    stream.close()

        def wait_file(child, path):
            deadline = time.monotonic() + 10
            while not path.exists():
                assert child.poll() is None, child.communicate()
                assert time.monotonic() < deadline, ('missing marker', path)
                time.sleep(.01)

        def cancel_unread(child, kind, stream=None, expected=130):
            if stream:
                assert select.select([stream], [], [], 10)[0], (kind, 'no output')
            # Readiness proves the body/OS write was reached. Allow its active
            # operation to return before selecting the post-evaluation phase.
            time.sleep(.15)
            assert child.poll() is None, (kind, child.communicate())
            child.send_signal(signal.SIGINT)
            status = child.wait(timeout=5)  # Never drain a pipe to enable exit.
            out, err = child.communicate(timeout=2)
            out, err = out or b'', err or b''
            record({'kind': kind, 'status': status, 'stdout-bytes': len(out),
                    'stderr-bytes': len(err), 'wait-before-reader': True})
            assert status == expected, (kind, status, out[:200], err[:200])
            return out, err

        # Plain input remains connected and open. Earlier effects/results persist.
        marker = root / 'idle-prior'
        child = start()
        try:
            child.stdin.write(b'(do (local f (assert (io.open "idle-prior" :w))) (f:close) 42)\n')
            child.stdin.flush()
            wait_file(child, marker)
            out, err = cancel_unread(child, 'plain-idle', child.stdout)
            assert out == b'42\n' and not err
        finally:
            cleanup(child)

        # A short native Lua stdio write stays buffered at the subsequent plain
        # idle read. Hard cancellation can discard it without a flush.
        buffered = 'io.write("buffered");local f=assert(io.open("buffered-ready","w"));f:close()'
        child = start('-i', '--language', 'lua', '-e', buffered)
        try:
            wait_file(child, root / 'buffered-ready')
            out, err = cancel_unread(child, 'buffered-idle-output')
            assert not out and not err
        finally:
            cleanup(child)
        child = start('-i', '--language', 'lua', '-e', buffered)
        try:
            out, err = child.communicate(timeout=10)
            assert child.returncode == 0 and out == b'buffered' and not err
            record({'kind': 'healthy-buffered-output', 'status': 0, 'stdout-bytes': len(out)})
        finally:
            cleanup(child)
        child = start()
        try:
            out, err = child.communicate(b'42\n', timeout=10)
            assert child.returncode == 0 and out == b'42\n' and not err
            record({'kind': 'healthy-input', 'status': child.returncode})
        finally:
            cleanup(child)

        queue = '''local emit = require('repl').emit
for i=1,100 do emit(string.rep('x',60000)) end
local f=assert(io.open('BODY_MARKER','w'));f:write('done');f:close()
'''
        (root / 'init.fnl').write_text('(local f (assert (io.open "LATER_STAGE" :w))) (f:close)')
        for kind in ('inline', 'script', 'task', 'config'):
            marker = root / ('body-' + kind)
            source = queue.replace('BODY_MARKER', marker.name)
            if kind == 'inline':
                args = ['-i', '--init', 'init.fnl', '--language', 'lua', '-e', source]
            elif kind == 'script':
                (root / 'drain.lua').write_text(source)
                args = ['-i', '--init', 'init.fnl', 'drain.lua']
            elif kind == 'task':
                (root / 'tasks.lua').write_text('return {run=function()\n' + source + '\nend}')
                (root / 'fino.toml').write_text('version=1\npaths=["."]\n[tasks.drain]\nmodule="tasks"\nfunction="run"\n')
                args = ['-i', '--init', 'init.fnl', '--project', 'fino.toml', '--task', 'drain']
            else:
                (root / 'setup.fnl').write_text('''(local emit (. (require :repl) :emit))
(for [_ 1 100] (emit (string.rep "x" 60000)))
(local f (assert (io.open "body-config" :w))) (f:close)
{:version 1 :tasks {:later {:run (fn [] (error :LATER_TASK))}}}
''')
                args = ['--project', 'setup.fnl', '--tasks']
            child = start(*args)
            try:
                wait_file(child, marker)
                out, err = cancel_unread(child, kind + '-queue-drain', child.stdout)
                assert 0 < len(out) < 6_000_100 and not err
                assert not (root / 'LATER_STAGE').exists()
            finally:
                cleanup(child)
        child = start('--language', 'lua', '-e', queue.replace('BODY_MARKER', 'healthy-queue'))
        try:
            out, err = child.communicate(timeout=15)
            assert child.returncode == 0 and out == (b'x' * 60000 + b'\n') * 100 and not err
            record({'kind': 'healthy-queue-drain', 'status': 0, 'stdout-bytes': len(out)})
        finally:
            cleanup(child)

        # Output owned by the plain terminal can block after the VM returned.
        for kind, source in [('result', '(repl.render (string.rep "x" 6000000) {:length false})'),
                             ('document', '(page (string.rep "x" 6000000) {:length false})')]:
            child = start()
            try:
                child.stdin.write((source + '\n(do (local f (assert (io.open "LATER_FORM" :w))) (f:close))\n').encode())
                child.stdin.flush()
                out, err = cancel_unread(child, 'plain-' + kind, child.stdout)
                assert 0 < len(out) < 6_000_010 and not err
                assert not (root / 'LATER_FORM').exists()
            finally:
                cleanup(child)

        # Artifact stdout is a saved descriptor, distinct from diagnostic stdout.
        (root / 'large.fnl').write_text('"' + 'x' * 1_000_000 + '"')
        child = start('--compile', 'large.fnl')
        try:
            out, err = cancel_unread(child, 'compiler-artifact', child.stdout)
            assert 0 < len(out) < 1_000_100 and not err
        finally:
            cleanup(child)
        child = start('--compile', 'large.fnl')
        try:
            out, err = child.communicate(timeout=15)
            assert child.returncode == 0 and len(out) > 1_000_000 and not err
            record({'kind': 'healthy-compiler-artifact', 'status': 0, 'stdout-bytes': len(out)})
        finally:
            cleanup(child)

        # The error reaches main's final stderr write after run/Runtime teardown.
        (root / 'large-error.lua').write_text('error(string.rep("E",1000000))')
        child = start('large-error.lua')
        try:
            out, err = cancel_unread(child, 'final-diagnostic', child.stderr)
            assert not out and 0 < len(err) < 1_100_000 and b'panicked' not in err
        finally:
            cleanup(child)

        # A failing protected frontend must restore command scope before main's
        # final diagnostic. No Rustyline setup is reached after this init error.
        (root / 'error-init.fnl').write_text('(error (string.rep "E" 1000000))')
        master, slave = pty.openpty()
        child = subprocess.Popen([str(copied), '--no-init', '--no-history', '--init', 'error-init.fnl'],
                                 cwd=root, env=env, start_new_session=True,
                                 stdin=slave, stdout=slave, stderr=subprocess.PIPE)
        os.close(slave)
        try:
            out, err = cancel_unread(child, 'frontend-error-final-diagnostic', child.stderr)
            assert not out and 0 < len(err) < 1_100_000
        finally:
            cleanup(child)
            os.close(master)

        # Active request delivery wins over the command idle-exit branch. The
        # recovered plain session admits a fresh operation without stale cancel.
        child = start()
        try:
            child.stdin.write(b'(do (local f (assert (io.open "active" :w))) (f:close) (while true))\n')
            child.stdin.flush()
            wait_file(child, root / 'active')
            child.send_signal(signal.SIGINT)
            assert select.select([child.stderr], [], [], 5)[0]
            diagnostic = child.stderr.readline()
            assert b'interrupted' in diagnostic and child.poll() is None, diagnostic
            child.stdin.write(b'42\n'); child.stdin.flush()
            assert select.select([child.stdout], [], [], 5)[0]
            assert child.stdout.readline() == b'42\n'
            out, err = cancel_unread(child, 'active-recovery-then-idle')
            assert not out and not err
            record({'kind': 'active-request-first', 'diagnostic': diagnostic.decode(),
                    'fresh-operation': 42})
        finally:
            cleanup(child)

        # A synchronous native group is reaped before the REPL reaches its next
        # form/idle input. Independently detached user processes are outside it.
        (root / 'worker.py').write_text('''import json, os, pathlib, subprocess, sys, time
if sys.argv[1] == 'desc':
    pathlib.Path('desc-ready').touch()
else:
    pathlib.Path('group-owner').write_text(str(os.getpid()))
    child = subprocess.Popen([sys.executable, __file__, 'desc'], stdin=subprocess.DEVNULL)
    while not pathlib.Path('desc-ready').exists(): time.sleep(.001)
    pathlib.Path('group.json').write_text(json.dumps({'root':os.getpid(), 'desc':child.pid}))
time.sleep(60)
''')
        argv = ' '.join(json.dumps(value, ensure_ascii=False)
                        for value in (sys.executable, str(root / 'worker.py'), 'root'))
        child = start()
        ids = None
        try:
            child.stdin.write(('((. (require :fino.process) :run) [' + argv + '])\n'
                               '(do (local f (assert (io.open "after-group" :w))) (f:close) 42)\n').encode())
            child.stdin.flush()
            wait_file(child, root / 'group.json')
            ids = wait_group(root / 'group.json')
            child.send_signal(signal.SIGINT)
            wait_file(child, root / 'after-group')
            gone(ids['root']); gone(ids['desc'])
            out, err = cancel_unread(child, 'native-group-reaped-before-idle', child.stdout)
            assert out == b'42\n' and b'interrupted' in err
        finally:
            if child.poll() is None and (root / 'group-owner').exists():
                try:
                    os.killpg(int((root / 'group-owner').read_text()), signal.SIGKILL)
                except ProcessLookupError:
                    pass
            cleanup(child)

        # Exercise real Runtime operation completion boundaries repeatedly.
        # Natural completion may win the race, so both 0 and 130 are legitimate.
        races = []
        for index in range(16):
            marker = root / ('race-' + str(index))
            source = ('local f=assert(io.open(' + json.dumps(str(marker), ensure_ascii=False) + ',"w"));f:close();'
                      'local n=0;for i=1,200000 do n=n+i end;return n')
            child = start('--language', 'lua', '-e', source)
            try:
                wait_file(child, marker)
                time.sleep((index % 4) * .001)
                child.send_signal(signal.SIGINT)
                out, err = child.communicate(timeout=5)
                assert child.returncode in (0, 130) and not out, (child.returncode, err)
                assert not err or b'interrupted' in err, err
                if child.returncode == 0:
                    assert not err, err
                races.append(child.returncode)
            finally:
                cleanup(child)
        record({'kind': 'operation-boundary-races', 'statuses': races})

        # Before callback installation, '-' collects the source with OS policy.
        child = start('-')
        try:
            child.stdin.write(b'(print :NOT_EXECUTED)\n'); child.stdin.flush()
            out, err = cancel_unread(child, 'prehandler-source', expected=-signal.SIGINT)
            assert not out and not err
        finally:
            cleanup(child)

        # Both mixed-TTY -i directions use plain input and the command exit path.
        owner = root / 'unexpected-owner.py'
        owner.write_text('from pathlib import Path\nPath("UNEXPECTED_OWNER").touch()\n')
        owner_env = dict(env, VISUAL=shlex.join([sys.executable, str(owner)]),
                         PAGER=shlex.join([sys.executable, str(owner)]))
        for tty_input in (False, True):
            master, slave = pty.openpty()
            original_terminal = termios.tcgetattr(slave)
            streams = {'stdin': slave} if tty_input else {'stdout': slave}
            # Each side is deliberately mixed, so no controlling terminal/editor
            # setup is needed and stdin remains open at the final read_line.
            options = dict(stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            options.update(streams)
            child = subprocess.Popen([str(copied), '--no-init', '--no-history', '-i', '-e', '42'],
                                     cwd=root, env=owner_env, start_new_session=True, **options)
            try:
                marker = root / ('mixed-ready-' + str(tty_input))
                commands = (',edit\n(page :PLAIN_PAGE)\n(do (local f (assert (io.open "' +
                            marker.name + '" :w))) (f:close) 42)\n').encode()
                if tty_input:
                    os.write(master, commands)
                else:
                    child.stdin.write(commands); child.stdin.flush()
                wait_file(child, marker)
                assert termios.tcgetattr(slave) == original_terminal
                assert not (root / 'UNEXPECTED_OWNER').exists()
                out, err = cancel_unread(child, 'mixed-tty-input-' + str(tty_input))
                assert err == b'External editor requires an interactive terminal; nothing submitted.\n', err
                if tty_input:
                    assert out == b'"PLAIN_PAGE"\n\n42\n', out
                else:
                    assert select.select([master], [], [], 5)[0]
                    assert os.read(master, 65536) == b'"PLAIN_PAGE"\r\n\r\n42\r\n'
                assert termios.tcgetattr(slave) == original_terminal
                record({'kind': 'mixed-tty-plain-controls', 'tty-input': tty_input,
                        'terminal-unchanged': True, 'editor-pager-not-launched': True})
            finally:
                cleanup(child)
                os.close(slave)
                os.close(master)

        # Scope must already be protected when startup presents a large value,
        # before Rustyline input installs its own temporary signal handler.
        (root / 'startup.fnl').write_text('(page (string.rep "S" 1000000) {:length false})')
        for inspect in (False, True):
            args = ['--no-history', '--init', str(root / 'startup.fnl')]
            if inspect:
                args += ['-i', '-e', '42']
            shell = Shell(*args, executable=copied, cwd=root, wait_exec=True)
            try:
                assert select.select([shell.fd], [], [], 10)[0]
                # Observe actual Page output after Session::advance returned.
                # Reading only a small prefix leaves almost 1MB blocked, before
                # the banner/readline handler can be reached.
                prefix = os.read(shell.fd, 1024)
                assert prefix.startswith(b'"S') and prefix[1:] == b'S' * (len(prefix) - 1), prefix
                shell.pending += prefix
                shell.transcript += prefix
                os.kill(shell.pid, signal.SIGINT)
                time.sleep(.1)
                pid, status = os.waitpid(shell.pid, os.WNOHANG)
                if pid:
                    shell.reaped = True
                assert pid == 0, ('startup frontend lost protection', status)
                shell.expect('fnl[1]> ', timeout=15)
                # close waits and asserts the actual observed exit status is 0.
                shell.close()
                record({'kind': 'protected-startup-output', 'inspect': inspect,
                        'status': 0, 'survived-idle-signal': True})
            finally:
                shell.cleanup()
    print('CLI signals passed: idle, unread command/config/task/plain/compiler/diagnostic pipes, healthy drains, early source signal, mixed TTY and protected startup scope')


if __name__ == '__main__':
    check()
