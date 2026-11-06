"""Script-local modules from another cwd, through real exec and embedded PTYs."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell


def ask(shell, source, expected):
    shell.send(source + '\r')
    shell.expect(expected)
    shell.expect(']> ')


def check():
    with tempfile.TemporaryDirectory(prefix='fennel resolution ') as tmp:
        root = Path(tmp)
        project = root / 'nearby ; ? café'
        caller = root / 'caller'
        binaries = root / 'bin'
        project.mkdir()
        caller.mkdir()
        binaries.mkdir()
        shutil.copy2(EXE, binaries / 'fino')
        env = dict(os.environ, PATH=str(binaries) + os.pathsep + os.environ['PATH'])
        for language in ['fnl', 'lua']:
            result = subprocess.run([str(EXE), str(ROOT / f'examples/hello.{language}'), 'Ada'],
                                    cwd=caller, text=True, capture_output=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert 'Ada' in result.stdout, result
        (caller / 'helper.lua').write_text("return {say=function() return 'WRONG_CALLER' end}")
        helper = project / 'helper.fnl'
        helper.write_text('{:say (fn [] "A script-local greeting." :LOCAL)}')
        (project / 'lazy.fnl').write_text(':LAZY_MUST_NOT_LEAK')
        for name, source in [
            ('task', '#!/usr/bin/env fino\n(local h (require :helper)) (print (h.say)) h'),
            ('lua-task', '#!/usr/bin/env -S fino --language lua\nlocal h=require("helper"); print(h.say()); return h'),
        ]:
            script = project / name
            script.write_text(source)
            script.chmod(0o755)
            result = subprocess.run([str(script)], cwd=caller, env=env, text=True,
                                    capture_output=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout == 'LOCAL\n', result
        link = caller / 'linked-task'
        link.symlink_to(project / 'task')
        result = subprocess.run([str(link)], cwd=caller, env=env, text=True,
                                capture_output=True, timeout=10)
        assert result.returncode == 0 and result.stdout == 'LOCAL\n' and not result.stderr, result

        # The embedding frontend sees the same live module docs/source. The
        # scoped file root has ended; cache hits work, uncached imports use cwd.
        shell = Shell(str(project / 'task'), executable=ROOT / 'target/debug/examples/embed',
                      repl_flags=False, cwd=caller, env={'NO_COLOR': '1', 'PAGER': ''})
        try:
            shell.expect('LOCAL\r\n')
            shell.expect('fnl[1]> ')
            ask(shell, '(workspace.sa\t)', '"LOCAL"')
            ask(shell, '(h workspace.say)', 'A script-local greeting.')
            helper.unlink()
            ask(shell, '(s workspace.say)', 'A script-local greeting.')
            ask(shell, '(= workspace (require :helper))', '\r\ntrue\r\n')
            ask(shell, '(select 1 (pcall require :lazy))', '\r\nfalse\t')
            shell.close()
        finally:
            shell.cleanup()

        # No origin is inferred for inline/stdin. Their normal cwd fallback works.
        for args, source in [(['-e', '(print ((. (require :helper) :say)))'], None),
                             (['-'], '(print ((. (require :helper) :say)))')]:
            result = subprocess.run([str(EXE), *args], cwd=caller, input=source,
                                    text=True, capture_output=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout == 'WRONG_CALLER\n', result
    print('Resolution PTY checks passed: foreign cwd, copied binary, real Fennel/Lua/symlink executables, embedded completion/docs/source/cache, root cleanup, stdin/inline fallback')


if __name__ == '__main__':
    check()
