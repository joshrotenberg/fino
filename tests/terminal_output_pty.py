"""Real plain-terminal stdout/stderr failures keep status, effects and host ownership."""
import json
import os
from pathlib import Path
import resource
import shutil
import signal
import subprocess
import tempfile

from reporting_pty import success
from terminal_pty import EXE, ROOT


def check():
    assert EXE.is_file() and (ROOT/'target/debug/examples/embed').is_file(), (
        'run cargo build --offline --locked --all-targets first')
    observations = []
    evidence = os.environ.get('FINO_TERMINAL_OUTPUT_EVIDENCE')
    with tempfile.TemporaryDirectory(prefix='fino terminal output café ') as tmp:
        root = Path(tmp)
        copied = root/'fino';shutil.copy2(EXE,copied)
        host = root/'public-host';shutil.copy2(ROOT/'target/debug/examples/embed',host)
        env = dict(os.environ, LC_ALL='C', TERM='xterm-256color')
        (root/'.repl.fnl').write_text('(error :STARTUP_RAN)')

        def record(kind, result):
            observations.append({'kind':kind,'status':result.returncode,
                                 'stdout':result.stdout,'stderr':result.stderr})
            if evidence:
                Path(evidence).write_text(json.dumps(observations,indent=2)+'\n')
            return result

        def invoke(text, *, executable=copied, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                   args=(), limit=False):
            flags=['--no-init','--no-history'] if executable==copied else []
            def reject_file_output():
                signal.signal(signal.SIGXFSZ,signal.SIG_IGN)
                resource.setrlimit(resource.RLIMIT_FSIZE,(0,0))
            return record('invoke',subprocess.run([str(executable),*flags,*args],cwd=root,env=env,
                input=text,text=True,stdout=stdout,stderr=stderr,timeout=15,
                preexec_fn=reject_file_output if limit else None))

        def closed_output(text, **kwargs):
            reader,writer=os.pipe();os.close(reader)
            try:
                return invoke(text,stdout=writer,**kwargs)
            finally:
                os.close(writer)

        success(invoke('1\n2\n3\n'),'1\n2\n3\n')
        diagnosed=invoke('(error "EXPECTED")\n42\n')
        assert diagnosed.returncode==0 and diagnosed.stdout=='42\n' and 'EXPECTED' in diagnosed.stderr,diagnosed
        source='''(do (local f (assert (io.open "prior" :w))) (f:write "before") (f:close) 1)
(do (local f (assert (io.open "later" :w))) (f:close) 2)
'''
        failed=closed_output(source)
        assert failed.returncode==1 and 'Broken pipe' in failed.stderr and 'panicked' not in failed.stderr,failed
        assert (root/'prior').read_text()=='before' and not (root/'later').exists()
        page_source=source.replace('"prior"','"prior-page"').replace('"later"','"later-page"')
        assert page_source.count('(f:close) 1)')==1
        page_source=page_source.replace('(f:close) 1)', '(f:close) (h))')
        failed=closed_output(page_source)
        assert failed.returncode==1 and 'Broken pipe' in failed.stderr and 'panicked' not in failed.stderr,failed
        assert (root/'prior-page').read_text()=='before' and not (root/'later-page').exists()
        for text in ['1\n', '(h)\n']:
            failed=closed_output(text)
            assert failed.returncode==1 and 'Broken pipe' in failed.stderr and 'panicked' not in failed.stderr,failed
        # The same public terminal frontend propagates its error to an embedding owner.
        failed=closed_output('1\n',executable=host)
        assert failed.returncode==1 and 'Broken pipe' in failed.stderr and 'panicked' not in failed.stderr,failed
        reader,writer=os.pipe();os.close(reader)
        try:
            # Recoverable diagnostics remain recoverable even when stderr is disconnected.
            success(invoke(',load missing.fnl\n,edit\n(error "EXPECTED")\n42\n',stderr=writer),'42\n')
            failed=closed_output('1\n',stderr=writer)
            assert failed.returncode==1,failed
        finally:
            os.close(writer)
        for stream in ('stdout','stderr'):
            with (root/('limited-'+stream)).open('w') as output:
                failed=invoke('1\n' if stream=='stdout' else '(error "EXPECTED")\n42\n',
                              **{stream:output},limit=True)
            if stream=='stdout':
                assert failed.returncode==1 and 'File too large' in failed.stderr and 'panicked' not in failed.stderr,failed
            else:
                success(failed,'42\n')
        # Informational CLI output keeps its existing quiet closed-reader policy.
        reader,writer=os.pipe();os.close(reader)
        try:
            info=record('help',subprocess.run([str(copied),'--help'],cwd=root,env=env,
                stdin=subprocess.DEVNULL,stdout=writer,stderr=subprocess.PIPE,text=True,timeout=10))
        finally:
            os.close(writer)
        assert info.returncode==0 and not info.stderr,info
        colored=invoke('1\n',args=('--color','always'))
        success(colored,'\x1b[33m1\x1b[0m\n')
    if evidence:
        Path(evidence).write_text(json.dumps(observations,indent=2)+'\n')
    print('Terminal output passed: connected/closed stdout/stderr, checked native failures, prior effects/later-form cutoff, public embedding and unchanged informational policy')


if __name__=='__main__':
    check()
