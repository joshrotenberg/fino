"""Inherited byte output before exit, mixed capture, blocked I/O and real REPLs."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import tempfile
import time

from process_pty import ask, gone, wait_file
from terminal_pty import EXE, ROOT, Shell


def lua_argv(argv):
    return '{' + ','.join(json.dumps(str(a), ensure_ascii=False) for a in argv) + '}'


def receive(pipe, expected):
    received = b''
    end = time.monotonic() + 5
    while len(received) < len(expected):
        assert select.select([pipe], [], [], max(0, end - time.monotonic()))[0], received
        chunk = os.read(pipe.fileno(), len(expected) - len(received))
        assert chunk, received
        received += chunk
    assert received == expected, received


def stop(child):
    if child.poll() is None:
        child.kill()
        child.communicate()
    for stream in [child.stdout, child.stderr]:
        if stream:
            stream.close()


def check():
    with tempfile.TemporaryDirectory(prefix='fino inherited café ') as tmp:
        root = Path(tmp)
        worker = root / 'worker.py'
        worker.write_text('''import json, os, pathlib, subprocess, sys, time
mode = sys.argv[1]
if mode == 'desc':
    pathlib.Path(sys.argv[2]).write_text('ready')
    time.sleep(60)
elif mode == 'blocked':
    marker = pathlib.Path(sys.argv[2])
    ready = marker.with_suffix('.desc')
    desc = subprocess.Popen([sys.executable, __file__, 'desc', str(ready)])
    while not ready.exists(): time.sleep(.001)
    os.write(1, b'STARTED')
    marker.write_text(json.dumps({'root':os.getpid(), 'desc':desc.pid, 'pgid':os.getpgrp()}))
    while True: os.write(1, b'x' * 1048576)
elif mode == 'large':
    for _ in range(129):
        os.write(1, b'x' * 8192)
        os.write(2, b'y' * 8192)
elif mode == 'broken':
    try: os.write(1, b'closed')
    except BrokenPipeError: sys.exit(23)
elif mode == 'repl':
    assert sys.stdin.buffer.read() == b''
    print('LIVE_CHILD', flush=True)
    while not pathlib.Path(sys.argv[2]).exists(): time.sleep(.001)
else:
    assert sys.stdin.buffer.read() == b'a\\x00b'
    os.write(1, b'OUT\\x00\\xff')
    os.write(2, b'ERR\\x00\\xfe')
    while not pathlib.Path(sys.argv[2]).exists(): time.sleep(.001)
    sys.exit(7)
''')
        for out_mode, err_mode in [('inherit', 'inherit'), ('inherit', 'capture'),
                                   ('capture', 'inherit')]:
            gate = root / f'{out_mode}-{err_mode}.gate'
            source = root / 'gated.lua'
            out_expected = 'nil' if out_mode == 'inherit' else '"OUT\\0\\255"'
            err_expected = 'nil' if err_mode == 'inherit' else '"ERR\\0\\254"'
            source.write_text('local r,e=require("fino.process").run(' +
                              lua_argv([sys.executable, worker, 'gated', gate]) +
                              f',{{stdout="{out_mode}",stderr="{err_mode}",input="a\\0b"}});'
                              'assert(r and not e and not r.success and r.code==7);'
                              f'assert(r.stdout=={out_expected} and r.stderr=={err_expected});'
                              'assert(r["stdin-complete"] and r["stdin-bytes"]==3); print("DONE")')
            child = subprocess.Popen([str(EXE), str(source)], cwd=root,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            try:
                if out_mode == 'inherit':
                    receive(child.stdout, b'OUT\0\xff')
                if err_mode == 'inherit':
                    receive(child.stderr, b'ERR\0\xfe')
                assert child.poll() is None and not gate.exists()
                gate.touch()
                out, err = child.communicate(timeout=5)
                assert child.returncode == 0 and out == b'DONE\n' and not err, (out, err)
            finally:
                gate.touch()
                stop(child)

        # More than the default capture budget, with no capture or replay.
        source = root / 'large.lua'
        source.write_text('local r=assert(require("fino.process").run(' +
                          lua_argv([sys.executable, worker, 'large']) +
                          ',{stdout="inherit",stderr="inherit",["max-output"]=1}));'
                          'assert(r.success and r.stdout==nil and r.stderr==nil)')
        result = subprocess.run([str(EXE), str(source)], capture_output=True, timeout=10)
        assert result.returncode == 0, result.stderr
        assert result.stdout == b'x' * (129 * 8192)
        assert result.stderr == b'y' * (129 * 8192)

        # Inherited write errors belong to the child, not the host pump.
        source.write_text('local r,e=require("fino.process").run(' +
                          lua_argv([sys.executable, worker, 'broken']) +
                          ',{stdout="inherit"}); assert(r and not e and r.code==23 and r.stdout==nil)')
        reader, writer = os.pipe()
        os.close(reader)
        try:
            child = subprocess.Popen([str(EXE), str(source)], stdout=writer, stderr=subprocess.PIPE)
        finally:
            os.close(writer)
        try:
            _, err = child.communicate(timeout=5)
            assert child.returncode == 0 and not err, (child.returncode, err)
        finally:
            stop(child)

        # Inherited output fills an unread pipe while supplied input also blocks.
        marker = root / 'blocked.json'
        source.write_text('return require("fino.process").run(' +
                          lua_argv([sys.executable, worker, 'blocked', marker]) +
                          ',{stdout="inherit",stderr="inherit",input=string.rep("i",1048576)})')
        child = subprocess.Popen([str(EXE), str(source)], stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        ids = None
        try:
            ids = wait_file(marker)
            assert ids['pgid'] == ids['root'] != os.getpgrp()
            assert select.select([child.stdout], [], [], 5)[0]
            child.send_signal(signal.SIGINT)
            assert child.wait(timeout=5) == 130
            out, err = child.communicate(timeout=5)
            assert out.startswith(b'STARTED') and b'evaluation interrupted' in err
            gone(ids['root'])
            gone(ids['desc'])
        finally:
            if child.poll() is None and ids:
                try:
                    os.killpg(ids['pgid'], signal.SIGKILL)
                except ProcessLookupError:
                    pass
            stop(child)

        # Live output in the public embedding host; metadata stays inert and
        # prompt ownership returns only after the gated child has exited.
        gate = root / 'repl.gate'
        cancel_gate = root / 'cancel.gate'
        source.write_text('return require("fino.process").run(' +
                          lua_argv([sys.executable, worker, 'repl', gate]) +
                          ',{stdout="inherit",stderr="inherit"})')
        shell = Shell('--no-history', '--color', 'never', executable=ROOT / 'target/debug/examples/live')
        try:
            shell.expect('fnl[1]> ')
            ask(shell, '(local p (require :fino.process))', 'fnl[2]> ')
            ask(shell, '(h p.r\t)', 'stdout/stderr (capture default, or inherit)')
            command = '(local (r e) (repl.load_file ' + json.dumps(str(source), ensure_ascii=False) + '))'
            shell.send('\x1b[200~' + command + '\x1b[201~\r')
            shell.expect('LIVE_CHILD\r\n')
            shell.expect('[heartbeat]')
            gate.touch()
            shell.expect('fnl[4]> ')
            ask(shell, '(values r.success r.stdout r.stderr e)', '\r\ntrue\tnil\tnil\tnil\r\n')
            ask(shell, '(i r)', 'stdin-complete')
            cancel_source = root / 'cancel.lua'
            cancel_source.write_text('return require("fino.process").run(' +
                                     lua_argv([sys.executable, worker, 'repl', cancel_gate]) +
                                     ',{stdout="inherit",stderr="inherit"})')
            shell.send('(repl.load_file ' + json.dumps(str(cancel_source), ensure_ascii=False) + ')\r')
            shell.expect('LIVE_CHILD\r\n')
            shell.send('\x03')
            shell.expect('Evaluation interrupted.')
            shell.expect('fnl[6]> ')
            ask(shell, '(= r.stdout nil)', '\r\ntrue\r\n')
            shell.close()
        finally:
            gate.touch()
            cancel_gate.touch()
            shell.cleanup()

        # Script-to-REPL retains the exact result and nil second return.
        shell = Shell('--no-history', '--color', 'never', '-i', str(source))
        try:
            shell.expect('LIVE_CHILD\r\n')
            shell.expect('fnl[1]> ')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            ask(shell, '(values script-results.n workspace.stdout workspace.stderr)', '\r\n2\tnil\tnil\r\n')
            shell.close()
        finally:
            shell.cleanup()
    print('Process output checks passed: incremental binary output, mixed capture, inherited budgets/status, blocked-I/O cancellation/group cleanup, embedding REPL and retained results')


if __name__ == '__main__':
    check()
