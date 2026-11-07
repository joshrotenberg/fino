"""Serial ordinary Rust verification functions, before project-task wiring."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile

from development_tasks_pty import ask
from process_pty import gone, wait_file
from terminal_pty import EXE, ROOT, Shell


def check():
    with tempfile.TemporaryDirectory(prefix='fino verify café ; ') as tmp:
        root=Path(tmp);dev,caller=root/'dev',root/'caller'
        shutil.copytree(ROOT/'dev',dev);caller.mkdir()
        source=dev/'fino_dev.fnl';script=dev/'verify.fnl'
        script.write_text('''(local d (require :fino_dev))
((. d (if (= (. arg 1) :wrapper) :run-verify-rust :verify-rust)) (. arg 2) (. arg 3))''')
        calls,mode,ready=root/'calls.jsonl',root/'mode',root/'ready.json'
        cargo=root/'cargo ; café'
        cargo.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
name=sys.argv[1]
with calls.open('a') as out:out.write(json.dumps({{'args':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
pathlib.Path('effect-'+name).touch()
print('OUT:'+name,flush=True);print('ERR:'+name,file=sys.stderr,flush=True)
state=mode.read_text()
if state=='fail:'+name:sys.exit(7)
if state=='signal:'+name:os.kill(os.getpid(),signal.SIGTERM)
if state=='hold:'+name:
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
''');cargo.chmod(0o755)
        env=dict(os.environ,TERM='xterm-256color')
        plan=[['fmt','--check'],['clippy','--offline','--locked','--all-targets','--','-D','warnings'],
              ['test','--offline','--locked'],['build','--offline','--locked','--all-targets']]
        summary='Verified 3 of 3 Rust workflow(s).\n'

        def reset(state='ok'):
            mode.write_text(state);calls.unlink(missing_ok=True);ready.unlink(missing_ok=True)
            for p in caller.glob('effect-*'):p.unlink()

        def records():
            return [json.loads(s) for s in calls.read_text().splitlines()] if calls.exists() else []

        def invoke(presentation='data',exe=cargo,cwd=caller,interactive=False,input=None):
            return subprocess.run([str(EXE),'--no-init','--no-history',*(['-i'] if interactive else []),
                                   str(script),presentation,str(exe),str(cwd)],cwd=caller,env=env,
                                  input=input,text=True,capture_output=True,timeout=15)

        for presentation in ['data','wrapper']:
            reset();result=invoke(presentation)
            assert result.returncode==0,result
            assert result.stdout==''.join('OUT:'+p[0]+'\n' for p in plan)+(summary if presentation=='wrapper' else ''),result
            assert result.stderr==''.join('ERR:'+p[0]+'\n' for p in plan),result
            assert records()==[{'args':p,'cwd':str(caller.resolve()),'stdin':''} for p in plan]
        for i,step in enumerate(plan):
            for state in ['fail:','signal:']:
                for presentation in ['data','wrapper']:
                    reset(state+step[0]);result=invoke(presentation)
                    assert result.returncode==(0 if presentation=='data' else 1),result
                    assert len(records())==i+1 and [r['args'] for r in records()]==plan[:i+1]
                    assert summary not in result.stdout and (caller/('effect-'+step[0])).exists()
                    if presentation=='wrapper':
                        name='check' if i<2 else step[0]
                        assert 'Rust verification stopped at '+name in result.stderr,result
                        assert ('exit 7' if state=='fail:' else 'signal 15') in result.stderr,result
        reset('fail:test')
        result=invoke(interactive=True,input='(values workspace.completed (# workspace.workspaces) (= workspace.failed (. workspace.workspaces 2)) workspace.failed.failed.result.code)\n,exit\n')
        assert result.returncode==0 and result.stdout.endswith('1\t2\ttrue\t7\n'),result
        reset();result=invoke(exe=root/'absent',interactive=True,
                            input='(values workspace.completed (# workspace.workspaces) (= workspace.failed-name :check) (= workspace.failed.failed.failure.kind :spawn))\n,exit\n')
        assert result.returncode==0 and result.stdout=='0\t1\ttrue\ttrue\n' and not result.stderr,result
        reset();result=invoke(exe='')
        assert result.returncode==1 and 'CARGO must be' in result.stderr and records()==[],result

        for embedded in [False,True]:
            reset()
            shell=(Shell(str(script),'data',str(cargo),str(caller),executable=ROOT/'target/debug/examples/embed',
                         repl_flags=False,cwd=caller,env=env) if embedded else
                   Shell('--no-history','--color','never','-i',str(script),'data',str(cargo),str(caller),cwd=caller,env=env))
            try:
                shell.expect('fnl[1]> ')
                ask(shell,'(values workspace.comp\t script-results.n (= workspace (. script-results 1)))','\r\n3\t1\ttrue\r\n')
                ask(shell,'(h workspace.describe)','without I/O or rerunning workflows')
                ask(shell,'(local d (require :fino_dev))','\r\nnil\r\n')
                ask(shell,'(s d.verify-rust)','(fn verify-rust [cargo root ...]')
                ask(shell,'(i (. workspace.workspaces 2 :steps 1 :result))','Keys: code, stdin-bytes')
                ask(shell,'(set (. workspace.workspaces 1 :completed) 9)','\r\nnil\r\n')
                ask(shell,'((. workspace.workspaces 1 :describe))','Checked 9 of 2 step(s).')
                assert len(records())==4;shell.close()
            finally:shell.cleanup()

        reset('hold:test')
        child=subprocess.Popen([str(EXE),str(script),'wrapper',str(cargo),str(caller)],cwd=caller,env=env,
                               stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        ids=None
        try:
            ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=5)
            assert child.returncode==130 and b'evaluation interrupted' in err and b'Verified' not in out,(out,err)
            assert len(records())==3 and (caller/'effect-fmt').exists();gone(ids['root'])
        finally:
            if child.poll() is None:
                if ids:
                    try:os.killpg(ids['pgid'],signal.SIGKILL)
                    except ProcessLookupError:pass
                child.kill();child.wait()

        reset('hold:test')
        shell=Shell('--no-history','--color','never','--project',str(dev),cwd=caller,env=env)
        ids=None
        try:
            shell.expect('fnl[1]> ');ask(shell,'(local d (require :fino_dev))','\r\nnil\r\n')
            expression='(d.verify-rust '+json.dumps(str(cargo),ensure_ascii=False)+' '+json.dumps(str(caller),ensure_ascii=False)+')'
            shell.send('\x1b[200~'+expression+'\x1b[201~\r');ids=wait_file(ready,shell)
            shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            gone(ids['root']);ids=None
            assert len(records())==3 and (caller/'effect-clippy').exists()
            reset();ask(shell,'(do (local a '+expression+') a.completed)','\r\n3\r\n')
            assert len(records())==4;shell.close()
        finally:
            if ids and not shell.reaped:
                try:os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError:pass
            shell.cleanup()

        for path in [source,script]:
            result=subprocess.run([str(EXE),'--compile','-o',str(path.with_suffix('.lua')),str(path)],capture_output=True,text=True,timeout=15)
            assert result.returncode==0 and not result.stdout and not result.stderr,result
            path.unlink()  # Temporary copied fixtures only, never the actual checkout.
        relocated=root/'relocated';dev.rename(relocated);dev=relocated;script=dev/'verify.lua'
        reset();result=invoke('wrapper')
        assert result.returncode==0 and result.stdout.endswith(summary) and len(records())==4,result
        for project in [dev,dev/'fennel']:
            reset()
            result=subprocess.run([str(EXE),'--project',str(project),'--task','verify-rust',str(cargo),str(caller)],
                                  cwd=caller,env=env,text=True,capture_output=True,timeout=15)
            assert result.returncode==0 and result.stdout.endswith(summary) and len(records())==4,result
        lua=shutil.which('lua');assert lua
        result=subprocess.run([lua,'-',str(dev/'fino_dev.lua')],cwd=caller,
                              input="""package.path='/missing/?.lua';package.cpath='/missing/?.so'
local d=assert(loadfile(arg[1]))();assert(type(d['verify-rust'])=='function')
local ok,e=pcall(d['verify-rust'],'cargo','root')
assert(not ok and e:find('fino.process',1,true));print('HOST_PROCESS_REQUIRED')
""",text=True,capture_output=True,timeout=15)
        assert result.returncode==0 and result.stdout=='HOST_PROCESS_REQUIRED\n' and not result.stderr,result
    print('Serial verify functions passed: exact order/cwd/EOF, all failure cutoffs, live original data, native interruption/recovery, public host and compiled explicit process dependency')


if __name__=='__main__':check()
