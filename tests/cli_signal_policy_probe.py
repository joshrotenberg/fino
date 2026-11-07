"""Pinned exit primitive and preserved current interactive signal ownership.

This qualifies a mechanism and existing controls. Production CLI idle/drain
policy is implemented in the later AR2-B2 slice.
"""
import hashlib
import json
import os
from pathlib import Path
import select
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import tomllib

from editor_pty import FIXTURE as EDITOR, reaped as editor_reaped
from paging_pty import FIXTURE as PAGER, reaped as pager_reaped
from reporting_pty import ask
from terminal_pty import EXE, ROOT, Shell


def check():
    assert EXE.is_file(), 'build Fino with cargo build --offline --locked --all-targets first'
    rustc = shutil.which('rustc')
    assert rustc, 'rustc from the project toolchain is required'
    version = next(p['version'] for p in tomllib.loads((ROOT/'Cargo.lock').read_text())['package']
                   if p['name']=='signal-hook')
    dependencies=ROOT/'target/debug/deps'
    # Cargo identifies the current compiler/profile artifact, even with several cached rlibs.
    compiled=subprocess.run(['cargo','build','--offline','--locked','--lib','--message-format=json'],
                            cwd=ROOT,capture_output=True,text=True,timeout=60)
    assert compiled.returncode==0,compiled.stderr
    libraries={name:[] for name in ('signal_hook','libc')}
    for line in compiled.stdout.splitlines():
        event=json.loads(line)
        if event.get('reason')=='compiler-artifact' and event['target']['name'] in libraries:
            name=event['target']['name']
            if name=='signal_hook':
                assert 'signal-hook-'+version in event['target']['src_path']
            libraries[name].extend(Path(path) for path in event['filenames'] if path.endswith('.rlib'))
    assert len(libraries['signal_hook'])==1 and libraries['libc'], 'Cargo must identify the pinned probe dependencies'
    # libc is used only for independent C calls. Its Rust types never cross signal_hook.
    # Feature variants share that C ABI; select an artifact from this Cargo build.
    libraries['libc']=sorted(set(libraries['libc']))
    observations=[]
    evidence=os.environ.get('FINO_CLI_SIGNAL_POLICY_EVIDENCE')

    def record(value):
        observations.append(value)
        if evidence:
            Path(evidence).write_text(json.dumps(observations,indent=2)+'\n')

    with tempfile.TemporaryDirectory(prefix='fino signal policy café ') as tmp:
        root=Path(tmp)
        probe=root/'signal-exit-probe'
        built=subprocess.run([rustc,'--edition=2024','-D','warnings',
            '-L','dependency='+str(dependencies),'--extern','signal_hook='+str(libraries['signal_hook'][0]),
            '--extern','libc='+str(libraries['libc'][0]),
            str(ROOT/'tests/fixtures/cli_signal_exit_probe.rs'),'-o',str(probe)],
            cwd=ROOT,capture_output=True,text=True,timeout=30)
        record({'kind':'build','status':built.returncode,'stdout':built.stdout,'stderr':built.stderr,
                'signal-hook-version':version,'rlib':str(libraries['signal_hook'][0]),
                'fino-sha256':hashlib.sha256(EXE.read_bytes()).hexdigest()})
        assert built.returncode==0 and not built.stdout and not built.stderr,built
        for mode in ('idle','stdout','stderr','buffered','unregistered'):
            ready=root/('ready-'+mode)
            child=subprocess.Popen([str(probe),mode,str(ready)],stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            try:
                # The marker follows handler installation and writer-lock acquisition.
                deadline=time.monotonic()+5
                while not ready.exists():
                    assert child.poll() is None, child.communicate()
                    assert time.monotonic()<deadline, 'probe readiness timed out'
                    time.sleep(.01)
                stream=child.stdout if mode=='stdout' else child.stderr
                if mode in ('stdout','stderr'):
                    assert select.select([stream],[],[],5)[0], 'writer did not enter its output'
                assert child.poll() is None
                child.send_signal(signal.SIGINT)
                if mode=='unregistered':
                    assert ready.read_bytes()==b'handler-retained'
                    out,err=child.communicate(input=b'finish\n',timeout=2)
                    assert child.returncode==0 and not out and not err
                    record({'kind':mode,'retained-nondefault-disposition':True,'status':child.returncode})
                    continue
                # Wait BEFORE draining any bytes: exit must bypass the held stdio lock.
                status=child.wait(timeout=5)
                out,err=child.communicate(timeout=2)
                assert status==130,(mode,status,out,err)
                partial=out if mode=='stdout' else err
                if mode in ('stdout','stderr'):
                    assert 0<len(partial)<6_000_000 and set(partial)=={ord('x')}
                else:
                    assert not out and not err
                record({'kind':mode,'status':status,'stdout-bytes':len(out),'stderr-bytes':len(err),
                        'wait-before-reader':True})
            finally:
                if child.poll() is None:
                    child.kill();child.wait()
                for stream in (child.stdin,child.stdout,child.stderr):
                    stream.close()
        env=dict(os.environ,TERM='xterm-256color',LC_ALL='C')
        editor=root/'editor.py';editor.write_text(EDITOR)
        pager=root/'pager.py';pager.write_text(PAGER)
        (root/'settings.json').write_text(json.dumps({'source':'(+ kept 1)\n','wait':True}))
        env.update(VISUAL=shlex.join([sys.executable,str(editor),str(root)]),TMPDIR=str(root),
                   PAGER=shlex.join([sys.executable,str(pager),'read',str(root)]))
        shell=Shell('--no-history','--color','never',cwd=root,env=env)
        try:
            shell.expect('fnl[1]> ')
            ask(shell,'(local kept 21)','nil\r\n')
            shell.send('(+ kept');shell.send('\x03')
            shell.expect('Input cleared.');shell.expect(']> ')
            os.kill(shell.pid,signal.SIGINT)
            shell.expect('Input cleared.');shell.expect(']> ')
            shell.send('(do (print :POLICY_ACTIVE) (while true))\r')
            shell.expect('POLICY_ACTIVE\r\n');shell.send('\x03')
            shell.expect('Evaluation interrupted.');shell.expect(']> ')
            ask(shell,'(* kept 2)','42\r\n')
            for command,marker,filename,reaped in [(',edit','EDITOR_WAIT','invocation.json',editor_reaped),
                                                    ('(page (h))','PAGER_READY','child.json',pager_reaped)]:
                shell.send(command+'\r');shell.expect(marker)
                child=json.loads((root/filename).read_text())['pid']
                assert os.getpgid(child)==os.getpgid(shell.pid)==shell.pid
                shell.send('\x03');shell.expect(']> ')
                reaped(root)
                ask(shell,'(* kept 2)','42\r\n')
                record({'kind':command,'parent-survived':True,'same-process-group':True,'child-reaped':True})
            shell.close()
        finally:
            if not shell.reaped:
                try:
                    os.killpg(shell.pid,signal.SIGKILL)
                except ProcessLookupError:
                    pass
            shell.cleanup()
        record({'kind':'interactive-control','transcript':shell.transcript.decode(errors='replace')})
    print('CLI signal policy probe passed: pinned signal-safe exit130 while idle/stdout-locked/stderr-locked; buffered-byte discard and unregister disposition control; current raw input, active evaluation and owned editor/pager cancellation preserved')


if __name__=='__main__':
    check()
