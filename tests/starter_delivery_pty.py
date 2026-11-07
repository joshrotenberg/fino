"""Separate copied source project and isolated, relocated eight-file Lua command."""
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

RUNTIME = ('main.lua', 'textstats.lua', 'report/summary.lua', 'notices/NOTICE.md',
           'notices/FENNEL-LICENSE', 'notices/ARGPARSE-LICENSE',
           'notices/LUNAJSON-LICENSE', 'notices/TINYTOML-LICENSE')
MAPPING = {'examples/report/summary.fnl': 'src/report/summary.fnl',
           'examples/testing/test_tools.fnl': 'lib/testing/test_tools.fnl',
           'examples/testing/summary_tests.fnl': 'lib/testing/summary_tests.fnl',
           'examples/project/src/prepare.fnl': 'lib/automation/prepare.fnl',
           'vendor/FENNEL-LICENSE': 'notices/FENNEL-LICENSE',
           'vendor/argparse/LICENSE': 'notices/ARGPARSE-LICENSE',
           'vendor/lunajson/LICENSE': 'notices/LUNAJSON-LICENSE',
           'vendor/tinytoml/LICENSE': 'notices/TINYTOML-LICENSE'}


def check():
    lua = shutil.which('lua')
    assert lua, 'ordinary Lua is required for starter delivery acceptance'
    assert EXE.is_file() and (ROOT/'target/debug/examples/embed').is_file(), (
        'build Fino and its public host first with cargo build --offline --locked --all-targets')
    observations = []
    versions = []
    evidence = os.environ.get('FINO_STARTER_DELIVERY_EVIDENCE')
    readme = (ROOT/'examples/starter/README.md').read_text()

    def block(tag):
        return re.search(r'<!-- fino-starter:'+tag+r' -->\s*```sh\n(.*?)\n```', readme, re.S).group(1)

    with tempfile.TemporaryDirectory(prefix='fino starter delivery café ') as tmp:
        root = Path(tmp)
        caller = root/'caller';caller.mkdir()
        source, runtime = root/'source ; ? café', root/'runtime'
        copied = root/'copied-fino';shutil.copy2(EXE, copied)
        host = root/'public-host';shutil.copy2(ROOT/'target/debug/examples/embed', host)
        assert copied.read_bytes() == EXE.read_bytes()
        env = dict(os.environ, TERM='xterm-256color', LC_ALL='C')
        for key in list(env):
            if key.startswith(('LUA_INIT', 'LUA_PATH', 'LUA_CPATH')):
                del env[key]
        for key in ('LUA_PATH', 'LUA_PATH_5_4', 'LUA_PATH_5_5', 'LUA_CPATH',
                    'LUA_CPATH_5_4', 'LUA_CPATH_5_5', 'FENNEL_PATH', 'FENNEL_MACRO_PATH'):
            env[key] = '/missing-starter-delivery/?.lua'
        env.update(FINO_SOURCE=str(ROOT), FINO_BINARY=str(copied), FINO_STARTER_OUT=str(source),
                   FINO_STARTER_RUNTIME_OUT=str(runtime), LUA_BINARY=lua)
        (caller/'notes.txt').write_text('one two\n')
        (caller/'binary ; ? café').write_bytes(b'\0a\xff\n')
        (caller/'--help').write_text('one')
        (caller/'.repl.fnl').write_text('(error :STARTUP_RAN)')
        for name in ('textstats.lua', 'textstats.fnl'):
            (caller/name).write_text("error('AMBIENT_CALLER_MODULE')")

        def record(kind, result):
            observations.append({'kind':kind, 'status':result.returncode,
                                 'stdout':result.stdout, 'stderr':result.stderr})
            if evidence:
                Path(evidence).write_text(json.dumps(observations, indent=2)+'\n')
            return result

        def shell(tag, environment=env):
            return record(tag, subprocess.run(['/bin/sh', '-c', block(tag)], cwd=caller,
                env=environment, capture_output=True, text=True, timeout=35))

        def invoke(executable, *args, environment=env, input=None):
            return record('invoke', subprocess.run([str(executable), *map(str, args)], cwd=caller,
                env=environment, input=input, capture_output=True, text=True, timeout=25))

        prepared = shell('stage')
        assert prepared.returncode == 0 and not prepared.stderr and prepared.stdout.count(': OK') == 18, prepared
        supplied = {str(p.relative_to(source)):hashlib.sha256(p.read_bytes()).hexdigest()
                    for p in source.rglob('*') if p.is_file()}
        assert len(supplied) == 26, supplied
        for line in (source/'dependencies.sha256').read_text().splitlines():
            digest, name = line.split('  ', 1)
            assert supplied[MAPPING.get(name,name)] == digest, name
        # The selected source project is a separate complete deliverable.
        archive = root/'relocated source project \\ literal'
        shutil.copytree(source, archive)
        assert supplied == {str(p.relative_to(archive)):hashlib.sha256(p.read_bytes()).hexdigest()
                            for p in archive.rglob('*') if p.is_file()}
        archived_query=invoke(copied, '--project', archive, '--tasks')
        source_query=invoke(copied, '--project', source, '--tasks')
        assert archived_query.returncode==source_query.returncode==0 and not archived_query.stderr and not source_query.stderr
        assert archived_query.stdout.splitlines()[1:]==source_query.stdout.splitlines()[1:]
        assert archived_query.stdout.startswith('Project: '+str((archive/'fino.fnl').resolve())+'\n')
        # Real copied source tests fail, then pass after correcting only a temporary assertion.
        suite = source/'tests/textstats_tests.fnl';original = suite.read_text()
        expected = 'after: 4 bytes, 1 lines, 7 words.'
        assert original.count(expected) == 1
        try:
            suite.write_text(original.replace(expected, expected.replace('7 words', '99 words')))
            failed = invoke(copied, '--project', source, '--task', 'test')
            assert failed.returncode == 1 and not failed.stdout and '1 failed' in failed.stderr, failed
        finally:
            suite.write_text(original)
        assert supplied == {name:hashlib.sha256((source/name).read_bytes()).hexdigest() for name in supplied}
        success(invoke(copied, '--project', source, '--task', 'test'),
                'Checked 7 of 7 case(s), 0 failed, 12 assertion(s).\n')
        success(shell('verify-task'), f'Verified 3 of 3 workflow(s) for ROOT {source} with current-vm tests.\n')
        built = source/'target/textstats'
        assert {str(p.relative_to(built)) for p in built.rglob('*') if p.is_file()} == set(RUNTIME)
        success(shell('runtime-stage'), '')
        staged = {name:hashlib.sha256((runtime/name).read_bytes()).hexdigest() for name in RUNTIME}
        assert {str(p.relative_to(runtime)) for p in runtime.rglob('*') if p.is_file()} == set(RUNTIME)
        broken = root/'broken destination';broken.symlink_to(root/'absent')
        for destination in (runtime, broken):
            failed = shell('runtime-stage', dict(env, FINO_STARTER_RUNTIME_OUT=str(destination)))
            assert failed.returncode == 1 and not failed.stdout and not failed.stderr, failed
        assert broken.is_symlink() and not broken.exists()
        absent_parent=root/'absent parent'
        failed=shell('runtime-stage', dict(env,FINO_STARTER_RUNTIME_OUT=str(absent_parent/'runtime')))
        assert failed.returncode==1 and failed.stderr and not absent_parent.exists(),failed
        missing = built/'report/summary.lua';saved = missing.read_bytes();missing.unlink()
        try:
            untouched = root/'unused runtime'
            failed = shell('runtime-stage', dict(env, FINO_STARTER_RUNTIME_OUT=str(untouched)))
            assert failed.returncode == 1 and not untouched.exists(), failed
        finally:
            missing.write_bytes(saved)
        copy_tools=root/'copy-tools';copy_tools.mkdir()
        copy_tool=copy_tools/'cp'
        copy_tool.write_text('#!/bin/sh\ncase "$1" in */textstats.lua) exit 9;; esac\nexec /bin/cp "$@"\n')
        copy_tool.chmod(0o755)
        partial=root/'partial runtime'
        failed=shell('runtime-stage', dict(env,FINO_STARTER_RUNTIME_OUT=str(partial),
                     PATH=str(copy_tools)+os.pathsep+env.get('PATH','')))
        assert failed.returncode==9 and (partial/'main.lua').is_file() and not (partial/'textstats.lua').exists(),failed
        assert not (partial/'notices/NOTICE.md').exists()
        assert staged == {name:hashlib.sha256((runtime/name).read_bytes()).hexdigest() for name in RUNTIME}
        relocated = root/'relocated runtime ; ? café';runtime.rename(relocated)
        lookup = root/'modules';lookup.symlink_to(relocated, target_is_directory=True)
        # Remove only the temporary build-source tree, never ROOT or the separate source deliverable.
        shutil.rmtree(source)
        assert not source.exists() and not list(relocated.rglob('*.fnl'))
        assert supplied == {str(p.relative_to(archive)):hashlib.sha256(p.read_bytes()).hexdigest()
                            for p in archive.rglob('*') if p.is_file()}
        for name in RUNTIME[3:]:
            source_name = 'NOTICE.md' if name.endswith('/NOTICE.md') else name
            assert (relocated/name).read_bytes() == (archive/source_name).read_bytes()
        manifest = json.loads((archive/'vendor/testmore/compat/manifest.json').read_text())
        for name, key in [('Test/Builder.lua','derived_sha256'),('host-streams.patch','patch_sha256')]:
            assert hashlib.sha256((archive/'vendor/testmore/compat'/name).read_bytes()).hexdigest() == manifest[key]
        portable = dict(env, FINO_STARTER_RUNTIME_OUT=str(relocated), FINO_RUNTIME_MODULES=str(lookup))
        for key in ('LUA_PATH', 'LUA_PATH_5_4', 'LUA_PATH_5_5'):
            portable[key] = str(lookup/'?.lua')
        for key in ('LUA_CPATH', 'LUA_CPATH_5_4', 'LUA_CPATH_5_5'):
            portable[key] = ''
        success(shell('runtime-run', portable), 'notes.txt: 8 bytes, 1 lines, 2 words.\n'*2)
        fixtures = root/'fixtures';fixtures.mkdir()
        fixture = fixtures/'exercise.lua';shutil.copy2(ROOT/'tests/fixtures/starter_delivery.lua', fixture)
        for executable in (copied, lua):
            result = invoke(executable, fixture, environment=portable)
            assert result.returncode == 0 and not result.stderr, result
            observed=re.fullmatch(r'STARTER_DELIVERY_OK (Lua 5\.\d+)\n',result.stdout)
            assert observed,result
            versions.append(observed.group(1))
            success(invoke(executable, relocated/'main.lua', '--help', environment=portable),
                    '--help: 3 bytes, 1 lines, 1 words.\n')
            for args in [(), ('notes.txt','extra'), ('',), ('missing-file',)]:
                failed = invoke(executable, relocated/'main.lua', *args, environment=portable)
                assert failed.returncode == 1 and not failed.stdout and failed.stderr, failed
        inspect = '(values script-results.n (= workspace (. script-results 1)) workspace.words)\n,exit\n'
        success(invoke(copied, '--no-init', '--no-history', '-i', relocated/'main.lua', 'notes.txt',
                       environment=portable, input=inspect),
                'notes.txt: 8 bytes, 1 lines, 2 words.\n1\ttrue\t2\n')
        success(invoke(host, relocated/'main.lua', 'notes.txt', environment=portable, input=inspect),
                'notes.txt: 8 bytes, 1 lines, 2 words.\n1\ttrue\t2\n')
        read_fd, write_fd = os.pipe();os.close(read_fd)
        try:
            failed = subprocess.run([str(copied), '--no-init', str(relocated/'main.lua'), 'notes.txt'],
                cwd=caller, env=portable, stdout=write_fd, stderr=subprocess.PIPE, timeout=20)
        finally:
            os.close(write_fd)
        assert failed.returncode == 1 and b'Broken pipe' in failed.stderr and b'panicked' not in failed.stderr, failed
        observations.append({'compiled_closed_reader':failed.returncode,'stderr':failed.stderr.decode(errors='replace')})
        def reject_output():
            signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
            resource.setrlimit(resource.RLIMIT_FSIZE, (0,0))
        with (caller/'limited-output').open('wb') as output:
            failed = subprocess.run([str(copied), '--no-init', str(relocated/'main.lua'), 'notes.txt'],
                cwd=caller, env=portable, stdout=output, stderr=subprocess.PIPE, timeout=20, preexec_fn=reject_output)
        assert failed.returncode == 1 and failed.stderr and b'panicked' not in failed.stderr, failed
        (caller/'signal.lua').write_text('''
local s=require('report.summary');local original=s.count
s.count=function() delivery_prior=true
 assert(io.stdout:write('COMPILED_COUNT_READY\\n'));assert(io.stdout:flush());while true do end
end
local ok,err=pcall(require('textstats').count,'one two','label');s.count=original
if not ok then error(err,0) end
error('INTERRUPTION_DID_NOT_STOP')
''')
        terminal = Shell('--no-history', '--color', 'never', '-i', str(relocated/'main.lua'), 'notes.txt',
                         executable=copied, cwd=caller, env=portable)
        try:
            terminal.expect('notes.txt: 8 bytes, 1 lines, 2 words.');terminal.expect('fnl[1]> ')
            ask(terminal, '(values (= workspace (. script-results 1)) workspace.words)', 'true\t2\r\n')
            ask(terminal, '(set workspace.words 7)', 'nil\r\n')
            terminal.send('(workspace.descr\t)\r');terminal.expect('notes.txt: 8 bytes, 1 lines, 7 words.');terminal.expect(']> ')
            ask(terminal, '(h workspace.describe)', '#<undocumented>')
            ask(terminal, '(s workspace.describe)', 'string.format')
            ask(terminal, '(i workspace)', 'Keys:')
            terminal.send('(dofile "signal.lua")\r');terminal.expect('COMPILED_COUNT_READY\r\n')
            terminal.send('\x03');terminal.expect('Evaluation interrupted.');terminal.expect(']> ')
            ask(terminal, '(values (. _G :delivery_prior) workspace.words)', 'true\t7\r\n')
            ask(terminal, '(. ((. (require :textstats) :count) "one two" "fresh") :words)', '2\r\n')
            terminal.close()
        finally:
            terminal.cleanup()
        observations.append({'compiled_signal_transcript':terminal.transcript.decode(errors='replace'),
                             'runtime_sha256':staged, 'source_project_sha256':supplied})
    if evidence:
        Path(evidence).write_text(json.dumps(observations, indent=2)+'\n')
    print('Starter delivery passed: exact source project/engine evidence, copied verify, relocated eight-file runtime in '+', '.join(versions)+', live rows/errors/output, public embedding and compiled SIGINT recovery')


if __name__ == '__main__':
    check()
