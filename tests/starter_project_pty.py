"""Copied starter project setup and literal, fail-fast run/check task boundaries."""
import hashlib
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

from process_pty import gone, wait_file
from reporting_pty import ask, success
from terminal_pty import EXE, ROOT, Shell

SOURCES = ['fino.fnl', 'src/main.fnl', 'src/textstats.fnl', 'src/report/summary.fnl',
           'tests/textstats_tests.fnl', 'tasks/project_tasks.fnl', 'lib/testing/test_tools.fnl',
           'lib/testing/summary_tests.fnl', 'lib/automation/prepare.fnl',
           'vendor/testmore/compat/Test/Builder.lua']


def check():
    records = []
    evidence = os.environ.get('FINO_STARTER_PROJECT_EVIDENCE')
    with tempfile.TemporaryDirectory(prefix='fino starter project café ') as tmp:
        root = Path(tmp)
        caller, tools = root/'caller', root/'bin'
        caller.mkdir(); tools.mkdir()
        project = root/'prepared \\ literal ; ? café'
        stage = re.search(r'<!-- fino-starter:stage -->\s*```sh\n(.*?)\n```',
                          (ROOT/'examples/starter/README.md').read_text(), re.S).group(1)
        staged = subprocess.run(['/bin/sh','-c',stage], cwd=caller, capture_output=True, text=True,
            env=dict(os.environ, FINO_SOURCE=str(ROOT), FINO_STARTER_OUT=str(project)), timeout=20)
        assert staged.returncode == 0 and staged.stdout.count(': OK') == 18 and not staged.stderr, staged
        owned = ['README.md','NOTICE.md','dependencies.sha256','src/main.fnl','src/textstats.fnl',
                 'tests/textstats_tests.fnl','fino.fnl','tasks/project_tasks.fnl']
        for name in owned:
            assert (project/name).read_bytes() == (ROOT/'examples/starter'/name).read_bytes(), name
        manifest = (project/'dependencies.sha256').read_text().splitlines()
        mapping = {'examples/report/summary.fnl':'src/report/summary.fnl',
                   'examples/testing/test_tools.fnl':'lib/testing/test_tools.fnl',
                   'examples/testing/summary_tests.fnl':'lib/testing/summary_tests.fnl',
                   'examples/project/src/prepare.fnl':'lib/automation/prepare.fnl',
                   'vendor/FENNEL-LICENSE':'notices/FENNEL-LICENSE',
                   'vendor/argparse/LICENSE':'notices/ARGPARSE-LICENSE',
                   'vendor/lunajson/LICENSE':'notices/LUNAJSON-LICENSE',
                   'vendor/tinytoml/LICENSE':'notices/TINYTOML-LICENSE'}
        expected = set(owned)
        for row in manifest:
            digest, name = row.split('  ',1)
            target = mapping.get(name,name); expected.add(target)
            assert hashlib.sha256((project/target).read_bytes()).hexdigest() == digest, name
        assert {str(p.relative_to(project)) for p in project.rglob('*') if p.is_file()} == expected
        copied = root/'copied-fino'; shutil.copy2(EXE,copied)
        calls, mode, ready = root/'calls.jsonl', root/'mode', root/'ready.json'
        tool = tools/'fino'
        tool.write_text('#!'+sys.executable+'\n'+f'''
import json,os,pathlib,signal,sys,time
calls,mode,ready=map(pathlib.Path,{[str(calls),str(mode),str(ready)]!r})
with calls.open('a') as out:out.write(json.dumps({{'argv':sys.argv[1:],'cwd':os.getcwd(),'stdin':sys.stdin.buffer.read().hex()}})+'\\n')
pathlib.Path('check-effect').touch()
state=mode.read_text();source=sys.argv[-1]
if state=='streams':
 print('CHILD_OUT',flush=True);print('CHILD_ERR',file=sys.stderr,flush=True)
if state=='fail:'+source:sys.exit(7)
if state=='signal:'+source:os.kill(os.getpid(),signal.SIGTERM)
if state=='hold:'+source:
 ready.write_text(json.dumps({{'root':os.getpid(),'pgid':os.getpgrp()}}));time.sleep(30)
''')
        tool.chmod(0o755)
        literal = tools/'literal ; café'; literal.symlink_to(tool)
        (tools/'--help').symlink_to(tool)
        (project/'relative-tool').symlink_to(tool)
        config = project/'fino.fnl'
        alias = caller/'renamed.fnl'; alias.symlink_to(config)
        directory_alias = caller/'linked'; directory_alias.symlink_to(project)
        env = dict(os.environ, TERM='xterm-256color', PATH=str(tools))
        for key in ('LUA_PATH','LUA_PATH_5_4','LUA_PATH_5_5','LUA_CPATH','LUA_CPATH_5_4',
                    'LUA_CPATH_5_5','FENNEL_PATH','FENNEL_MACRO_PATH'):
            env[key]='/missing-starter-project/?.lua'
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')
        (caller/'textstats.lua').write_text("error('CALLER_SHADOW_MODULE')")
        (caller/'notes.txt').write_text('one two\n')
        (caller/'--help').write_text('word')
        (project/'notes.txt').write_text('wrong data cwd')

        def save(kind, result):
            records.append({'kind':kind,'status':result.returncode,'stdout':result.stdout,'stderr':result.stderr})
            if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
            return result

        def invoke(*args, selected=project, cwd=caller, environment=env, input=None):
            return save('invoke',subprocess.run([str(copied),'--no-history','--project',str(selected),*map(str,args)],
                cwd=cwd,env=environment,input=input,capture_output=True,text=True,timeout=25))

        def reset(state='ok'):
            mode.write_text(state);calls.unlink(missing_ok=True);ready.unlink(missing_ok=True)

        def observed():
            return [json.loads(row) for row in calls.read_text().splitlines()] if calls.exists() else []

        def expected_calls(cwd, count=10):
            return [{'argv':['--check','--',source],'cwd':str(cwd.resolve()),'stdin':''}
                    for source in SOURCES[:count]]

        reset()
        hidden=[]
        try:
            for name in ('src','tasks','tests','lib','vendor'):
                original=project/name;backup=root/('saved-'+name);original.rename(backup);hidden.append((original,backup))
            for selected in (project,alias,directory_alias):
                for query in [('--tasks',),('--task-help','check'),('--task-help','run'),('--task-help','test'),('--task-help','build'),('--task-help','verify')]:
                    result=invoke(*query,selected=selected,environment=dict(env,PATH=''))
                    assert result.returncode==0 and not result.stderr,result
                    assert ('check [FINO] [ROOT]' in result.stdout if query[0]=='--tasks' else 'Function:' in result.stdout),result
                    if query[0]=='--tasks':
                        assert 'verify [FINO] [ROOT]' in result.stdout,result
                    else:
                        usage={'run':'run FILE','check':'check [FINO] [ROOT]','test':'test',
                               'build':'build [FINO] [ROOT]','verify':'verify [FINO] [ROOT]'}
                        assert result.stdout.startswith(usage[query[1]]+'\n'),result
                    if query[0]=='--tasks':
                        assert 'run FILE' in result.stdout and '\ntest  Run current-VM tests' in result.stdout,result
                        assert 'build [FINO] [ROOT]' in result.stdout,result
                    if query==('--task-help','test'):
                        assert result.stdout.startswith('test\n') and 'zero arguments' in result.stdout,result
                    if query==('--task-help','verify'):
                        assert result.stdout.startswith('verify [FINO] [ROOT]\n') and 'current-VM source functions and caches' in result.stdout and 'filesystem check/build' in result.stdout,result
                    if query==('--task-help','build'):
                        assert result.stdout.startswith('build [FINO] [ROOT]\n') and 'child ROOT' in result.stdout,result
            for args in [('check','',''),('check','tool','root','extra'),('run',),('run',''),('test','--help'),('build',''),('build','tool','root','extra'),('verify',''),('verify','tool','','extra'),('verify','tool','root','extra')]:
                bad=invoke('--task',*args)
                assert bad.returncode==1 and not bad.stdout and 'module' not in bad.stderr.lower(),bad
            nested=project/'nested';nested.mkdir()
            nearest=save('nearest-query',subprocess.run([str(copied),'--tasks'],cwd=nested,
                env=dict(env,PATH=''),capture_output=True,text=True,timeout=10))
            assert nearest.returncode==0 and not nearest.stderr and 'run FILE' in nearest.stdout,nearest
            assert observed()==[]
        finally:
            for original,backup in hidden: backup.rename(original)
        for selected,args in [(project,()),(alias,(literal,)),(directory_alias,('./relative-tool',project)),
                              (project,(literal,os.path.relpath(project,caller))),
                              (project,(literal,os.path.relpath(project,caller)+'/')),
                              (project,(literal,str(project)+'/'))]:
            reset();success(invoke('--task','check',*args,selected=selected),'Checked 10 of 10 file(s).\n')
            assert observed()==expected_calls(project),observed()
        reset();success(invoke('--task','check',literal,'.',cwd=project),'Checked 10 of 10 file(s).\n')
        assert observed()==expected_calls(project)
        reset();success(invoke('--task','check','--help'),'Checked 10 of 10 file(s).\n')
        reset('streams');result=invoke('--task','check')
        assert result.returncode==0 and result.stdout=='CHILD_OUT\n'*10+'Checked 10 of 10 file(s).\n',result
        assert result.stderr=='CHILD_ERR\n'*10,result
        for position in (0,4,9):
            for state,status in [('fail','exit 7'),('signal','signal 15')]:
                reset(state+':'+SOURCES[position]);result=invoke('-i','--task','check',literal)
                assert result.returncode==1 and not result.stdout and status in result.stderr,result
                assert SOURCES[position] in result.stderr and observed()==expected_calls(project,position+1)
                assert (project/'check-effect').exists()
        reset();result=invoke('--task','check',root/'absent-tool')
        assert result.returncode==1 and 'spawn' in result.stderr and not result.stdout and observed()==[],result
        reset();result=invoke('--task','check',literal,root/'absent-root')
        assert result.returncode==1 and 'spawn' in result.stderr and observed()==[],result
        reset();success(invoke('--task','run','notes.txt'),'notes.txt: 8 bytes, 1 lines, 2 words.\n')
        success(invoke('--task','run','--help'),'--help: 4 bytes, 1 lines, 1 words.\n')
        result=invoke('--task','run','missing-file')
        assert result.returncode==1 and not result.stdout and 'missing-file' in result.stderr,result
        success(invoke('--no-init','-i','--task','run','notes.txt',
            input='(values script-results.n (= workspace (. script-results 1)))\n,exit\n'),
            'notes.txt: 8 bytes, 1 lines, 2 words.\n1\ttrue\n')
        # Actual copied Fino checks the real ten-file project, without evaluating runtime bodies.
        success(invoke('--task','check',copied),'Checked 10 of 10 file(s).\n')
        report=project/'src/report/summary.fnl';original=report.read_bytes()
        try:
            report.write_text('(error :RUNTIME_BODY_MUST_NOT_RUN)')
            success(invoke('--task','check',copied),'Checked 10 of 10 file(s).\n')
            report.write_text('(fn broken [)')
            result=invoke('--task','check',copied)
            assert result.returncode==1 and not result.stdout and 'src/report/summary.fnl' in result.stderr,result
        finally: report.write_bytes(original)
        reset('fail:'+SOURCES[4])
        expression='(local p (require :project_tasks)) (p.check '+json.dumps(str(literal),ensure_ascii=False)+' '+json.dumps(str(project),ensure_ascii=False)+')'
        success(invoke('--no-init','-i','-e',expression,input='(values workspace.success workspace.completed (= workspace.failed (. workspace.steps 5)) workspace.failed.result.code)\n,exit\n'),
                'false\t4\ttrue\t7\n')
        reset()
        success(invoke('--no-init','-i','--task','check',literal,input='(values script-results.n (= workspace (. script-results 1)) workspace.completed)\n,exit\n'),
                'Checked 10 of 10 file(s).\n1\ttrue\t10\n')
        host=root/'public-host';shutil.copy2(ROOT/'target/debug/examples/embed',host)
        entry=project/'tasks/embed-check.fnl'
        entry.write_text('(local p (require :project_tasks)) (p.check (. arg 1) (. arg 2))')
        reset()
        embedded=save('public-host',subprocess.run([str(host),str(entry),str(literal),str(project)],
            cwd=caller,env=env,capture_output=True,text=True,timeout=25,
            input='(values script-results.n (= workspace (. script-results 1)) workspace.completed)\n,exit\n'))
        success(embedded,'1\ttrue\t10\n');assert observed()==expected_calls(project)
        # Checked summary failure occurs after all silent children have succeeded.
        reset()
        read_fd,write_fd=os.pipe();os.close(read_fd)
        try:
            result=subprocess.run([str(copied),'--project',str(project),'--task','check',str(literal)],
                cwd=caller,env=env,stdout=write_fd,stderr=subprocess.PIPE,timeout=25)
        finally: os.close(write_fd)
        assert result.returncode==1 and b'Broken pipe' in result.stderr and observed()==expected_calls(project),result

        def reject_output():
            signal.signal(signal.SIGXFSZ,signal.SIG_IGN);resource.setrlimit(resource.RLIMIT_FSIZE,(0,0))

        reset()
        # Use the actual checker so the file limit cannot instead reject fixture-owned logging.
        with (caller/'limited-output').open('wb') as output:
            result=subprocess.run([str(copied),'--project',str(project),'--task','check',str(copied)],
                cwd=caller,env=env,stdout=output,stderr=subprocess.PIPE,timeout=25,preexec_fn=reject_output)
        assert result.returncode==1 and result.stderr and b'panicked' not in result.stderr,result
        reset('hold:'+SOURCES[2])
        child=subprocess.Popen([str(copied),'--project',str(project),'-i','--task','check',str(literal)],
            cwd=caller,env=env,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        ids=None
        try:
            ids=wait_file(ready);child.send_signal(signal.SIGINT);out,err=child.communicate(timeout=8)
            assert child.returncode==130 and b'evaluation interrupted' in err and b'fnl[' not in out,(out,err)
            assert observed()==expected_calls(project,3);gone(ids['root'])
        finally:
            if child.poll() is None: child.kill();child.wait()
            if ids:
                try: os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError: pass
        reset()
        shell=Shell('--no-history','--color','never','--project',str(alias),'-i','--task','check',str(literal),
                    executable=copied,cwd=caller,env=env)
        ids=None
        try:
            shell.expect('Checked 10 of 10 file(s).');shell.expect('fnl[1]> ')
            ask(shell,'(values script-results.n (= workspace (. script-results 1)))','1\ttrue\r\n')
            ask(shell,'(set workspace.completed 3)','nil\r\n')
            shell.send('(workspace.descr\t)\r');shell.expect('"Checked 3 of 10 file(s)."');shell.expect(']> ')
            ask(shell,'(h workspace.describe)','without I/O')
            ask(shell,'(s workspace.describe)','(fn describe []')
            ask(shell,'(i workspace)','Keys:')
            ask(shell,'(local p (require :project_tasks))','nil\r\n')
            reset('hold:'+SOURCES[2])
            shell.send('\x1b[200~'+expression+'\x1b[201~\r')
            ids=wait_file(ready,shell);shell.send('\x03')
            shell.expect('Evaluation interrupted.');shell.expect(']> ');gone(ids['root']);ids=None
            assert observed()==expected_calls(project,3)
            reset();ask(shell,expression,'completed');ask(shell,'workspace.completed','3\r\n')
            shell.close()
        finally:
            shell.cleanup()
            if ids:
                try: os.killpg(ids['pgid'],signal.SIGKILL)
                except ProcessLookupError: pass
        records.append({'signal_transcript':shell.transcript.decode(errors='replace')})
    if evidence: Path(evidence).write_text(json.dumps(records,indent=2)+'\n')
    print('Starter project passed: frozen preparation, inert queries, canonical defaults, literal argv/cwd/EOF, original ledgers, checked output and SIGINT recovery')


if __name__=='__main__':
    check()
