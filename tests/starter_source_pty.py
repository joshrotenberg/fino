"""Exact fresh-copy preparation, caller-relative source command and live values."""
import hashlib
import json
import os
from pathlib import Path
import re
import resource
import shutil
import signal
import subprocess
import tempfile

from reporting_pty import ask, success
from terminal_pty import EXE, ROOT, Shell


def check():
    assert shutil.which('shasum'), 'starter preparation requires the local SHA-256 checker'
    records = []
    destination = os.environ.get('FINO_STARTER_SOURCE_EVIDENCE')
    manifest = {}
    for line in (ROOT/'examples/starter/dependencies.sha256').read_text().splitlines():
        digest, name = line.split('  ', 1)
        assert name not in manifest and re.fullmatch('[0-9a-f]{64}', digest)
        manifest[name] = digest
        assert hashlib.sha256((ROOT/name).read_bytes()).hexdigest() == digest, name
    assert len(manifest) == 18
    stage = re.search(r'<!-- fino-starter:stage -->\s*```sh\n(.*?)\n```',
                      (ROOT/'examples/starter/README.md').read_text(), re.S).group(1)
    with tempfile.TemporaryDirectory(prefix='fino starter source café ') as tmp:
        root = Path(tmp)
        supply, caller, project = root/'supply ; ? café', root/'caller', root/'prepared ; ? café'
        caller.mkdir()
        shutil.copytree(ROOT/'examples/starter', supply/'examples/starter')
        for name in manifest:
            target = supply/name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT/name, target)
        (supply/'vendor/testmore/compat/Test/stray.lua').write_text("error('STRAY_VENDOR_FILE')")
        (supply/'examples/starter/src/textstats.lua').write_text("error('STRAY_SOURCE_FILE')")
        (supply/'examples/starter/.DS_Store').write_bytes(b'stray')
        copied = root/'fino'
        shutil.copy2(EXE, copied)
        assert copied.read_bytes() == EXE.read_bytes()
        env = dict(os.environ, TERM='xterm-256color')
        for key in list(env):
            if key.startswith(('LUA_INIT', 'LUA_PATH', 'LUA_CPATH')):
                del env[key]
        for key in ('LUA_PATH', 'LUA_PATH_5_4', 'LUA_PATH_5_5', 'LUA_CPATH',
                    'LUA_CPATH_5_4', 'LUA_CPATH_5_5', 'FENNEL_PATH', 'FENNEL_MACRO_PATH'):
            env[key] = '/missing-starter-dependency/?.lua'
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')

        def record(kind, result):
            records.append({'kind':kind, 'status':result.returncode,
                            'stdout':result.stdout, 'stderr':result.stderr})
            if destination:
                Path(destination).write_text(json.dumps(records, indent=2)+'\n')
            return result

        def prepare(output):
            return record('prepare', subprocess.run(['/bin/sh', '-c', stage], cwd=caller,
                env=dict(env, FINO_SOURCE=str(supply), FINO_STARTER_OUT=str(output)),
                capture_output=True, text=True, timeout=20))

        prepared = prepare(project)
        assert prepared.returncode == 0 and not prepared.stderr and prepared.stdout.count(': OK') == 18, prepared
        assert not (project/'src/textstats.lua').exists() and not (project/'.DS_Store').exists()
        missing_tool = record('missing_hash_tool', subprocess.run(['/bin/sh','-c',stage], cwd=caller,
            env=dict(env, PATH=str(root/'no tools'), FINO_SOURCE=str(supply),
                     FINO_STARTER_OUT=str(root/'missing-tool-output')),
            capture_output=True, text=True, timeout=10))
        assert missing_tool.returncode != 0 and 'shasum' in missing_tool.stderr, missing_tool
        assert not (root/'missing-tool-output').exists()
        snapshots = {str(p.relative_to(project)): hashlib.sha256(p.read_bytes()).hexdigest()
                     for p in project.rglob('*') if p.is_file()}
        broken = root/'broken output'
        broken.symlink_to(root/'missing output')
        for output in (project, broken):
            rejected = prepare(output)
            assert rejected.returncode == 1 and not rejected.stdout and not rejected.stderr, rejected
        assert snapshots == {str(p.relative_to(project)):hashlib.sha256(p.read_bytes()).hexdigest()
                             for p in project.rglob('*') if p.is_file()}
        changed = supply/'examples/report/summary.fnl'
        original = changed.read_bytes()
        changed.write_bytes(original+b'\n;; fixture-only changed dependency\n')
        rejected = prepare(root/'rejected changed bytes')
        assert rejected.returncode != 0 and 'FAILED' in rejected.stdout, rejected
        assert not (root/'rejected changed bytes').exists()
        changed.write_bytes(original)
        own_notice = supply/'examples/starter/NOTICE.md'
        saved_notice = root/'saved NOTICE.md'
        own_notice.rename(saved_notice)
        partial = root/'partial output'
        try:
            rejected = prepare(partial)
        finally:
            saved_notice.rename(own_notice)
        assert rejected.returncode != 0 and rejected.stderr, rejected
        assert (partial/'README.md').is_file() and not (partial/'NOTICE.md').exists()
        assert not (partial/'src/main.fnl').exists() and not (partial/'lib').exists()
        mappings = {'examples/report/summary.fnl':'src/report/summary.fnl',
                    'examples/testing/test_tools.fnl':'lib/testing/test_tools.fnl',
                    'examples/testing/summary_tests.fnl':'lib/testing/summary_tests.fnl',
                    'examples/project/src/prepare.fnl':'lib/automation/prepare.fnl',
                    'vendor/FENNEL-LICENSE':'notices/FENNEL-LICENSE',
                    'vendor/argparse/LICENSE':'notices/ARGPARSE-LICENSE',
                    'vendor/lunajson/LICENSE':'notices/LUNAJSON-LICENSE',
                    'vendor/tinytoml/LICENSE':'notices/TINYTOML-LICENSE'}
        for name, digest in manifest.items():
            target = project/mappings.get(name, name)
            assert hashlib.sha256(target.read_bytes()).hexdigest() == digest, name
        expected_vendor = {name.removeprefix('vendor/testmore/') for name in manifest
                           if name.startswith('vendor/testmore/')}
        assert {str(p.relative_to(project/'vendor/testmore')) for p in (project/'vendor/testmore').rglob('*')
                if p.is_file()} == expected_vendor

        def invoke(*args, input=None):
            return record('invoke', subprocess.run([str(copied), *map(str, args)], cwd=caller,
                env=env, input=input, capture_output=True, text=True, timeout=20))

        main = project/'src/main.fnl'
        alias = root/'selected source.fnl'
        alias.symlink_to(main)
        files = {'notes.txt':b'one two\n', '--help':b'x', 'data ; ? café.txt':b'a\x00 b'}
        for name, data in files.items():
            (caller/name).write_bytes(data)
        expected = {'notes.txt':'notes.txt: 8 bytes, 1 lines, 2 words.\n',
                    '--help':'--help: 1 bytes, 1 lines, 1 words.\n',
                    'data ; ? café.txt':'data ; ? café.txt: 4 bytes, 1 lines, 2 words.\n'}
        for name, output in expected.items():
            success(invoke(main, name), output)
        success(invoke(alias, 'notes.txt'), expected['notes.txt'])
        missing = invoke(main, 'missing')
        assert missing.returncode == 1 and not missing.stdout and 'missing' in missing.stderr, missing
        dependency = project/'src/report/summary.fnl'
        original_report = dependency.read_bytes()
        dependency.write_text('(error :REPORT_EVALUATED)')
        for args in [(), ('notes.txt','extra')]:
            bad = invoke(main, *args)
            assert bad.returncode == 1 and not bad.stdout and 'Usage: textstats FILE' in bad.stderr, bad
            assert 'REPORT_EVALUATED' not in bad.stderr, bad
        success(invoke('--check', main), '')
        compiled = invoke('--compile', main)
        assert compiled.returncode == 0 and compiled.stdout and not compiled.stderr, compiled
        dependency.write_bytes(original_report)

        # A fixture-owned TOML host supplies roots for direct ordinary calls.
        # Keep direct source-case coverage independent of project task dispatch.
        host = project/'host-probe.toml'
        host.write_text('version = 1\npaths = ["src","tests","lib","vendor/testmore/compat"]\n')
        exercise = '''local tool=require('textstats')
local cases=require('textstats_tests').cases(tool.count)
local workspace=require('testing.test_tools')[arg[1]](cases)
print('SOURCE_CASES',#cases,workspace.stats().failed)
return workspace'''
        cases_path = project/'tests/textstats_tests.fnl'
        original_cases = cases_path.read_text()
        value = 'after: 4 bytes, 1 lines, 7 words.'
        assert original_cases.count(value) == 1
        cases_path.write_text(original_cases.replace(value, 'after: 4 bytes, 1 lines, 99 words.'))
        success(invoke('--project',host,'--language','lua','-e',exercise,'check'), 'SOURCE_CASES\t7\t1\n')
        failed = invoke('--project',host,'--language','lua','-e',exercise,'run')
        assert failed.returncode == 1 and not failed.stdout and '1 failed' in failed.stderr, failed
        cases_path.write_text(original_cases)
        success(invoke('--project',host,'--language','lua','-e',exercise,'run'),
                'Checked 7 of 7 case(s), 0 failed, 12 assertion(s).\nSOURCE_CASES\t7\t0\n')
        engine = project/'vendor/testmore/compat/Test/Builder.lua'
        original_engine = engine.read_bytes()
        engine.write_text("error('ENGINE_EVALUATED',0)")
        success(invoke('--project',host,'--language','lua','-e','''
local t=require('textstats');local factory=require('textstats_tests')
assert(#factory.cases(t.count)==7 and package.loaded['Test.Builder']==nil)
assert(repl.help(t.count).text:find('original mutable row',1,true))
print('INERT_SOURCE_CASES_OK')'''), 'INERT_SOURCE_CASES_OK\n')
        engine.write_bytes(original_engine)

        read_fd, write_fd = os.pipe()
        os.close(read_fd)
        try:
            closed = subprocess.run([str(copied),str(main),'notes.txt'], cwd=caller, env=env,
                                    stdout=write_fd, stderr=subprocess.PIPE, timeout=20)
        finally:
            os.close(write_fd)
        assert closed.returncode == 1 and b'Broken pipe' in closed.stderr and b'panicked' not in closed.stderr, closed

        def reject_output():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (0,0))

        with (caller/'limited-output').open('wb') as output:
            failed = subprocess.run([str(copied),str(main),'notes.txt'], cwd=caller, env=env,
                                    stdout=output, stderr=subprocess.PIPE, timeout=20,
                                    preexec_fn=reject_output)
        assert failed.returncode == 1 and failed.stderr and b'panicked' not in failed.stderr, failed
        success(invoke('--no-init','--no-history','-i',main,'notes.txt',
                       input='(values script-results.n (= workspace (. script-results 1)))\n,exit\n'),
                expected['notes.txt']+'1\ttrue\n')
        (caller/'signal.lua').write_text('''
local summary=require('report.summary');local original=summary.count
summary.count=function()
  starter_prior=true;assert(io.stdout:write('SOURCE_COUNT_READY\\n'));assert(io.stdout:flush())
  while true do end
end
local ok,err=pcall(require('textstats').count,'x','label')
summary.count=original
if not ok then error(err,0) end
error('INTERRUPTION_DID_NOT_STOP')
''')
        shell = Shell('--no-history','--color','never','-i',str(alias),'notes.txt',
                      executable=copied,cwd=caller,env=env)
        try:
            shell.expect(expected['notes.txt'].replace('\n','\r\n'));shell.expect('fnl[1]> ')
            ask(shell,'(= workspace (. script-results 1))','true\r\n')
            ask(shell,'(set workspace.words 7)','nil\r\n')
            shell.send('(workspace.descr\t)\r');shell.expect('"notes.txt: 8 bytes, 1 lines, 7 words."');shell.expect(']> ')
            ask(shell,'(h workspace.describe)',"original row's current fields")
            ask(shell,'(s workspace.describe)','(fn describe []')
            ask(shell,'(i workspace)','Keys:')
            shell.send('(dofile "signal.lua")\r');shell.expect('\r\nSOURCE_COUNT_READY\r\n')
            shell.send('\x03');shell.expect('Evaluation interrupted.');shell.expect(']> ')
            ask(shell,'(values (. _G :starter_prior) workspace.words)','true\t7\r\n')
            ask(shell,'(. ((. (require :textstats) :count) "a" "again") :words)','1\r\n')
            shell.close()
        finally:
            shell.cleanup()
        records.append({'signal_transcript':shell.transcript.decode(errors='replace')})
    if destination:
        Path(destination).write_text(json.dumps(records,indent=2)+'\n')
    print('Starter source passed: exact frozen copy recipe, caller/literal paths, real Fennel failure/correction, lazy imports, checked native output, live helpers and SIGINT recovery')


if __name__ == '__main__':
    check()
