"""Both verify-rust task forms and a real external Cargo workflow."""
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
    with tempfile.TemporaryDirectory(prefix='fino verify tasks café ; ') as tmp:
        root=Path(tmp);checkout,caller=root/'checkout',root/'caller'
        shutil.copytree(ROOT/'dev',checkout/'dev');caller.mkdir()
        static=checkout/'dev';fennel=static/'fennel'
        alias=caller/'renamed.fnl';alias.symlink_to(fennel/'fino.fnl')
        calls,mode,ready=root/'calls.jsonl',root/'mode',root/'ready.json'
        cargo=root/'cargo ; café'
        cargo.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
with calls.open('a') as f:f.write(json.dumps({{'args':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
pathlib.Path('effect-'+sys.argv[1]).touch()
print('OUT:'+sys.argv[1],flush=True);print('ERR:'+sys.argv[1],file=sys.stderr,flush=True)
if mode.read_text()=='fail' and sys.argv[1]=='test':sys.exit(7)
if mode.read_text()=='hold' and sys.argv[1]=='test':
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
''');cargo.chmod(0o755)
        env=dict(os.environ,TERM='xterm-256color')
        summary='Verified 3 of 3 Rust workflow(s).\n'
        plan=[['fmt','--check'],['clippy','--offline','--locked','--all-targets','--','-D','warnings'],
              ['test','--offline','--locked'],['build','--offline','--locked','--all-targets']]

        def reset(state='ok'):
            mode.write_text(state);calls.unlink(missing_ok=True);ready.unlink(missing_ok=True)

        def records():
            return [json.loads(s) for s in calls.read_text().splitlines()] if calls.exists() else []

        def invoke(project,*args,input=None,environment=env,timeout=20):
            return subprocess.run([str(EXE),'--no-history','--project',str(project),*map(str,args)],
                                  cwd=caller,env=environment,input=input,text=True,capture_output=True,timeout=timeout)

        module=static/'fino_dev.fnl';original=module.read_bytes()
        module.write_text('(error :OPTIONAL_MODULE_MUST_NOT_LOAD)')
        (caller/'.repl.fnl').write_text('(error :STARTUP_MUST_NOT_RUN)')
        reset()
        for project in [static,fennel,alias]:
            for query in [('--tasks',),('--task-help','verify-rust')]:
                result=invoke(project,*query,environment=dict(env,PATH=''))
                assert result.returncode==0 and not result.stderr and 'verify-rust' in result.stdout,result
                assert ('not the full' in result.stdout) and records()==[],result
        module.write_bytes(original)

        for project in [static,alias]:
            for invalid in ([[],[cargo],[cargo,caller,'extra']] if project==static else [[cargo,caller,'extra']]):
                reset();result=invoke(project,'--task','verify-rust',*invalid)
                assert result.returncode==1 and not result.stdout and records()==[],result
            reset('fail');result=invoke(project,'-i','--task','verify-rust',cargo,caller)
            assert result.returncode==1 and 'Rust verification stopped at test (1 of 3' in result.stderr,result
            assert 'exit 7' in result.stderr and summary not in result.stdout and 'fnl[' not in result.stdout,result
            assert [r['args'] for r in records()]==plan[:3] and (caller/'effect-clippy').exists()

        for project,embedded in [(static,False),(alias,False),(alias,True)]:
            reset()
            shell=(Shell(str(project),'verify-rust',str(cargo),str(caller),
                         executable=ROOT/'target/debug/examples/embed_project',repl_flags=False,cwd=caller,env=env)
                   if embedded else Shell('--no-history','--color','never','--project',str(project),'-i',
                                          '--task','verify-rust',str(cargo),str(caller),cwd=caller,env=env))
            try:
                shell.expect(summary.rstrip());shell.expect('fnl[1]> ')
                ask(shell,'(values workspace.comp\t script-results.n (= workspace (. script-results 1)))','\r\n3\t1\ttrue\r\n')
                ask(shell,'(h workspace.describe)','without I/O or rerunning workflows')
                ask(shell,'(local d (require :fino_dev))','\r\nnil\r\n')
                ask(shell,'(s d.verify-rust)','(fn verify-rust [cargo root ...]')
                ask(shell,'(i (. workspace.workspaces 3 :steps 1 :result))','Keys: code, stdin-bytes')
                ask(shell,'(set (. workspace.workspaces 1 :completed) 9)','\r\nnil\r\n')
                ask(shell,'((. workspace.workspaces 1 :describe))','Checked 9 of 2 step(s).')
                shell.close()
                assert shell.transcript.count(summary.rstrip().encode())==1
                assert records()==[{'args':p,'cwd':str(caller.resolve()),'stdin':''} for p in plan]
            finally:shell.cleanup()

        for project in [static,alias]:
            reset('hold')
            child=subprocess.Popen([str(EXE),'--project',str(project),'-i','--task','verify-rust',str(cargo),str(caller)],
                                   cwd=caller,env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            ids=None
            try:
                ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=5)
                assert child.returncode==130 and b'evaluation interrupted' in err and b'Verified' not in out,(out,err)
                assert [r['args'] for r in records()]==plan[:3];gone(ids['root'])
            finally:
                if child.poll() is None:
                    if ids:
                        try:os.killpg(ids['pgid'],signal.SIGKILL)
                        except ProcessLookupError:pass
                    child.kill();child.wait()

        # Real Cargo only targets a dependency-free temporary crate, never Fino.
        real=shutil.which('cargo');assert real
        crate=root/'external Cargo project';(crate/'src').mkdir(parents=True)
        (crate/'Cargo.toml').write_text('[package]\nname="fino-verify-fixture"\nversion="0.1.0"\nedition="2024"\n[workspace]\n')
        library=crate/'src/lib.rs'
        library.write_text('pub fn answer() -> u8 {42}\n#[test] fn actually_runs() {std::fs::write("test-body", "ran").unwrap();assert_eq!(answer(), 41);}\n')
        real_env=dict(env,CARGO_TARGET_DIR=str(crate/'target'))
        for args in [['generate-lockfile','--offline'],['fmt']]:
            result=subprocess.run([real,*args],cwd=crate,env=real_env,text=True,capture_output=True,timeout=20)
            assert result.returncode==0,result
        proxy=root/'real cargo ; literal'
        proxy.write_text('#!'+sys.executable+'\n'+f'''
import json,os,sys
with open({str(calls)!r},'a') as f:f.write(json.dumps({{'args':sys.argv[1:],'cwd':os.getcwd()}})+'\\n')
os.execv({real!r},[{real!r},*sys.argv[1:]])
''');proxy.chmod(0o755)
        reset();result=invoke(alias,'-i','--task','verify-rust',proxy,crate,environment=real_env,timeout=60)
        assert result.returncode==1 and 'actually_runs ... FAILED' in result.stdout,result
        assert 'Rust verification stopped at test (1 of 3' in result.stderr and 'exit 101' in result.stderr,result
        assert summary not in result.stdout and [r['args'] for r in records()]==plan[:3],result
        assert (crate/'test-body').read_text()=='ran'

        # Inspect the actual earlier and failed workspaces through the data API.
        (crate/'test-body').unlink();reset()
        result=invoke(static,'--no-init','-i','-e','(local d (require :fino_dev)) (d.verify-rust (. arg 1) (. arg 2))',proxy,crate,
                      input='(values workspace.completed (# workspace.workspaces) (= workspace.failed (. workspace.workspaces 2)) workspace.failed.failed.result.code (. workspace.workspaces 1 :completed))\n,exit\n',
                      environment=real_env,timeout=60)
        assert result.returncode==0 and result.stdout.endswith('1\t2\ttrue\t101\t2\n'),result
        assert [r['args'] for r in records()]==plan[:3] and (crate/'test-body').read_text()=='ran'
        before=library.read_text();after=before.replace('answer(), 41','answer(), 42');assert before!=after
        library.write_text(after)
        for project,embedded in [(static,False),(alias,True)]:
            reset();(crate/'test-body').unlink(missing_ok=True)
            if embedded:
                result=subprocess.run([str(ROOT/'target/debug/examples/embed_project'),str(project),'verify-rust',str(proxy),str(crate)],
                                      cwd=caller,env=real_env,text=True,capture_output=True,timeout=60,
                                      input='(values workspace.completed script-results.n (= workspace (. script-results 1)))\n,exit\n')
                assert result.stdout.endswith(summary+'3\t1\ttrue\n'),result
            else:
                result=invoke(project,'--task','verify-rust',proxy,crate,environment=real_env,timeout=60)
                assert result.stdout.endswith(summary),result
            assert result.returncode==0 and 'actually_runs ... ok' in result.stdout,result
            assert result.stdout.count(summary)==1 and [r['args'] for r in records()]==plan,result
            assert (crate/'test-body').read_text()=='ran'
    print('Verify Rust tasks passed: inert static/default metadata, native status/cancellation, original live CLI/host aggregates and real Cargo failure-101/skip-build then full success')


if __name__=='__main__':check()
