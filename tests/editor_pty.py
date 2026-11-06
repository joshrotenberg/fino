"""External-editor round trips through a real Unix PTY, using local fixtures."""
import json
import os
from pathlib import Path
import select
import shlex
import shutil
import tempfile

from terminal_pty import ROOT, Shell


FIXTURE = r'''#!/usr/bin/env python3
import json, os, signal, sys, termios, tty
from pathlib import Path
root = Path(sys.argv[1])
draft = Path(sys.argv[-1])
settings = json.loads((root / 'settings.json').read_text())
(root / 'invocation.json').write_text(json.dumps({
    'pid': os.getpid(), 'path': str(draft), 'seed': draft.read_text(), 'args': sys.argv[2:-1]
}))
if 'source' in settings:
    # Real editors commonly replace the file instead of changing its open inode.
    replacement = draft.with_suffix('.replacement')
    replacement.write_text(settings['source'])
    replacement.replace(draft)
if settings.get('invalid_utf8'):
    draft.write_bytes(b'\xffinvalid')
if settings.get('wait'):
    tty.setcbreak(0, termios.TCSANOW)
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    print('EDITOR_WAIT', flush=True)
    os.read(0, 1)
if settings.get('leave_cbreak'):
    tty.setcbreak(0, termios.TCSANOW)
print('EDITOR_FINISHED', flush=True)
sys.exit(settings.get('exit', 0))
'''


def reaped(root):
    pid = json.loads((root / 'invocation.json').read_text())['pid']
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return
    raise AssertionError(f'editor child {pid} was not reaped')


def check():
    with tempfile.TemporaryDirectory(prefix='fennel editor ') as tmp:
        root = Path(tmp)
        fixture = root / 'editor with spaces'
        fixture.write_text(FIXTURE)
        fixture.chmod(0o755)
        command = shlex.join([str(fixture), str(root), 'two words']) + ' ; touch ' + shlex.quote(str(root / 'unexpected-shell'))
        env = {'VISUAL': command, 'EDITOR': '/no/editor-should-run', 'TMPDIR': str(root)}

        def settings(**data):
            (root / 'settings.json').write_text(json.dumps(data))

        def invocation():
            return json.loads((root / 'invocation.json').read_text())

        def draft_path():
            return Path(invocation()['path'])

        def ready(shell, source, command=',edit'):
            settings(source=source, leave_cbreak=True)
            shell.send(command + '\r')
            shell.expect('EDITOR_FINISHED')
            shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
            reaped(root)
            assert invocation()['args'] == ['two words', ';', 'touch', str(root / 'unexpected-shell')]
            assert not (root / 'unexpected-shell').exists()
            return draft_path()

        shell = Shell('--no-history', '--color', 'never', env=env)
        try:
            shell.expect('fnl[1]> ')
            shell.send(',edit last\r')
            shell.expect('no previous input')
            shell.expect('fnl[1]> ')
            shell.send(',edit draft\r')
            shell.expect('no saved draft')
            shell.expect('fnl[1]> ')
            shell.send('(local kept {:answer 21})\r')
            shell.expect('fnl[2]> ')
            shell.send('(macro twice [x] `(+ ,x ,x))\r')
            shell.expect('fnl[3]> ')
            path = ready(shell, '(do\n  (set kept.answer 22)\n  (twice kept.answer))\n')
            assert invocation()['seed'] == ''
            shell.expect('fnl[3]> ')
            # Saving a file never evaluates it. Ctrl-C keeps the last saved draft.
            shell.send('\x03')
            shell.expect('Input cleared.')
            shell.expect('Draft saved: ')
            shell.expect('fnl[3]> ')
            assert path.read_text().startswith('(do\n')
            shell.send('kept.answer\r')
            shell.expect('\r\n21\r\n')
            shell.expect('fnl[4]> ')
            # An unchanged recovered file is still reviewed before submission.
            settings()
            shell.send(',edit draft\r')
            shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
            shell.expect('fnl[4]> ')
            shell.send('\r')
            shell.expect('\r\n44\r\n')
            shell.expect('fnl[5]> ')
            reaped(root)
            assert not path.exists(), 'successful draft was not cleaned up'
            # Last input is the whole accepted source, excluding editor commands.
            settings()
            shell.send(',edit last\r')
            shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
            shell.expect('fnl[5]> ')
            assert invocation()['seed'].startswith('(do\n')
            shell.send('\x03')
            shell.expect('fnl[5]> ')
            # Errors retain the exact saved source and keep the session usable.
            path = ready(shell, '(do\n (set kept.answer 23)\n (error :editor-broke))\n')
            shell.expect('fnl[5]> ')
            shell.send('\r')
            shell.expect('Runtime error: editor-broke')
            shell.expect('3 |  (error :editor-broke))')
            shell.expect('Draft saved: ')
            shell.expect('fnl[5]> ')
            assert path.read_text().endswith('(error :editor-broke))')
            shell.send('(twice kept.answer)\r')
            shell.expect('\r\n46\r\n')
            shell.expect('fnl[6]> ')
            path = ready(shell, '(+ 20 missing-editor-name)\n', ',edit draft')
            shell.expect('fnl[6]> ')
            shell.send('\r')
            shell.expect('Compile error: unknown identifier: missing-editor-name')
            shell.expect('Draft saved: ')
            shell.expect('fnl[6]> ')
            assert path.exists()
            # Partial output from a failed editor must not be submitted.
            settings(source='(set kept.answer 999)\n', exit=7, leave_cbreak=True)
            shell.send(',edit\r')
            shell.expect('Editor ended with')
            shell.expect('Draft saved: ')
            shell.expect('fnl[6]> ')
            path = draft_path()
            assert path.read_text() == '(set kept.answer 999)\n'
            reaped(root)
            shell.send('kept.answer\r')
            shell.expect('\r\n23\r\n')
            shell.expect('fnl[7]> ')
            # Ctrl-C reaches the editor child, which intentionally leaves cbreak.
            settings(source='(twice kept.answer)\n', wait=True)
            shell.send(',edit draft\r')
            shell.expect('EDITOR_WAIT')
            shell.send('\x03')
            shell.expect('nothing submitted.')
            shell.expect('fnl[7]> ')
            reaped(root)
            assert path.read_text() == '(twice kept.answer)\n'
            # Fix and submit the same file; inline edits are saved before eval.
            ready(shell, '(twice kept.answer)\n', ',edit draft')
            shell.expect('fnl[7]> ')
            shell.send(' ')  # preserve a simple inline edit in the submitted source
            shell.send('\r')
            shell.expect('\r\n46\r\n')
            shell.expect('fnl[8]> ')
            assert not path.exists()
            settings()  # unchanged empty fresh file: ordinary quit-without-writing
            shell.send(',edit\r')
            shell.expect('Empty draft; nothing submitted.')
            shell.expect('fnl[8]> ')
            assert not draft_path().exists()
            # Invalid UTF-8 is recoverable with the exact file retained.
            settings(invalid_utf8=True)
            shell.send(',edit\r')
            shell.expect('Editor: ')
            shell.expect('Draft saved: ')
            shell.expect('fnl[8]> ')
            assert draft_path().read_bytes() == b'\xffinvalid'
            shell.send('(+ kep\t.answer 19)\r')
            shell.expect('\r\n42\r\n')
            shell.expect('fnl[9]> ')
            shell.close()
            assert draft_path().exists(), 'failed draft did not survive process exit'
        finally:
            shell.cleanup()

        # VISUAL precedence, blank VISUAL fallback, and recoverable bad commands.
        for variables in [dict(VISUAL='', EDITOR=command),
                          dict(VISUAL="'unterminated", EDITOR=command),
                          dict(VISUAL=shlex.quote(str(root / 'missing editor')), EDITOR=command)]:
            settings(source='42\n')
            shell = Shell('--no-history', '--color', 'never', env={**env, **variables})
            try:
                shell.expect('fnl[1]> ')
                shell.send(',edit\r')
                if not variables['VISUAL']:
                    shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
                    shell.expect('fnl[1]> ')
                    shell.send('\r')
                    shell.expect('\r\n42\r\n')
                    shell.expect('fnl[2]> ')
                else:
                    shell.expect('Editor: ')
                    shell.expect('Draft saved: ')
                    shell.expect('fnl[1]> ')
                    shell.send('42\r')
                    shell.expect('\r\n42\r\n')
                    shell.expect('fnl[2]> ')
                shell.close()
            finally:
                shell.cleanup()

        # Rust objects stay live; output waits for the editor then redraws drafts.
        settings(source='(counter:increment 42)\n')
        shell = Shell(executable=ROOT / 'target/debug/examples/objects', env=env)
        try:
            shell.expect('fnl[1]> ')
            shell.send(',edi\t\r')
            shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
            shell.expect('fnl[1]> ')
            shell.send('\r')
            shell.expect('\r\n42\r\n')
            shell.expect('fnl[2]> ')
            shell.send('(i counter)\r')
            shell.expect('{:value 42}')
            shell.expect('fnl[3]> ')
            shell.close()
        finally:
            shell.cleanup()

        # A returned incomplete form remains an editable buffer rather than
        # entering the evaluator; the ordinary validator waits for its closing form.
        settings(source='(+ 20\n')
        shell = Shell('--no-history', '--color', 'never', env=env)
        try:
            shell.expect('fnl[1]> ')
            shell.send(',edit\r')
            shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
            shell.expect('fnl[1]> ')
            shell.send('\r')
            shell.send(' 22)\r')
            shell.expect('\r\n42\r\n')
            shell.expect('fnl[2]> ')
            shell.close()
        finally:
            shell.cleanup()

        # Use the installed Vim in addition to deterministic editor fixtures.
        vi = shutil.which('vim')
        if vi:
            shell = Shell('--no-history', '--color', 'never', env={
                **env, 'VISUAL': shlex.join([vi, '-u', 'NONE', '-n', '-i', 'NONE'])})
            try:
                shell.expect('fnl[1]> ')
                shell.send(',edit\r')
                shell.expect('Editing draft: ')
                shell.expect('\x1b[2J')
                # A long temporary pathname can trigger Vim's startup hit-enter
                # prompt; Enter is harmless in an empty buffer otherwise.
                shell.send('\r')
                shell.expect('~')
                shell.send('i(+ 20 22)\x1b:wq\r')
                shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
                shell.expect('fnl[1]> ')
                shell.send('\r')
                shell.expect('\r\n42\r\n')
                shell.expect('fnl[2]> ')
                shell.close()
            finally:
                shell.cleanup()
        else:
            print('System Vim check skipped: not installed; fixture checks still run')
        settings(source='(+ 20 22)\n', wait=True)
        shell = Shell(executable=ROOT / 'target/debug/examples/live', env=env)
        try:
            shell.expect('fnl[1]> ')
            shell.send(',edit\r')
            shell.expect('EDITOR_WAIT')
            assert not select.select([shell.fd], [], [], 0.7)[0], shell.transcript
            assert b'[heartbeat]' not in shell.pending, shell.pending
            shell.send('q')
            shell.expect('Draft ready: Enter submits; Ctrl-C cancels')
            shell.expect('fnl[1]> ')
            shell.expect('[heartbeat]')
            shell.send('\r')
            shell.expect('42')
            shell.expect('fnl[2]> ')
            shell.close()
        finally:
            shell.cleanup()
    print('Editor checks passed: explicit review, live scope/macros/objects, last/draft reuse, failures/Ctrl-C, diagnostics, argv, terminal restoration, background output')


if __name__ == '__main__':
    check()
