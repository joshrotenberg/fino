"""Opt-in development defaults: real argv/cwd, lazy metadata and live host use."""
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
    with tempfile.TemporaryDirectory(prefix='fino defaults café ; % ? ') as tmp:
        root = Path(tmp)
        checkout, caller, tools = root/'checkout with \\ literal', root/'caller', root/'bin'
        shutil.copytree(ROOT/'dev', checkout/'dev')
        caller.mkdir(); tools.mkdir()
        project = checkout/'dev/fennel'
        config = project/'fino.fnl'
        alias = caller/'renamed.fnl'; alias.symlink_to(config)
        directory_alias = caller/'linked'; directory_alias.symlink_to(project)
        calls, mode, ready = root/'calls.jsonl', root/'mode', root/'ready.json'
        cargo = tools/'cargo'
        cargo.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
with calls.open('a') as out:out.write(json.dumps({{'args':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
pathlib.Path('default-effect').touch()
print('OUT:'+sys.argv[1],flush=True);print('ERR:'+sys.argv[1],file=sys.stderr,flush=True)
state=mode.read_text()
if state=='fail':sys.exit(7)
if state=='signal':os.kill(os.getpid(),signal.SIGTERM)
if state=='hold':
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
''')
        cargo.chmod(0o755)
        literal = tools/'cargo ; café'; literal.symlink_to(cargo)
        (tools/'--help').symlink_to(cargo)
        env = dict(os.environ, PATH=str(tools), TERM='xterm-256color')
        (caller/'.repl.fnl').write_text('(error :STARTUP_MUST_NOT_RUN)')
        (caller/'fino_dev.lua').write_text('error("WRONG_MODULE")')

        def reset(state='ok'):
            mode.write_text(state); calls.unlink(missing_ok=True); ready.unlink(missing_ok=True)

        def records():
            return [json.loads(s) for s in calls.read_text().splitlines()] if calls.exists() else []

        def invoke(*args, selected=project, environment=env, input=None):
            return subprocess.run([str(EXE),'--no-history','--project',str(selected),*map(str,args)],
                                  cwd=caller,env=environment,input=input,capture_output=True,text=True,timeout=15)

        module = checkout/'dev/fino_dev.fnl'; original = module.read_bytes()
        module.write_text('(error :OPTIONAL_MODULE_MUST_NOT_LOAD)')
        reset()
        for target in [project, alias, directory_alias]:
            for query in [('--tasks',),('--task-help','check'),('--task-help','test'),('--task-help','build'),('--task-help','verify-rust')]:
                result = invoke(*query,selected=target,environment=dict(env,PATH=''))
                assert result.returncode==0 and not result.stderr and '[CARGO] [ROOT]' in result.stdout,result
                assert records()==[]
            result=invoke('--task','test','a','b','c',selected=target)
            assert result.returncode==1 and 'expected [CARGO] [ROOT]' in result.stderr and not result.stdout,result
        module.write_bytes(original)

        plans = {'check':[['fmt','--check'],['clippy','--offline','--locked','--all-targets','--','-D','warnings']],
                 'test':[['test','--offline','--locked']], 'build':[['build','--offline','--locked','--all-targets']]}
        summaries = {'check':'Checked 2 of 2 step(s).\n','test':'Tested 1 of 1 step(s).\n','build':'Built 1 of 1 step(s).\n'}
        plans['verify-rust']=plans['check']+plans['test']+plans['build']
        summaries['verify-rust']='Verified 3 of 3 Rust workflow(s).\n'
        for name, plan in plans.items():
            for target, args, expected_cwd in [(project,[],checkout),(alias,[literal],checkout),
                                               (directory_alias,[literal,'.'],caller)]:
                reset();result=invoke('--task',name,*args,selected=target)
                assert result.returncode==0,result
                assert result.stdout==''.join('OUT:'+step[0]+'\n' for step in plan)+summaries[name],result
                assert result.stderr==''.join('ERR:'+step[0]+'\n' for step in plan),result
                assert records()==[{'args':step,'cwd':str(expected_cwd.resolve()),'stdin':''} for step in plan]
            for args in [[''],[literal,''],[literal,'.','extra']]:
                reset();result=invoke('--task',name,*args)
                assert result.returncode==1 and not result.stdout and records()==[],result
            for state, status in [('fail','exit 7'),('signal','signal 15')]:
                reset(state);result=invoke('-i','--task',name)
                assert result.returncode==1 and status in result.stderr and summaries[name] not in result.stdout,result
                assert len(records())==1 and (checkout/'default-effect').exists()

        reset(); result=invoke('--task','test','--help')
        assert result.returncode==0 and result.stdout.endswith(summaries['test']),result
        (checkout/'relative-tool').symlink_to(cargo)
        reset(); result=invoke('--task','build','./relative-tool')
        assert result.returncode==0 and records()[0]['cwd']==str(checkout.resolve()),result
        reset();result=invoke('--task','test',environment=dict(env,PATH=''))
        assert result.returncode==1 and 'spawn' in result.stderr and records()==[],result
        reset();result=invoke('--task','test',literal,root/'missing-root')
        assert result.returncode==1 and 'spawn' in result.stderr and records()==[],result

        for embedded in [False,True]:
            reset()
            shell = (Shell(str(alias),'test',executable=ROOT/'target/debug/examples/embed_project',
                           repl_flags=False,cwd=caller,env=env) if embedded else
                     Shell('--no-history','--color','never','--project',str(alias),'-i','--task','test',cwd=caller,env=env))
            try:
                shell.expect('Tested 1 of 1 step(s).');shell.expect('fnl[1]> ')
                ask(shell,'(values workspace.comp\t script-results.n (= workspace (. script-results 1)))','\r\n1\t1\ttrue\r\n')
                ask(shell,'(local d (require :fino_dev))','\r\nnil\r\n')
                ask(shell,'(h d.test)','retain the original live result')
                ask(shell,'(s d.test)','(fn test [cargo root ...]')
                ask(shell,'(i (. workspace.steps 1 :result))','Keys: code, stdin-bytes')
                ask(shell,'(set workspace.completed 0)','\r\nnil\r\n')
                ask(shell,'(workspace.describe)','Tested 0 of 1 step(s).')
                shell.close()
                assert len(records())==1
            finally:shell.cleanup()

        reset('hold')
        child=subprocess.Popen([str(EXE),'--project',str(alias),'--task','test'],cwd=caller,env=env,
                               stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        ids=None
        try:
            ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=5)
            assert child.returncode==130 and b'evaluation interrupted' in err and b'Tested' not in out,(out,err)
            gone(ids['root'])
        finally:
            if child.poll() is None:
                if ids:
                    try:os.killpg(ids['pgid'],signal.SIGKILL)
                    except ProcessLookupError:pass
                child.kill();child.wait()

    print('Development defaults passed: lazy help, default/override argv/cwd/EOF, symlink roots, statuses, live CLI/public-host metadata and SIGINT/reaping')


if __name__=='__main__':check()
