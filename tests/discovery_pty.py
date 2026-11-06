"""Source/discovery acceptance checks in actual Unix PTYs."""
from pathlib import Path
import re
import tempfile

from terminal_pty import ROOT, Shell


def prompt(shell):
    shell.expect(']> ')
    return int(re.findall(rb'fnl\[(\d+)\]>', shell.transcript)[-1])


def ask(shell, source, expected):
    shell.send(source + '\r')
    shell.expect(expected)
    return prompt(shell)


def check():
    with tempfile.TemporaryDirectory(prefix='fennel discovery ') as tmp:
        root = Path(tmp)
        init = root / 'café tools.fnl'
        init.write_text('; startup toolkit\n(fn café [x]\n "Needle helper."\n (+ x 1))\n(local alias café)\n')
        shell = Shell('--color', 'never', '--no-history', '--init', str(init), cwd=root, env={'PAGER': ''})
        try:
            prompt(shell)
            before = ask(shell, '(s café)', '4 |  (+ x 1))')
            after = ask(shell, ',find alias', '4 |  (+ x 1))')
            assert before == after, ',find consumed a result number'
            ask(shell, '(repl.search "NEEDLE")', 'café [function]')
            ask(shell, '(page (s alias))', '4 |  (+ x 1))')
            ask(shell, '(local box {:value alias})', '\r\nnil\r\n')
            ask(shell, ',find box.value', '4 |  (+ x 1))')
            ask(shell, '(s print)', 'Native binding; no language source.')
            ask(shell, ',find when', 'Use ,doc FORM')
            ask(shell, ',find (error :MUST_NOT_RUN)', 'expressions are not evaluated')
            ask(shell, ',doc when', '(when ')

            module = root / 'versioned.fnl'
            module.write_text('{:work (fn [] "Version one." :ORIGINAL_SOURCE)}')
            ask(shell, '(local old (require :versioned))', '\r\nnil\r\n')
            ask(shell, '(s old.work)', 'ORIGINAL_SOURCE')
            module.write_text('; moved\n\n{:work (fn [] "Version two." :NEW_SOURCE)}')
            ask(shell, '(local new (repl.reload :versioned))', '\r\nnil\r\n')
            ask(shell, '(s new.work)', 'NEW_SOURCE')
            module.unlink()
            ask(shell, '(s old.work)', 'ORIGINAL_SOURCE')
            ask(shell, '(s new.work)', 'NEW_SOURCE')
            ask(shell, '(repl.search "Version one")', 'Version one.')
            # One submitted line can compile enough forms to evict the source,
            # while the same live function binding remains callable.
            shell.send(' '.join(['42'] * 130) + '\r')
            shell.expect('\r\n' + '42\r\n' * 130)
            prompt(shell)
            ask(shell, '(s café)', 'Source expired from the 128-chunk registry.')
            ask(shell, '(café 41)', '\r\n42\r\n')
            shell.close()
        finally:
            shell.cleanup()

        shell = Shell('--color', 'never', '--no-history', executable=ROOT / 'target/debug/examples/objects')
        try:
            prompt(shell)
            ask(shell, '(local café counter)', '\r\nnil\r\n')
            ask(shell, ',find café:increment', 'Rust member; no language source.')
            ask(shell, '(s counter :value)', 'Rust member; no language source.')
            ask(shell, '(repl.search "counter")', 'Counter:increment [Rust method]')
            ask(shell, '(counter:increment 42)', '\r\n42\r\n')
            shell.close()
        finally:
            shell.cleanup()
    print('Discovery checks passed: Unicode/aliases, startup/file snapshots, raw find, macro distinction, doc search, paging, expiration, native objects')


if __name__ == '__main__':
    check()
