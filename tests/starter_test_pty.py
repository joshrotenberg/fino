"""Copied starter's ordinary test workspace, task status and live cancellation."""
import json
import os
from pathlib import Path
import re
import resource
import shutil
import signal
import subprocess
import sys
import tempfile

from process_pty import wait_file
from reporting_pty import ask, success
from terminal_pty import EXE, ROOT, Shell

SUMMARY = 'Checked 7 of 7 case(s), 0 failed, 12 assertion(s).\n'


def check():
    records=[]
    evidence=os.environ.get('FINO_STARTER_TEST_EVIDENCE')
    with tempfile.TemporaryDirectory(prefix='fino starter tests café ') as tmp:
        root=Path(tmp);project,caller=root/'project \\ ; ? café',root/'caller'
        caller.mkdir()
        stage=re.search(r'<!-- fino-starter:stage -->\s*```sh\n(.*?)\n```',
                        (ROOT/'examples/starter/README.md').read_text(),re.S).group(1)
        prepared=subprocess.run(['/bin/sh','-c',stage],cwd=caller,
            env=dict(os.environ,FINO_SOURCE=str(ROOT),FINO_STARTER_OUT=str(project)),
            capture_output=True,text=True,timeout=20)
        assert prepared.returncode==0 and prepared.stdout.count(': OK')==18 and not prepared.stderr,prepared
        copied=root/'copied-fino';shutil.copy2(EXE,copied)
        env=dict(os.environ,TERM='xterm-256color')
        for key in list(env):
            if key.startswith(('LUA_INIT','LUA_PATH','LUA_CPATH')): del env[key]
        for key in ('LUA_PATH','LUA_PATH_5_4','LUA_PATH_5_5','LUA_CPATH','LUA_CPATH_5_4','LUA_CPATH_5_5',
                    'FENNEL_PATH','FENNEL_MACRO_PATH'):
            env[key]='/missing-starter-test/?.lua'
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')
        alias=caller/'selected.fnl';alias.symlink_to(project/'fino.fnl')
        directory_alias=caller/'linked';directory_alias.symlink_to(project)

        def record(kind,result):
            records.append({'kind':kind,'status':result.returncode,'stdout':result.stdout,'stderr':result.stderr})
            if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
            return result

        def invoke(*args,selected=project,cwd=caller,input=None,environment=env):
            return record('invoke',subprocess.run([str(copied),'--no-history','--project',str(selected),*map(str,args)],
                cwd=cwd,env=environment,input=input,capture_output=True,text=True,timeout=15))

        hidden=[]
        try:
            for name in ('src','tasks','tests','lib','vendor'):
                path=project/name;saved=root/('saved-'+name);path.rename(saved);hidden.append((path,saved))
            for selected in (project,alias,directory_alias):
                for query in [('--tasks',),('--task-help','test')]:
                    result=invoke(*query,selected=selected,environment=dict(env,PATH=''))
                    assert result.returncode==0 and not result.stderr and 'current-VM' in result.stdout,result
                    assert ('verify [FINO] [ROOT]' in result.stdout if query[0]=='--tasks' else result.stdout.startswith('test\n')),result
                    if query[0]=='--tasks': assert 'build [FINO] [ROOT]' in result.stdout,result
                result=invoke('--task','test','--help',selected=selected)
                assert result.returncode==1 and not result.stdout and 'expects zero arguments' in result.stderr,result
                assert 'module' not in result.stderr.lower() and 'STARTUP_RAN' not in result.stderr,result
        finally:
            for path,saved in hidden: saved.rename(path)
        for selected in (project,alias,directory_alias,Path(os.path.relpath(project,caller))):
            success(invoke('--task','test',selected=selected),SUMMARY)
        nested=project/'nested';nested.mkdir()
        nearest=record('nearest',subprocess.run([str(copied),'--task','test'],cwd=nested,env=env,
                       capture_output=True,text=True,timeout=15))
        success(nearest,SUMMARY)
        data=project/'tasks/data-test.fnl'
        data.write_text('(local p (require :project_tasks)) (p.test)')
        success(invoke(data),'')
        live_input='(values script-results.n (= workspace (. script-results 1)) workspace.success (. (workspace.stats) :assertions))\n,exit\n'
        success(invoke('--no-init','-i','--task','test',input=live_input),SUMMARY+'1\ttrue\tnil\t12\n')
        source=project/'tests/textstats_tests.fnl';original=source.read_text()
        expected='after: 4 bytes, 1 lines, 7 words.'
        assert original.count(expected)==1
        try:
            source.write_text(original.replace(expected,'after: 4 bytes, 1 lines, 99 words.'))
            success(invoke('--no-init','-i',data,
                input='(values (. (workspace.stats) :success) (. (workspace.stats) :failed))\n,exit\n'),'false\t1\n')
            failed=invoke('-i','--task','test')
            assert failed.returncode==1 and not failed.stdout and '1 failed, 12 assertion(s).' in failed.stderr,failed
            assert 'STARTUP_RAN' not in failed.stderr and 'fnl[' not in failed.stdout,failed
        finally: source.write_text(original)
        success(invoke('--task','test'),SUMMARY)
        # Runtime definitions can be required/inspected with a poisoned engine.
        engine=project/'vendor/testmore/compat/Test/Builder.lua';engine_original=engine.read_bytes()
        try:
            engine.write_text("error('ENGINE_EVALUATED',0)")
            success(invoke('--language','lua','-e',"local p=require('project_tasks');assert(package.loaded['Test.Builder']==nil);assert(repl.help(p.test).text:find('current-VM',1,true))"),'')
            for mode in ('--check','--compile'):
                compiled=record('source'+mode,subprocess.run([str(copied),mode,str(project/'tasks/project_tasks.fnl')],
                    cwd=caller,env=env,capture_output=True,text=True,timeout=15))
                assert compiled.returncode==0 and not compiled.stderr,compiled
                assert (compiled.stdout=='' if mode=='--check' else bool(compiled.stdout)),compiled
        finally: engine.write_bytes(engine_original)
        try:
            source.write_text('''{:cases (fn [_]
 [{:name :cwd :run (fn [t]
   (local f (assert (io.open "caller.txt" :rb)))
   (local text (f:read :a)) (assert (f:close))
   (t:ok (= text :CALLER_DATA) "caller data cwd"))}])}''')
            (caller/'caller.txt').write_text('CALLER_DATA');(project/'caller.txt').write_text('WRONG_ROOT')
            success(invoke('--task','test'),'Checked 1 of 1 case(s), 0 failed, 1 assertion(s).\n')
        finally: source.write_text(original)
        # Fixture-only source layout makes ordinary imports available to the public host.
        host_source=root/'host-source'
        for source_name,target in [('tasks/project_tasks.fnl','project_tasks.fnl'),('src/textstats.fnl','textstats.fnl'),
            ('tests/textstats_tests.fnl','textstats_tests.fnl'),('src/report/summary.fnl','report/summary.fnl'),
            ('lib/testing/test_tools.fnl','testing/test_tools.fnl'),('lib/testing/summary_tests.fnl','testing/summary_tests.fnl'),
            ('vendor/testmore/compat/Test/Builder.lua','Test/Builder.lua')]:
            destination=host_source/target;destination.parent.mkdir(parents=True,exist_ok=True)
            shutil.copy2(project/source_name,destination)
        entry=host_source/'entry.fnl';entry.write_text('(local p (require :project_tasks)) (p.test)')
        host=root/'public-host';shutil.copy2(ROOT/'target/debug/examples/embed',host)
        embedded=record('public-host',subprocess.run([str(host),str(entry)],cwd=caller,env=env,input=live_input,
            capture_output=True,text=True,timeout=15))
        success(embedded,'1\ttrue\tnil\t12\n')
        # A real pipe consumer receives one flushed success summary.
        producer=subprocess.Popen([str(copied),'--project',str(project),'--task','test'],cwd=caller,env=env,
                                  stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        consumer=subprocess.Popen([sys.executable,'-c',
            'import sys; assert sys.stdin.buffer.read()==sys.argv[1].encode(); print("PIPE_OK")',SUMMARY],
            stdin=producer.stdout,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        producer.stdout.close()
        try:
            out,err=consumer.communicate(timeout=15)
            assert consumer.returncode==0 and out==b'PIPE_OK\n' and not err,(out,err)
            assert producer.wait(timeout=15)==0 and not producer.stderr.read()
        finally:
            for child in (producer,consumer):
                if child.poll() is None: child.kill();child.wait()
            producer.stderr.close()
        read_fd,write_fd=os.pipe();os.close(read_fd)
        try:
            failed=subprocess.run([str(copied),'--project',str(project),'--task','test'],cwd=caller,env=env,
                                  stdout=write_fd,stderr=subprocess.PIPE,timeout=15)
        finally: os.close(write_fd)
        assert failed.returncode==1 and b'Broken pipe' in failed.stderr and b'panicked' not in failed.stderr,failed

        def reject_output():
            signal.signal(signal.SIGXFSZ,signal.SIG_IGN);resource.setrlimit(resource.RLIMIT_FSIZE,(0,0))

        with (caller/'limited-output').open('wb') as output:
            failed=subprocess.run([str(copied),'--project',str(project),'--task','test'],cwd=caller,env=env,
                stdout=output,stderr=subprocess.PIPE,timeout=15,preexec_fn=reject_output)
        assert failed.returncode==1 and b'File too large' in failed.stderr and b'panicked' not in failed.stderr,failed
        assert (caller/'limited-output').read_bytes()==b''
        records.append({'kind':'native-output-limit','status':failed.returncode,
                        'stderr':failed.stderr.decode(errors='replace'),'bytes_written':0})
        ready=caller/'ready.json'
        later=caller/'later-effect'
        try:
            source.write_text('''{:cases (fn [_]
 [{:name :interrupt :run (fn [t]
   (t:ok true "prior")
   (local f (assert (io.open "ready.json" :wb)))
   (assert (f:write "{}")) (assert (f:close)) (while true))}
  {:name :later :run (fn [_] (assert (io.open "later-effect" :wb)))}])}''')
            child=subprocess.Popen([str(copied),'--project',str(project),'-i','--task','test'],cwd=caller,env=env,
                stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            try:
                wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=10)
                assert child.returncode==130 and b'evaluation interrupted' in err and not out,(out,err)
                assert not later.exists()
            finally:
                if child.poll() is None: child.kill();child.communicate()
        finally: source.write_text(original)
        # Patch only the live VM's factory, restore it while propagating Interrupted.
        signal_entry=caller/'signal.lua'
        signal_entry.write_text('''
local p=require('project_tasks');local factory=require('textstats_tests');local original=factory.cases
factory.cases=function() return {
 {name='interrupt',run=function(t) starter_test_prior=t.data;t:ok(true,'prior')
   assert(io.stdout:write('TEST_CASE_READY\\n'));assert(io.stdout:flush());while true do end end},
 {name='later',run=function() starter_test_later=true end}}
end
local ok,err=pcall(p.test);factory.cases=original
if not ok then error(err,0) end
error('INTERRUPTION_DID_NOT_STOP')
''')
        shell=Shell('--no-history','--color','never','--project',str(alias),'-i','--task','test',
                    executable=copied,cwd=caller,env=env)
        try:
            shell.expect(SUMMARY.replace('\n','\r\n'));shell.expect('fnl[1]> ')
            ask(shell,'(= workspace (. script-results 1))','true\r\n')
            ask(shell,'(local child (. (. workspace.cases 1) :data))','nil\r\n')
            ask(shell,'(set child.curr_test 8)','nil\r\n')
            shell.send('(workspace.descr\t)\r');shell.expect('17 assertion(s).');shell.expect(']> ')
            ask(shell,'(h workspace.stats)','current live')
            ask(shell,'(s (. (. workspace.cases 6) :run))','(fn editable-description')
            ask(shell,'(i workspace.builder)','Keys:')
            shell.send('(dofile "signal.lua")\r');shell.expect('TEST_CASE_READY\r\n')
            shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            ask(shell,'(values (. (. _G :starter_test_prior) :curr_test) (. _G :starter_test_later))','1\tnil\r\n')
            ask(shell,'(let [w ((. (require :project_tasks) :test))] (. (w.stats) :success))','true\r\n')
            ask(shell,'(. (workspace.stats) :assertions)','17\r\n')
            shell.close()
        finally: shell.cleanup()
        records.append({'signal_transcript':shell.transcript.decode(errors='replace')})
    if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
    print('Starter tests passed: lazy queries, real failure/correction, original quiet/task/live workspaces, checked output, copied source/public host and SIGINT recovery')


if __name__=='__main__':
    check()
