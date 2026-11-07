"""Serial workflows retain mixed filesystem/current-VM scope and live results."""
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
from starter_project_pty import SOURCES
from starter_build_pty import COMPILES
from terminal_pty import EXE, ROOT, Shell


def check(*, task=False):
    records=[];evidence=os.environ.get('FINO_STARTER_VERIFY_TASK_EVIDENCE' if task else 'FINO_STARTER_VERIFY_EVIDENCE')
    with tempfile.TemporaryDirectory(prefix='fino starter verify café ') as tmp:
        root=Path(tmp);caller=root/'caller';caller.mkdir()
        owner,target=root/'owner A ; ? café',root/'target B \\ literal'
        stage=re.search(r'<!-- fino-starter:stage -->\s*```sh\n(.*?)\n```',
                        (ROOT/'examples/starter/README.md').read_text(),re.S).group(1)
        for destination in (owner,target):
            prepared=subprocess.run(['/bin/sh','-c',stage],cwd=caller,capture_output=True,text=True,
                env=dict(os.environ,FINO_SOURCE=str(ROOT),FINO_STARTER_OUT=str(destination)),timeout=20)
            assert prepared.returncode==0 and prepared.stdout.count(': OK')==18 and not prepared.stderr,prepared
        source=owner/'src/textstats.fnl';source.write_text('(set _G.starter_source_owner :A)\n'+source.read_text())
        foreign=target/'src/textstats.fnl';foreign.write_text('(error :B_RUNTIME_BODY_EXECUTED)\n'+foreign.read_text())
        copied=root/'copied-fino';shutil.copy2(EXE,copied)
        calls,mode,ready=root/'calls.jsonl',root/'mode',root/'ready.json'
        tool=root/'literal ; fino'
        tool.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
with calls.open('a') as out:out.write(json.dumps({{'argv':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
state=mode.read_text();key=sys.argv[1]+':'+sys.argv[-1]
if state=='fail:'+key:sys.exit(7)
if state=='signal:'+key:os.kill(os.getpid(),signal.SIGTERM)
if state=='hold:'+key:
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
if sys.argv[1]=='--compile':pathlib.Path(sys.argv[3]).write_text('COMPILE_EFFECT')
''');tool.chmod(0o755)
        env=dict(os.environ,TERM='xterm-256color')
        for key in list(env):
            if key.startswith(('LUA_INIT','LUA_PATH','LUA_CPATH')): del env[key]
        for key in ('LUA_PATH','LUA_CPATH','FENNEL_PATH','FENNEL_MACRO_PATH'):
            env[key]='/missing-starter-verify/?.lua'
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')
        data=owner/'tasks/verify-data.fnl';data.write_text('(local p (require :project_tasks)) (p.verify (. arg 1) (. arg 2))')
        presented=owner/'tasks/verify-run.fnl';presented.write_text('(local p (require :project_tasks)) (p.run-verify (. arg 1) (. arg 2))')
        presentation=['--task','verify'] if task else [str(presented)]
        alias=caller/'selected.fnl';alias.symlink_to(owner/'fino.fnl')

        def record(kind,result):
            records.append({'kind':kind,'status':result.returncode,'stdout':result.stdout,'stderr':result.stderr})
            if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
            return result

        def invoke(*args,cwd=caller,input=None,selected=alias,environment=env):
            return record('invoke',subprocess.run([str(copied),'--no-init','--no-history','--project',str(selected),*map(str,args)],
                cwd=cwd,env=environment,input=input,capture_output=True,text=True,timeout=25))

        def reset(state='ok',clear=False):
            mode.write_text(state);calls.unlink(missing_ok=True);ready.unlink(missing_ok=True)
            if clear: shutil.rmtree(target/'target',ignore_errors=True)

        def observed():
            return [json.loads(line) for line in calls.read_text().splitlines()] if calls.exists() else []

        expected=[{'argv':['--check','--',name],'cwd':str(target.resolve()),'stdin':''} for name in SOURCES]
        expected += [{'argv':argv,'cwd':str(target.resolve()),'stdin':''} for argv in COMPILES]
        relative=os.path.relpath(target,caller)
        summary=lambda path:f'Verified 3 of 3 workflow(s) for ROOT {path} with current-vm tests.\n'
        inspect='''(values workspace.success workspace.completed (. _G :starter_source_owner)
 (= workspace.test-function (. (require :project_tasks) :test)) workspace.test-scope
 (= workspace (. script-results 1)))\n,exit\n'''
        if task:
            tools=root/'bin';tools.mkdir()
            (tools/'fino').symlink_to(tool);(tools/'--help').symlink_to(tool)
            (owner/'relative-tool').symlink_to(tool)
            default_env=dict(env,PATH=str(tools)+os.pathsep+env.get('PATH',''))
            directory_alias=caller/'linked';directory_alias.symlink_to(owner)
            hidden=[]
            try:
                for name in ('src','tests','tasks','lib','vendor'):
                    path=owner/name;saved=root/('saved-'+name);path.rename(saved);hidden.append((path,saved))
                for selected in (owner,alias,directory_alias):
                    for query in [('--tasks',),('--task-help','verify')]:
                        result=invoke(*query,selected=selected,environment=dict(env,PATH=''))
                        assert result.returncode==0 and not result.stderr and 'verify [FINO] [ROOT]' in result.stdout,result
                        for phrase in ('filesystem check/build','current-VM source functions and caches','child ROOT','child PATH','absolute FINO'):
                            assert phrase in result.stdout,(phrase,result)
                    for args in [('',),(tool,''),(tool,owner,'extra')]:
                        bad=invoke(*presentation,*args,selected=selected)
                        assert bad.returncode==1 and not bad.stdout and 'module' not in bad.stderr.lower(),bad
                assert observed()==[] and not (owner/'target').exists()
            finally:
                for path,saved in hidden: saved.rename(path)
            own_expected=[dict(row,cwd=str(owner.resolve())) for row in expected]
            for selected,args in [(owner,()),(alias,(tool,)),(directory_alias,()),
                                  (Path(os.path.relpath(owner,caller)),(tool,)),(owner,('--help',)),
                                  (alias,('./relative-tool',owner))]:
                reset();success(invoke(*presentation,*args,selected=selected,environment=default_env),summary(owner if len(args)==2 else owner.resolve()));assert observed()==own_expected
            nested=owner/'nested';nested.mkdir()
            reset();success(record('nearest-task',subprocess.run([str(copied),'--task','verify'],cwd=nested,env=default_env,
                capture_output=True,text=True,timeout=25)),summary(owner.resolve()));assert observed()==own_expected
            shutil.rmtree(owner/'target')
        reset();success(invoke('-i',*(presentation if task else [data]),copied,relative,input=inspect),(summary(relative) if task else '')+'true\t3\t"A"\ttrue\t"current-vm"\ttrue\n')
        assert (target/'target/textstats/textstats.lua').read_text().find('B_RUNTIME_BODY_EXECUTED')>=0
        assert not (owner/'target').exists()
        tag='verify-task' if task else 'verify'
        documented=re.search(r'<!-- fino-starter:'+tag+r' -->\s*```sh\n(.*?)\n```',
                             (ROOT/'examples/starter/README.md').read_text(),re.S).group(1)
        success(record('readme-verify',subprocess.run(['/bin/sh','-c',documented],cwd=caller,
            env=dict(env,FINO_BINARY=str(copied),FINO_STARTER_OUT=str(owner)),
            capture_output=True,text=True,timeout=25)),summary(owner))
        for path,cwd in [(relative,caller),(str(target)+'/',caller),('.',target)]:
            reset();success(invoke(*presentation,tool,path,cwd=cwd),summary(path));assert observed()==expected,observed()
        reset('fail:--check:src/report/summary.fnl',clear=True)
        success(invoke('-i',data,tool,relative,input='(values workspace.completed (# workspace.workspaces) (= workspace.failed (. workspace.workspaces 1)) (. _G :starter_source_owner))\n,exit\n'),
                '0\t1\ttrue\tnil\n')
        assert observed()==expected[:4] and not (target/'target').exists()
        failed=invoke(*presentation,tool,relative)
        assert failed.returncode==1 and not failed.stdout and 'stopped at check' in failed.stderr and 'current-vm tests' in failed.stderr,failed
        suite=owner/'tests/textstats_tests.fnl';original=suite.read_text()
        try:
            assert original.count('after: 4 bytes, 1 lines, 7 words.')==1
            suite.write_text(original.replace('after: 4 bytes, 1 lines, 7 words.','after: 4 bytes, 1 lines, 99 words.'))
            reset(clear=True)
            success(invoke('-i',data,tool,relative,input='(values workspace.completed (# workspace.workspaces) (= workspace.failed (. workspace.workspaces 2)) (. (workspace.failed.stats) :failed))\n,exit\n'),
                    '1\t2\ttrue\t1\n')
            assert observed()==expected[:10] and not (target/'target').exists()
            failed=invoke(*presentation,tool,relative)
            assert failed.returncode==1 and not failed.stdout and 'stopped at test' in failed.stderr and '1 failed' in failed.stderr,failed
        finally: suite.write_text(original)
        reset('fail:--compile:src/textstats.fnl',clear=True)
        success(invoke('-i',data,tool,relative,input='(values workspace.completed (# workspace.workspaces) (= workspace.failed (. workspace.workspaces 3)) workspace.failed.failed.result.code)\n,exit\n'),
                '2\t3\ttrue\t7\n')
        assert observed()==expected[:12] and (target/'target/textstats/main.lua').exists()
        assert not (target/'target/textstats/notices/NOTICE.md').exists()
        reset('signal:--compile:src/main.fnl');failed=invoke(*presentation,tool,relative)
        assert failed.returncode==1 and not failed.stdout and 'signal 15' in failed.stderr and 'stopped at build' in failed.stderr,failed
        reset();failed=invoke(*presentation,root/'absent-fino',relative)
        assert failed.returncode==1 and 'spawn' in failed.stderr and observed()==[],failed
        # A source-only public host owns the same loaded test functions and explicit target ROOT.
        host_source=root/'host-source'
        for source_name,dest in [('tasks/project_tasks.fnl','project_tasks.fnl'),('src/textstats.fnl','textstats.fnl'),
            ('tests/textstats_tests.fnl','textstats_tests.fnl'),('src/report/summary.fnl','report/summary.fnl'),
            ('lib/testing/test_tools.fnl','testing/test_tools.fnl'),('lib/testing/summary_tests.fnl','testing/summary_tests.fnl'),
            ('lib/automation/prepare.fnl','automation/prepare.fnl'),('vendor/testmore/compat/Test/Builder.lua','Test/Builder.lua')]:
            dest_path=host_source/dest;dest_path.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(owner/source_name,dest_path)
        entry=host_source/'entry.fnl';entry.write_bytes(data.read_bytes())
        host=root/'public-host';shutil.copy2(ROOT/'target/debug/examples/embed',host)
        reset();success(record('public-host',subprocess.run([str(host),str(entry),str(copied),relative],cwd=caller,env=env,
            input=inspect,capture_output=True,text=True,timeout=25)),'true\t3\t"A"\ttrue\t"current-vm"\ttrue\n')
        read_fd,write_fd=os.pipe();os.close(read_fd)
        try:
            failed=subprocess.run([str(copied),'--project',str(owner),*presentation,str(copied),relative],
                cwd=caller,env=env,stdout=write_fd,stderr=subprocess.PIPE,timeout=25)
        finally: os.close(write_fd)
        assert failed.returncode==1 and b'Broken pipe' in failed.stderr and b'panicked' not in failed.stderr,failed
        reset('hold:--compile:src/main.fnl')
        child=subprocess.Popen([str(copied),'--project',str(owner),*presentation,str(tool),relative],cwd=caller,env=env,
            stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        ids=None
        try:
            ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=8)
            assert child.returncode==130 and b'evaluation interrupted' in err and not out,(out,err)
            assert observed()==expected[:11];gone(ids['root'])
        finally:
            if child.poll() is None: child.kill();child.wait()
            if ids:
                try: os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError: pass
        if task:
            # A real task interrupted inside its first Lua case stops before build.
            original=suite.read_text()
            try:
                suite.write_text('(fn cases [count] [{:name :interrupt :run (fn [t] (t:ok true :prior) '
                    '(local f (assert (io.open '+json.dumps(str(ready),ensure_ascii=False)+' :w))) '
                    '(f:write "{}") (f:close) (while true nil))} '
                    '{:name :later :run (fn [t] (error :LATER_CASE_RAN))}]) {: cases}')
                reset()
                child=subprocess.Popen([str(copied),'--project',str(alias),*presentation,str(tool),relative],cwd=caller,env=env,
                    stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
                try:
                    wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=8)
                    assert child.returncode==130 and b'evaluation interrupted' in err and not out,(out,err)
                    assert observed()==expected[:len(SOURCES)] and b'LATER_CASE_RAN' not in err
                    record('lua-task-interruption',subprocess.CompletedProcess(child.args,child.returncode,out.decode(),err.decode()))
                finally:
                    if child.poll() is None: child.kill();child.wait()
            finally: suite.write_text(original)
        signal_entry=caller/'signal.lua'
        signal_entry.write_text('''
local p=require('project_tasks');local f=require('textstats_tests');local old=f.cases
f.cases=function() return {
 {name='interrupt',run=function(t) verify_prior=t.data;t:ok(true,'prior')
 assert(io.stdout:write('VERIFY_TEST_READY\\n'));assert(io.stdout:flush());while true do end end},
 {name='later',run=function() verify_later=true end}}
end
local ok,err=pcall(p.verify,table.unpack(arg,1,2));f.cases=old
if not ok then error(err,0) end
error('INTERRUPTION_DID_NOT_STOP')
''')
        reset()
        shell=Shell('--no-history','--color','never','--project',str(alias),'-i',*(presentation if task else [str(data)]),str(tool),relative,
                    executable=copied,cwd=caller,env=env)
        ids=None
        expression='(let [p (require :project_tasks)] (p.verify '+json.dumps(str(tool),ensure_ascii=False)+' '+json.dumps(relative,ensure_ascii=False)+'))'
        try:
            shell.expect('fnl[1]> ')
            ask(shell,'(values workspace.completed (= workspace (. script-results 1)))','3\ttrue\r\n')
            ask(shell,'(set workspace.completed 2)','nil\r\n')
            shell.send('(workspace.descr\t)\r');shell.expect('Verified 2 of 3 workflow(s)');shell.expect('current-vm tests.');shell.expect(']> ')
            ask(shell,'(h workspace.describe)','command ROOT')
            ask(shell,'(s workspace.describe)','(fn describe []')
            ask(shell,'(i workspace.workspaces)','Keys:')
            reset('hold:--compile:src/main.fnl');shell.send('\x1b[200~'+expression+'\x1b[201~\r')
            ids=wait_file(ready,shell);shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            gone(ids['root']);ids=None;assert observed()==expected[:11]
            reset();shell.send('(dofile "signal.lua")\r');shell.expect('VERIFY_TEST_READY\r\n')
            shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            assert observed()==expected[:10]
            ask(shell,'(values (. (. _G :verify_prior) :curr_test) (. _G :verify_later))','1\tnil\r\n')
            reset();ask(shell,expression,'completed');ask(shell,'workspace.completed','2\r\n')
            shell.close()
        finally:
            shell.cleanup()
            if ids:
                try: os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError: pass
        records.append({'signal_transcript':shell.transcript.decode(errors='replace')})
    if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
    print('Starter verify passed: actual two-tree scope, serial/native/test failure cutoffs, original aggregates, public host/live inspection and process/Lua SIGINT recovery')


if __name__=='__main__':
    check()
