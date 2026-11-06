"""TOML consumer delivery, copied executable and real in-codec SIGINT recovery."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib

from terminal_pty import EXE, ROOT, Shell


def ask(shell, code, expected):
    shell.send('\x1b[200~'+code+'\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def passed(result, expected=''):
    assert result.returncode==0 and result.stdout==expected and not result.stderr, result


def check():
    lua=shutil.which('lua')
    assert lua, 'ordinary Lua is required for the selected delivery qualification'
    observations=[]
    with tempfile.TemporaryDirectory(prefix='fino TOML delivery café ') as tmp:
        root=Path(tmp)
        project,caller,artifact=root/'source tool',root/'caller',root/'artifact'
        shutil.copytree(ROOT/'examples/toml',project)
        caller.mkdir();(artifact/'fino').mkdir(parents=True)
        copied=root/'fino'
        shutil.copy2(EXE,copied)
        assert hashlib.sha256(copied.read_bytes()).digest()==hashlib.sha256(EXE.read_bytes()).digest()
        data=(project/'sample.toml').read_bytes()
        (caller/'data.toml').write_bytes(data)
        (caller/'.repl.fnl').write_text('(error :STARTUP_MUST_NOT_RUN)')

        def invoke(*args,input=None):
            return subprocess.run([str(copied),*map(str,args)],cwd=caller,input=input,
                                  capture_output=True,text=True,timeout=20)

        # The copied binary contains the codec; data/module roots remain ordinary.
        passed(invoke(project/'inspect.fnl','data.toml'))
        configs=[project/'fino.toml',project/'fennel/fino.fnl']
        module=project/'toml_tools.fnl';original=module.read_bytes()
        module.write_text('(error :QUERY_MUST_NOT_IMPORT_TASK)')
        for selected in configs:
            for args in [('--tasks',),('--task-help','inspect')]:
                result=invoke('--project',selected,*args)
                assert result.returncode==0 and 'inspect FILE' in result.stdout and not result.stderr,result
        module.write_bytes(original)
        for selected in configs:
            passed(invoke('--project',selected,'--task','inspect','data.toml'))
        # Source check/compile never execute runtime requires or file reads.
        poison=project/'poison.fnl'
        poison.write_text('(require :ABSENT_CODEC_DEPENDENCY) (error :RUNTIME_MUST_NOT_RUN)')
        passed(invoke('--check',poison))
        result=invoke('--compile',poison)
        assert result.returncode==0 and result.stdout and not result.stderr,result

        # Real SIGINT is synchronized inside the numeric serializer callback,
        # beneath both engine and public codec protected calls. Restore before
        # rethrowing the original interruption; preserve already-applied edits.
        (caller/'signal.lua').write_text('''
local ws=assert(_G.delivery_workspace)
ws.value.name='before-interrupt';ws.value.number=0.5
local original=string.format;_G.delivery_format=original
string.format=function()
  io.write('TOML_CODEC_SIGINT_READY\\n');io.flush()
  while true do end
end
local ok,value=pcall(ws.encode)
string.format=original
if not ok then error(value,0) end
error('SIGNAL_DID_NOT_INTERRUPT')
''')
        shell=Shell('--no-history','--color','never','-i',str(project/'inspect.fnl'),
                    'data.toml',executable=copied,cwd=caller)
        try:
            shell.expect('fnl[1]> ')
            for _ in range(2):
                shell.send('(do (tset _G :delivery_workspace workspace) (dofile "signal.lua"))\r')
                shell.expect('\r\nTOML_CODEC_SIGINT_READY\r\n')
                shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
                ask(shell,'(values workspace.value.name workspace.value.number (= string.format (. _G :delivery_format)))',
                    '\r\n"before-interrupt"\t0.5\ttrue\r\n')
                ask(shell,'(let [toml (require :fino.toml) (text failure) (workspace.encode) again (toml.decode text)] (assert (not failure)) (values again.name again.when.kind again.text))',
                    '\r\n"before-interrupt"\t"date-local"\t"2024-02-29"\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert shell.transcript.count(b'Evaluation interrupted.')==2
        signal_transcript=shell.transcript.decode(errors='replace')
        assert (caller/'data.toml').read_bytes()==data

        # Explicit portable artifact construction: only consumer module/script
        # compile; no new project format or automatic dependency bundling.
        for source,name in [(module,'toml_tools.lua'),(project/'inspect.fnl','inspect.lua')]:
            passed(invoke('--compile','-o',artifact/name,source))
        copies=[(ROOT/'lua/fino/toml.lua',artifact/'fino/toml.lua'),
                (ROOT/'vendor/tinytoml/compat/tinytoml.lua',artifact/'fino/_tinytoml.lua')]
        for source,target in copies:shutil.copy2(source,target)
        shutil.copytree(ROOT/'vendor/tinytoml',artifact/'vendor/tinytoml')
        (artifact/'exercise.lua').write_text('''
local tools=require('toml_tools')
assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)
local ws,failure=tools.read(arg[1]);assert(ws,failure and failure.message)
assert(select('#',tools.read(arg[1]))==2)
assert(ws.path==arg[1] and ws.value.text=='2024-02-29' and ws.value.when.kind=='date-local')
local original=ws.value
ws.value.name='relocated';ws.value.when.text='2020-02-29'
local t=require('fino.toml')
assert(select('#',ws.encode())==2)
local text,e=ws.encode();assert(text,e and e.message)
local again=t.decode(text);assert(again.name=='relocated' and again.when.text=='2020-02-29')
assert(rawequal(original,ws.value) and again.text=='2024-02-29')
ws.value={replacement=false};assert(t.decode((assert(ws.encode()))).replacement==false)
ws.value=original;ws.value.when.text='invalid'
local absent,bad=ws.encode();assert(absent==nil and bad.kind=='encode')
ws.value.when.text='2020-02-29'
assert(select('#',tools.run(arg[1]))==1)
local absent,bad=tools.read('missing TOML input');assert(absent==nil and bad.operation=='open')
local absent,bad=tools.read('bad.toml');assert(absent==nil and bad.kind=='decode' and bad.line==2)
if not _G.repl then assert(package.loaded.fennel==nil) end
local text,e=ws.encode();assert(text,e and e.message)
assert(io.write(text));assert(io.flush())
''')
        (caller/'bad.toml').write_text('x=1\ny=\n')
        relocated=root/'relocated artifact'
        artifact.rename(relocated)
        # Delete ONLY the temporary fixture source examples, never ROOT.
        shutil.rmtree(project)
        assert not list(relocated.rglob('*.fnl'))
        for source,target in copies:
            relative=target.relative_to(artifact)
            assert (relocated/relative).read_bytes()==source.read_bytes()
        for source in (ROOT/'vendor/tinytoml').rglob('*'):
            if source.is_file():
                assert (relocated/'vendor/tinytoml'/source.relative_to(ROOT/'vendor/tinytoml')).read_bytes()==source.read_bytes()
        manifest=json.loads((relocated/'vendor/tinytoml/compat/manifest.json').read_text())
        assert hashlib.sha256((relocated/'fino/_tinytoml.lua').read_bytes()).hexdigest()==manifest['derived_sha256']
        assert hashlib.sha256((relocated/'vendor/tinytoml/compat/numeric-errors.patch').read_bytes()).hexdigest()==manifest['patch_sha256']
        path=str(relocated/'?.lua')
        env=dict(os.environ,LUA_PATH=path,LUA_PATH_5_4=path,LUA_PATH_5_5=path,
                 LUA_CPATH='/no-native/?.so',LUA_CPATH_5_4='/no-native/?.so',LUA_CPATH_5_5='/no-native/?.so')
        for executable in [str(copied),lua]:
            result=subprocess.run([executable,str(relocated/'inspect.lua'),'data.toml'],
                                  cwd=caller,env=env,capture_output=True,text=True,timeout=20)
            passed(result)
            result=subprocess.run([executable,str(relocated/'exercise.lua'),'data.toml'],
                                  cwd=caller,env=env,capture_output=True,text=True,timeout=20)
            assert result.returncode==0 and not result.stderr,result
            decoded=tomllib.loads(result.stdout)
            assert decoded['name']=='relocated' and decoded['when']==datetime.date(2020,2,29)
            assert type(decoded['text']) is str and type(decoded['items']) is list and decoded['items']==[]
            assert type(decoded['object']) is dict and decoded['object']=={}
            assert decoded['workers']==[{'display.name':'café'}]
            observations.append({'executable':executable,'independent_toml':result.stdout,
                                 'sigint_recovery_rounds':2,'signal_transcript':signal_transcript})
        passed(invoke('--no-init','--no-history','-i',relocated/'inspect.lua','data.toml',
                      input='(values (= workspace (. script-results 1)) workspace.value.when.kind workspace.value.text)\n,exit\n'),
               'true\t"date-local"\t"2024-02-29"\n')
        assert (caller/'data.toml').read_bytes()==data
    destination=os.environ.get('FINO_TOML_DELIVERY_EVIDENCE')
    if destination:Path(destination).write_text(json.dumps(observations,indent=2)+'\n')
    print('TOML delivery passed: copied Fino, query/check/compile boundaries, two real in-codec SIGINT/recovery rounds, relocated compiled consumers in two Lua hosts, complete notices/patch tree and independent TOML output')


if __name__=='__main__':
    check()
