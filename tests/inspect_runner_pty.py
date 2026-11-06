"""Real script-to-REPL transitions, stdin EOF, completion and interruption."""
from pathlib import Path
import tempfile

from runner_pty import finished
from terminal_pty import Shell


def ask(shell, source, expected, number):
    shell.send(source + '\r')
    shell.expect(expected)
    shell.expect(f'fnl[{number}]> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fennel inspect ') as tmp:
        root = Path(tmp)
        project = root / 'project'
        project.mkdir()
        module = project / 'tools.fnl'
        module.write_text('''(local data {:answer 40})
(fn describe [] "Read the live answer." data.answer)
{:data data :describe describe}
''')
        script = project / 'task'
        script.write_text('''(local tools (require :tools))
(print :SCRIPT_READY)
(repl.emit :QUEUED_BEFORE_PROMPT)
(values tools false nil)
''')
        init = root / 'init.fnl'
        init.write_text('''(assert (= script-results.n 3))
(local describe workspace.describe)
(print :INIT_AFTER_SCRIPT)
''')
        shell = Shell('--no-history', '--color', 'never', '--init', str(init),
                      '-i', str(script), 'hi', cwd=root)
        try:
            shell.expect('SCRIPT_READY\r\n')
            shell.expect('QUEUED_BEFORE_PROMPT\r\n')
            shell.expect('INIT_AFTER_SCRIPT\r\n')
            shell.expect('fnl[1]> ')
            ask(shell, '(workspace.descr\t)', '\r\n40\r\n', 2)
            ask(shell, '(v 1)', '\r\n40\r\n', 3)
            ask(shell, '(set workspace.data.answer 42)', '\r\nnil\r\n', 4)
            ask(shell, '(describe)', '\r\n42\r\n', 5)
            ask(shell, '(h workspace.describe)', 'Read the live answer.', 6)
            ask(shell, '(s workspace.describe)', '(fn describe []', 7)
            ask(shell, '(i workspace)', ':answer 42', 8)
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n', 9)
            ask(shell, '(values script-results.n (. script-results 2) (. script-results 3))',
                '\r\n3\tfalse\tnil\r\n', 10)
            shell.send('worksp\t\x03')
            shell.expect('Input cleared.')
            shell.expect('fnl[10]> ')
            ask(shell, '(. arg 1)', '\r\n"hi"\r\n', 11)
            shell.close()
        finally:
            shell.cleanup()

        # The program may read stdin before returning. Raw editing is installed
        # only afterward, and inline Lua still enters the Fennel frontend.
        shell = Shell('--no-history', '--color', 'never', '-i', '--language', 'lua',
                      '-e', "print('READ_READY'); return io.read('*l'), false", cwd=root)
        try:
            shell.expect('READ_READY\r\n')
            shell.send('payload\r')
            shell.expect('fnl[1]> ')
            ask(shell, '(values workspace script-results.n)', '\r\n"payload"\t2\r\n', 2)
            shell.close()
        finally:
            shell.cleanup()

        # Canonical Ctrl-D completes source collection; stdin is still the same
        # terminal, so subsequent typed commands reach the REPL after handoff.
        shell = Shell('--no-history', '--color', 'never', '-i', '-', cwd=root, wait_exec=True)
        try:
            shell.send('(values nil false)\r')
            shell.expect('(values nil false)\r\n')
            shell.send('\x04')
            shell.expect('fnl[1]> ')
            ask(shell, '(values workspace script-results.n (. script-results 2))',
                '\r\nnil\t2\tfalse\r\n', 2)
            shell.close()
        finally:
            shell.cleanup()

        # No successful script return means no prompt, even when -i is set.
        for source, expected, status in [
            ('(print :RUNNING) (error :STOP)', 'STOP', 1),
            ('(print :RUNNING) (while true)', 'evaluation interrupted', 130),
        ]:
            shell = Shell('-i', '-e', source, cwd=root, wait_exec=True)
            try:
                shell.expect('RUNNING\r\n')
                if status == 130:
                    shell.send('\x03')
                shell.expect(expected)
                finished(shell, status)
            finally:
                shell.cleanup()
    print('Inspect runner PTY checks passed: live returns, completion/help/source/inspection, startup, result numbering, script/program stdin handoff, failures and SIGINT')


if __name__ == '__main__':
    check()
