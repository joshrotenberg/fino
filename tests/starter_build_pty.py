"""Ordinary starter builds with real compiler, fixed notices and live native results."""
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile

from process_pty import gone, wait_file
from reporting_pty import ask, success
from terminal_pty import EXE, ROOT, Shell

COMPILES=[['--compile','--output','target/textstats/main.lua','--','src/main.fnl'],
          ['--compile','--output','target/textstats/textstats.lua','--','src/textstats.fnl'],
          ['--compile','--output','target/textstats/report/summary.lua','--','src/report/summary.fnl']]


def check(*, task=False):
    records=[];evidence=os.environ.get('FINO_STARTER_BUILD_TASK_EVIDENCE' if task else 'FINO_STARTER_BUILD_EVIDENCE')
    with tempfile.TemporaryDirectory(prefix='fino starter build café ') as tmp:
        root=Path(tmp);caller=root/'caller';caller.mkdir()
        project=root/'project \\ literal ; ? café'
        stage=re.search(r'<!-- fino-starter:stage -->\s*```sh\n(.*?)\n```',
                        (ROOT/'examples/starter/README.md').read_text(),re.S).group(1)
        staged=subprocess.run(['/bin/sh','-c',stage],cwd=caller,capture_output=True,text=True,
            env=dict(os.environ,FINO_SOURCE=str(ROOT),FINO_STARTER_OUT=str(project)),timeout=20)
        assert staged.returncode==0 and staged.stdout.count(': OK')==18 and not staged.stderr,staged
        copied=root/'copied-fino';shutil.copy2(EXE,copied)
        calls,mode,ready=root/'calls.jsonl',root/'mode',root/'ready.json'
        tool=root/'literal ; fino'
        tool.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
with calls.open('a') as out:out.write(json.dumps({{'argv':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
pathlib.Path('compile-effect').touch()
state=mode.read_text();source=sys.argv[-1]
if state=='streams':print('CHILD_OUT',flush=True);print('CHILD_ERR',file=sys.stderr,flush=True)
if state=='fail:'+source:sys.exit(7)
if state=='signal:'+source:os.kill(os.getpid(),signal.SIGTERM)
if state=='hold:'+source:
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
''');tool.chmod(0o755)
        (project/'relative-tool').symlink_to(tool)
        env=dict(os.environ,TERM='xterm-256color')
        tools=root/'bin';tools.mkdir();(tools/'fino').symlink_to(tool);(tools/'--help').symlink_to(tool)
        env['PATH']=str(tools)+os.pathsep+env.get('PATH','')
        for key in list(env):
            if key.startswith(('LUA_INIT','LUA_PATH','LUA_CPATH')): del env[key]
        for key in ('LUA_PATH','LUA_CPATH','FENNEL_PATH','FENNEL_MACRO_PATH'):
            env[key]='/missing-starter-build/?.lua'
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')
        data=project/'tasks/build-data.fnl';data.write_text('(local p (require :project_tasks)) (p.build (. arg 1) (. arg 2))')
        presented=project/'tasks/build-run.fnl';presented.write_text('(local p (require :project_tasks)) (p.run-build (. arg 1) (. arg 2))')
        presentation=['--task','build'] if task else [str(presented)]

        def record(kind,result):
            records.append({'kind':kind,'status':result.returncode,'stdout':result.stdout,'stderr':result.stderr})
            if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
            return result

        def invoke(*args,cwd=caller,input=None,selected=project,environment=env):
            return record('invoke',subprocess.run([str(copied),'--no-init','--no-history','--project',str(selected),*map(str,args)],
                cwd=cwd,env=environment,input=input,capture_output=True,text=True,timeout=20))

        def run_build(*args,cwd=caller,input=None,interactive=False,selected=project):
            return invoke(*(['-i'] if interactive else []),*presentation,*args,cwd=cwd,input=input,selected=selected)

        def reset(state='ok',remove_output=False):
            mode.write_text(state);calls.unlink(missing_ok=True);ready.unlink(missing_ok=True)
            if remove_output: shutil.rmtree(project/'target',ignore_errors=True)

        def observed():
            return [json.loads(row) for row in calls.read_text().splitlines()] if calls.exists() else []

        def expected_calls(count=3):
            return [{'argv':a,'cwd':str(project.resolve()),'stdin':''} for a in COMPILES[:count]]

        reset()
        if task:
            config=project/'fino.fnl'
            alias=caller/'selected.fnl';alias.symlink_to(config)
            directory_alias=caller/'linked';directory_alias.symlink_to(project)
            hidden=[]
            try:
                for name in ('src','tests','tasks','lib','vendor'):
                    path=project/name;saved=root/('saved-'+name);path.rename(saved);hidden.append((path,saved))
                for selected in (project,alias,directory_alias):
                    for query in [('--tasks',),('--task-help','build')]:
                        result=invoke(*query,selected=selected,environment=dict(env,PATH=''))
                        assert result.returncode==0 and not result.stderr and 'build [FINO] [ROOT]' in result.stdout,result
                        assert 'child ROOT' in result.stdout and 'child PATH' in result.stdout and 'absolute FINO' in result.stdout,result
                        assert ('verify [FINO] [ROOT]' in result.stdout if query[0]=='--tasks' else result.stdout.startswith('build [FINO] [ROOT]\n')),result
                    for args in [('',),(tool,''),(tool,project,'extra')]:
                        result=run_build(*args,selected=selected)
                        assert result.returncode==1 and not result.stdout and 'module' not in result.stderr.lower(),result
                assert observed()==[]
                assert not (project/'target').exists()
            finally:
                for path,saved in hidden: saved.rename(path)
            for selected,args in [(project,()),(alias,(tool,)),(directory_alias,()),
                                  (Path(os.path.relpath(project,caller)),(tool,))]:
                reset();success(run_build(*args,selected=selected),'Built 9 of 9 operation(s).\n')
                assert observed()==expected_calls()
            nested=project/'nested';nested.mkdir()
            reset();nearest=record('nearest-task',subprocess.run([str(copied),'--task','build'],cwd=nested,env=env,
                capture_output=True,text=True,timeout=20))
            success(nearest,'Built 9 of 9 operation(s).\n');assert observed()==expected_calls()
            reset();success(run_build('--help'),'Built 9 of 9 operation(s).\n');assert observed()==expected_calls()
        for root_arg,cwd,fino in [(str(project),caller,tool),(os.path.relpath(project,caller),caller,tool),
                                  (os.path.relpath(project,caller)+'/',caller,tool),
                                  (str(project)+'/',caller,'./relative-tool'),('.',project,tool)]:
            reset();success(run_build(fino,root_arg,cwd=cwd),'Built 9 of 9 operation(s).\n')
            assert observed()==expected_calls(),observed()
        reset('streams');result=invoke(data,tool,project)
        assert result.returncode==0 and result.stdout=='CHILD_OUT\n'*3 and result.stderr=='CHILD_ERR\n'*3,result
        for index in range(3):
            for state,text in [('fail','exit 7'),('signal','signal 15')]:
                reset(state+':'+COMPILES[index][-1]);result=run_build(tool,project)
                assert result.returncode==1 and not result.stdout and text in result.stderr,result
                assert observed()==expected_calls(index+1)
        reset('fail:src/textstats.fnl')
        success(invoke('-i',data,tool,project,input='(values workspace.success workspace.completed (= workspace.failed (. workspace.steps 3)) workspace.failed.result.code)\n,exit\n'),
                'false\t2\ttrue\t7\n')
        reset();result=run_build(root/'absent-tool',project)
        assert result.returncode==1 and not result.stdout and 'spawn' in result.stderr and observed()==[],result
        # The actual copied compiler creates the declared three Lua files and five notices.
        reset(remove_output=True)
        tag='build-task' if task else 'build'
        documented=re.search(r'<!-- fino-starter:'+tag+r' -->\s*```sh\n(.*?)\n```',
                             (ROOT/'examples/starter/README.md').read_text(),re.S).group(1)
        success(record('readme-build',subprocess.run(['/bin/sh','-c',documented],cwd=caller,
            env=dict(env,FINO_BINARY=str(copied),FINO_STARTER_OUT=os.path.relpath(project,caller)),
            capture_output=True,text=True,timeout=20)),'Built 9 of 9 operation(s).\n')
        artifact=project/'target/textstats'
        outputs=['main.lua','textstats.lua','report/summary.lua']
        names=['NOTICE.md','FENNEL-LICENSE','ARGPARSE-LICENSE','LUNAJSON-LICENSE','TINYTOML-LICENSE']
        assert {str(p.relative_to(artifact)) for p in artifact.rglob('*') if p.is_file()}==set(outputs+['notices/'+n for n in names])
        for n in names:
            assert (artifact/'notices'/n).read_bytes()==(project/('NOTICE.md' if n=='NOTICE.md' else 'notices/'+n)).read_bytes()
        source=project/'src/textstats.fnl';original=source.read_bytes()
        try:
            reset(remove_output=True);source.write_text('(fn broken [)')
            result=run_build(copied,project)
            assert result.returncode==1 and 'src/textstats.fnl' in result.stderr,result
            assert (artifact/'main.lua').exists() and not (artifact/'textstats.lua').exists()
            assert not (artifact/'notices/NOTICE.md').exists()
        finally: source.write_bytes(original)
        missing=project/'notices/ARGPARSE-LICENSE';saved=missing.read_bytes()
        try:
            reset(remove_output=True);missing.unlink()
            result=run_build(copied,project)
            assert result.returncode==1 and 'ARGPARSE-LICENSE' in result.stderr,result
            assert all((artifact/n).exists() for n in outputs)
            assert (artifact/'notices/FENNEL-LICENSE').exists() and not (artifact/'notices/LUNAJSON-LICENSE').exists()
        finally: missing.write_bytes(saved)
        notice=project/'NOTICE.md';notice_bytes=notice.read_bytes()
        try:
            reset(remove_output=True);notice.unlink();notice.mkdir()
            result=run_build(copied,project)
            assert result.returncode==1 and 'NOTICE.md' in result.stderr,result
            assert all((artifact/n).exists() for n in outputs) and not (artifact/'notices/NOTICE.md').exists()
            success(invoke('-i',data,copied,project,input='(values workspace.completed (= workspace.failed (. workspace.steps 5)))\n,exit\n'),
                    '4\ttrue\n')
        finally: notice.rmdir();notice.write_bytes(notice_bytes)
        reset(remove_output=True);(artifact/'notices/NOTICE.md').mkdir(parents=True)
        result=run_build(copied,project)
        assert result.returncode==1 and 'NOTICE.md' in result.stderr,result
        assert all((artifact/n).exists() for n in outputs) and not (artifact/'notices/FENNEL-LICENSE').exists()
        reset(remove_output=True);(project/'target').mkdir();(project/'target/textstats').write_text('BLOCK')
        result=run_build(tool,project)
        assert result.returncode==1 and not result.stdout and observed()==[],result
        (project/'target/textstats').unlink()
        reset();success(run_build(tool,project,interactive=True,
            input='(values script-results.n (= workspace (. script-results 1)) workspace.completed)\n,exit\n'),
            'Built 9 of 9 operation(s).\n1\ttrue\t9\n')
        # A source-only fixture host imports the same ordinary workflow and preparation.
        host_source=root/'host-source';(host_source/'automation').mkdir(parents=True)
        shutil.copy2(project/'tasks/project_tasks.fnl',host_source/'project_tasks.fnl')
        shutil.copy2(project/'lib/automation/prepare.fnl',host_source/'automation/prepare.fnl')
        entry=host_source/'entry.fnl';entry.write_bytes(data.read_bytes())
        host=root/'public-host';shutil.copy2(ROOT/'target/debug/examples/embed',host)
        success(record('public-host',subprocess.run([str(host),str(entry),str(copied),str(project)],cwd=caller,env=env,
            input='(values script-results.n (= workspace (. script-results 1)) workspace.completed)\n,exit\n',
            capture_output=True,text=True,timeout=20)),'1\ttrue\t9\n')
        read_fd,write_fd=os.pipe();os.close(read_fd)
        try:
            result=subprocess.run([str(copied),'--project',str(project),*presentation,str(copied),str(project)],
                cwd=caller,env=env,stdout=write_fd,stderr=subprocess.PIPE,timeout=20)
        finally: os.close(write_fd)
        assert result.returncode==1 and b'Broken pipe' in result.stderr and all((artifact/n).exists() for n in outputs),result
        reset('hold:src/main.fnl')
        child=subprocess.Popen([str(copied),'--project',str(project),*presentation,str(tool),str(project)],
            cwd=caller,env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        ids=None
        try:
            ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=8)
            assert child.returncode==130 and b'evaluation interrupted' in err and not out,(out,err)
            assert observed()==expected_calls(1);gone(ids['root'])
        finally:
            if child.poll() is None: child.kill();child.wait()
            if ids:
                try: os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError: pass
        reset()
        shell=Shell('--no-history','--color','never','--project',str(project),'-i',*(presentation if task else [str(data)]),str(tool),str(project),
                    executable=copied,cwd=caller,env=env)
        ids=None
        expression='(let [p (require :project_tasks)] (p.build '+json.dumps(str(tool),ensure_ascii=False)+' '+json.dumps(str(project),ensure_ascii=False)+'))'
        try:
            if task: shell.expect('Built 9 of 9 operation(s).')
            shell.expect('fnl[1]> ')
            ask(shell,'(values workspace.completed (= workspace (. script-results 1)))','9\ttrue\r\n')
            ask(shell,'(set workspace.completed 2)','nil\r\n')
            shell.send('(workspace.descr\t)\r');shell.expect('Built 2 of 9 operation(s).');shell.expect(']> ')
            ask(shell,'(h workspace.describe)','current live build records')
            ask(shell,'(s workspace.describe)','(fn describe []')
            ask(shell,'(i workspace)','Keys:')
            reset('hold:src/main.fnl');shell.send('\x1b[200~'+expression+'\x1b[201~\r')
            ids=wait_file(ready,shell);shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            gone(ids['root']);ids=None;assert observed()==expected_calls(1)
            reset();ask(shell,expression,'completed');ask(shell,'workspace.completed','2\r\n')
            shell.close()
        finally:
            shell.cleanup()
            if ids:
                try: os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError: pass
        records.append({'signal_transcript':shell.transcript.decode(errors='replace')})
    if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
    print(('Task' if task else 'Ordinary')+' starter build passed: nine operations, real compiler/notices, literal argv/cwd/EOF, failure cutoffs/prior effects, public host/live ledger, output and SIGINT recovery')


if __name__=='__main__':
    check()
