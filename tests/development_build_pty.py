"""Own-project build: literal process boundary, live results, Cargo and relocation."""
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
    with tempfile.TemporaryDirectory(prefix='fino build café ') as tmp:
        root=Path(tmp);project,caller=root/'dev project',root/'caller with spaces'
        shutil.copytree(ROOT/'dev',project);caller.mkdir()
        calls,mode,ready=root/'calls.jsonl',root/'mode',root/'ready.json'
        cargo=root/'cargo ; café'
        cargo.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
with calls.open('a') as out:out.write(json.dumps({{'args':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
pathlib.Path('build-effect').touch()
print('BUILD_OUT',flush=True);print('BUILD_ERR',file=sys.stderr,flush=True)
state=mode.read_text()
if state=='fail':sys.exit(7)
if state=='signal':os.kill(os.getpid(),signal.SIGTERM)
if state=='hold':
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
''');cargo.chmod(0o755)

        def reset(state='ok'):
            mode.write_text(state);calls.unlink(missing_ok=True);ready.unlink(missing_ok=True)
            (caller/'build-effect').unlink(missing_ok=True)

        def records():
            return [json.loads(row) for row in calls.read_text().splitlines()] if calls.exists() else []

        def invoke(*args,input=None,env=None,timeout=20):
            return subprocess.run([str(EXE),'--no-init','--no-history','--project',str(project),*map(str,args)],
                                  cwd=caller,input=input,env=env,capture_output=True,text=True,timeout=timeout)

        def success(result,stdout='BUILD_OUT\nBuilt 1 of 1 step(s).\n'):
            assert result.returncode==0 and result.stdout==stdout and result.stderr=='BUILD_ERR\n',result

        source=project/'fino_dev.fnl';original=source.read_bytes()
        source.write_text('(error :TASK_MODULE_MUST_NOT_LOAD)')
        for args,label in [(('--tasks',),'build CARGO ROOT'),(('--task-help','build'),'Function: fino_dev.run-build')]:
            result=invoke(*args);assert result.returncode==0 and label in result.stdout and not result.stderr,result
        source.write_bytes(original);reset()
        for args in [[],[cargo],[cargo,caller,'extra'],['',caller],[cargo,'']]:
            result=invoke('-i','--task','build',*args)
            assert result.returncode==1 and not result.stdout and 'fnl[' not in result.stdout,result
            assert records()==[]
        success(invoke('--task','build',cargo,caller))
        assert records()==[{'args':['build','--offline','--locked','--all-targets'],
                           'cwd':str(caller.resolve()),'stdin':''}],records()
        (caller/'relative-cargo').symlink_to(cargo);reset()
        success(invoke('--task','build','./relative-cargo','.'))
        (root/'fixture-cargo').symlink_to(cargo);reset()
        success(invoke('--task','build','fixture-cargo',caller,
                       env=dict(os.environ,PATH=str(root)+os.pathsep+os.environ['PATH'])))
        for state,message in [('fail','build (exit 7)'),('signal','build (signal 15)')]:
            reset(state);result=invoke('-i','--task','build',cargo,caller)
            assert result.returncode==1 and result.stdout=='BUILD_OUT\n' and message in result.stderr,result
            assert len(records())==1 and (caller/'build-effect').exists()
        probe=caller/'probe.lua'
        probe.write_text('''local d=require('fino_dev');local w=d.build(arg[1],arg[2])
assert(not w.success and w.total==1 and w.completed==0 and #w.steps==1)
assert(rawequal(w.failed,w.steps[1]) and w.failed.failure.kind=='spawn');return w
''')
        for exe,cwd in [(root/'absent-cargo',caller),(cargo,root/'absent-root')]:
            reset();result=invoke(probe,exe,cwd)
            assert result.returncode==0 and not result.stdout and not result.stderr and records()==[],result

        reset()
        shell=Shell('--no-history','--color','never','--project',str(project),'-i','--task','build',
                    str(cargo),str(caller),cwd=caller)
        try:
            shell.expect('Built 1 of 1 step(s).');shell.expect('fnl[1]> ')
            ask(shell,'(values workspace.comp\t script-results.n (= workspace (. script-results 1)))','\r\n1\t1\ttrue\r\n')
            ask(shell,'(local d (require :fino_dev))','\r\nnil\r\n')
            ask(shell,'(h d.build)','retain the original live result')
            ask(shell,'(s d.build)','(fn build [cargo root ...]')
            ask(shell,'(i (. workspace.steps 1 :result))','Keys: code, stdin-bytes')
            ask(shell,'(values (. workspace.steps 1 :result :stdout) (. workspace.steps 1 :result :stderr))','\r\nnil\tnil\r\n')
            ask(shell,'(set workspace.completed 0)','\r\nnil\r\n')
            ask(shell,'(workspace.describe)','Built 0 of 1 step(s).')
            assert len(records())==1;shell.close()
        finally:shell.cleanup()
        reset('fail')
        expression='(local d (require :fino_dev)) (d.build '+json.dumps(str(cargo),ensure_ascii=False)+' '+json.dumps(str(caller),ensure_ascii=False)+')'
        success(invoke('-i','-e',expression,input='(values workspace.success workspace.failed.result.code)\n,exit\n'),
                'BUILD_OUT\nfalse\t7\n')

        reset();embedding=project/'embed.fnl'
        embedding.write_text('(local d (require :fino_dev)) (d.build (. arg 1) (. arg 2))')
        result=subprocess.run([str(ROOT/'target/debug/examples/embed'),str(embedding),str(cargo),str(caller)],
                              cwd=caller,input='(values workspace.success script-results.n)\n,exit\n',
                              capture_output=True,text=True,timeout=20)
        success(result,'BUILD_OUT\ntrue\t1\n')

        reset('hold')
        child=subprocess.Popen([str(EXE),'--project',str(project),'-i','--task','build',str(cargo),str(caller)],
                               cwd=caller,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        ids=None
        try:
            ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=5)
            assert child.returncode==130 and b'evaluation interrupted' in err and b'fnl[' not in out,(out,err)
            assert len(records())==1;gone(ids['root'])
        finally:
            if child.poll() is None:
                if ids:
                    try:os.killpg(ids['pgid'],signal.SIGKILL)
                    except ProcessLookupError:pass
                child.kill();child.wait()

        reset('hold')
        shell=Shell('--no-history','--color','never','--project',str(project),cwd=caller)
        ids=None
        try:
            shell.expect('fnl[1]> ');ask(shell,'(local d (require :fino_dev))','\r\nnil\r\n')
            expression='(d.build '+json.dumps(str(cargo),ensure_ascii=False)+' '+json.dumps(str(caller),ensure_ascii=False)+')'
            shell.send('\x1b[200~'+expression+'\x1b[201~\r')
            ids=wait_file(ready,shell);shell.send('\x03')
            shell.expect('Evaluation interrupted.');shell.expect(']> ')
            gone(ids['root']);ids=None
            assert (caller/'build-effect').exists()
            reset();ask(shell,'(do (local w '+expression+') w.completed)','\r\n1\r\n')
            shell.close()
        finally:
            if ids and not shell.reaped:
                try:os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError:pass
            shell.cleanup()

        # Build all-targets really includes examples; no recursive Fino gate.
        real=shutil.which('cargo');assert real
        crate=root/'tiny Cargo project';(crate/'src').mkdir(parents=True);(crate/'examples').mkdir()
        (crate/'Cargo.toml').write_text('[package]\nname="fino-build-fixture"\nversion="0.1.0"\nedition="2024"\n[workspace]\n')
        (crate/'src/lib.rs').write_text('pub fn answer() -> u8 { 42 }\n')
        example=crate/'examples/proof.rs';example.write_text('compile_error!("BUILD_FIXTURE_FAILURE");\nfn main() {}\n')
        lock=subprocess.run([real,'generate-lockfile','--offline'],cwd=crate,capture_output=True,text=True,timeout=20)
        assert lock.returncode==0,lock
        env=dict(os.environ,CARGO_TARGET_DIR=str(crate/'target'))
        result=invoke('--task','build',real,crate,env=env,timeout=60)
        assert result.returncode==1 and not result.stdout and 'BUILD_FIXTURE_FAILURE' in result.stderr,result
        assert 'build (exit 101)' in result.stderr,result
        example.write_text('fn main() { assert_eq!(fino_build_fixture::answer(),42); }\n')
        result=invoke('--task','build',real,crate,env=env,timeout=60)
        assert result.returncode==0 and result.stdout=='Built 1 of 1 step(s).\n' and 'Finished' in result.stderr,result
        assert (crate/'target/debug/examples/proof').exists()
        # Compiled module still depends explicitly on the host process binding.
        result=invoke('--compile','-o',project/'fino_dev.lua',source)
        assert result.returncode==0 and not result.stdout and not result.stderr,result
        source.unlink();embedding.unlink();relocated=root/'relocated dev';project.rename(relocated);project=relocated
        reset();success(invoke('--task','build',cargo,caller))
        assert not list(project.glob('*.fnl'))
        lua=shutil.which('lua');assert lua
        result=subprocess.run([lua,'-',str(project/'fino_dev.lua')],cwd=caller,
                              input="""package.path='/no-host/?.lua';package.cpath='/no-native/?.so'
local d=assert(loadfile(arg[1]))()
assert(type(d.build)=='function' and package.loaded['fino.process']==nil)
local ok,e=pcall(d.build,'cargo','root')
assert(not ok and e:find('fino.process',1,true))
print('HOST_DEPENDENCY_REQUIRED')
""",capture_output=True,text=True,timeout=20)
        assert result.returncode==0 and result.stdout=='HOST_DEPENDENCY_REQUIRED\n' and not result.stderr,result
    print('Development build passed: literal argv/cwd/EOF, inert metadata, original live results, statuses, embedding/PTY, SIGINT/reaping, real all-targets Cargo and compiled host use')


if __name__=='__main__':check()
