"""Pinned optional Finocchio package in source, REPL and emitted-Lua modes."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT, Shell

EXAMPLE = ROOT / 'examples/schema'

PROBE = '''(local demo (require :schema_workspace))
(local w (demo.new))
(assert (= 0 w.effects.implementation))
(assert (= 0 w.effects.callback))
(assert (rawequal w.config (w.schema.assert w.schemas.Config w.config)))
(assert (= nil (w.schema.explain w.schemas.Config w.config)))
(set w.config.port "bad")
(assert (= false (w.schema.validate w.schemas.Config w.config)))
(set w.config.port 8080)
(local good (w.try :good))
(assert good.ok)
(assert (= 2 good.values.n))
(assert (= 2 (. good.values 1)))
(assert (= nil (. good.values 2)))
(assert (= 1 w.effects.implementation))
(assert (= 1 w.effects.callback))
(each [_ fixture (ipairs [[:one-result 1] [:extra-nil 3]])]
  (local fresh (demo.new))
  (local result (fresh.try (. fixture 1)))
  (assert (= false result.ok))
  (assert (= :arity-mismatch result.report.code))
  (assert (= 2 result.report.expected))
  (assert (= (. fixture 2) result.report.actual))
  (assert (= :application result.report.blame))
  (assert (= 1 fresh.effects.implementation))
  (assert (= 1 fresh.effects.callback)))
(local fresh (demo.new))
(local bad (fresh.try :bad-config))
(assert (= false bad.ok))
(assert (= :schema-contract bad.report.kind))
(assert (= :application bad.report.blame))
(assert (= 0 fresh.effects.implementation))
(assert (= 0 fresh.effects.callback))
(local callback (fresh.try :bad-callback))
(assert (= :provider callback.report.role))
(assert (= :returns callback.report.phase))
(assert (= 1 fresh.effects.implementation))
(assert (= 1 fresh.effects.callback))
(local invalid (fresh.try :invalid))
(assert (= :schema-validation invalid.report.kind))
(assert (= :host (. invalid.report.problems 1 :path 1)))
(local limit (fresh.try :limit))
(assert (= false limit.ok))
(assert (= :schema-validation-limit limit.report.kind))
(assert (= nil limit.report.blame))
(assert (= 0 (. (fresh.try :none) :values :n)))
(assert (= 1 (. (fresh.try :nil) :values :n)))
(local marker (setmetatable {} {:__tostring (fn [] (error :DO_NOT_STRINGIFY))}))
(local failure (fresh.capture (fn [] (error marker 0))))
(assert (= false failure.ok))
(assert (rawequal marker failure.report))
(assert (= nil (fresh.explain failure.report fresh.labels)))
(local nil-error (fresh.capture (fn [] (error nil 0))))
(assert (= false nil-error.ok))
(assert (= nil nil-error.report))
(print :SCHEMA_BOUNDARIES_OK)
'''


def invoke(cwd, *args, input=None):
    return subprocess.run([str(EXE), *map(str, args)], cwd=cwd, input=input,
                          capture_output=True, text=True, timeout=20)


def passed(result, expected):
    assert result.returncode == 0 and not result.stderr, result
    assert result.stdout == expected, result


def ask(shell, code, expected):
    shell.send(code + '\r')
    shell.expect(expected, timeout=20)
    shell.expect(']> ')


def check():
    spec = importlib.util.spec_from_file_location('schema_prepare', EXAMPLE / 'prepare.py')
    prepare = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(prepare)
    manifest = prepare.verify()
    assert manifest['revision'] == prepare.REVISION
    before = {p.relative_to(EXAMPLE / 'package').as_posix(): p.read_bytes()
              for p in (EXAMPLE / 'package').rglob('*') if p.is_file()}
    with tempfile.TemporaryDirectory(prefix='fino schema café ') as tmp:
        root = Path(tmp)
        caller = root / 'caller'
        caller.mkdir()
        (caller / '.repl.fnl').write_text('(error :INIT_MUST_NOT_RUN)')
        for mode in ['source', 'lua']:
            tree = root / mode
            prepare.prepare(tree, mode, EXE)
            extension = 'fnl' if mode == 'source' else 'lua'
            entry = tree / ('run.' + extension)
            # Every composed file has recorded content; upstream bytes stay intact.
            record = json.loads((tree / 'prepared.json').read_text())
            for name, digest in record['files'].items():
                assert hashlib.sha256((tree / name).read_bytes()).hexdigest() == digest
            dependency_root = EXAMPLE / 'package' / ('src' if mode == 'source' else 'lua')
            for original in dependency_root.rglob('*'):
                if original.is_file():
                    relative = original.relative_to(dependency_root)
                    assert (tree / relative).read_bytes() == original.read_bytes()
            for scenario, count in [('good', 2), ('none', 0), ('nil', 1)]:
                passed(invoke(caller, entry, scenario), f'returned={count}\n')
            for scenario, message in [('invalid', 'invalid data'), ('bad-config', 'config.port'),
                                      ('bad-callback', 'lookup.returns[2]'),
                                      ('one-result', 'expected 2 values, got 1'),
                                      ('extra-nil', 'expected 2 values, got 3'),
                                      ('limit', 'validation incomplete')]:
                result = invoke(caller, entry, scenario)
                assert result.returncode == 1 and not result.stdout, result
                assert message in result.stderr and 'INIT_MUST_NOT_RUN' not in result.stderr, result
            probe = tree / 'probe.fnl'
            probe.write_text(PROBE)
            passed(invoke(caller, probe), 'SCHEMA_BOUNDARIES_OK\n')
            probe.unlink()
            if mode == 'lua':
                assert not list(tree.rglob('*.fnl'))
            # Replacing the tree's location needs no upstream checkout paths.
            relocated = root / (mode + ' relocated')
            tree.rename(relocated)
            entry = relocated / entry.name
            passed(invoke(caller, entry), 'returned=2\n')

            shell = Shell('--no-history', '--color', 'never', '-i', str(entry),
                          cwd=caller)
            try:
                shell.expect('returned=2', timeout=20)
                shell.expect('fnl[1]> ')
                ask(shell, 'workspace.eff\t', ':callback 1')
                ask(shell, '(h workspace.run)', 'Check Config and Lookup contracts.')
                ask(shell, '(i workspace.schemas.Config)', 'Schema\r\n')
                ask(shell, '(= nil (. _G :schema-form))', '\r\ntrue\r\n')
                # The optional adapter installs no global exports.
                ask(shell, '(workspace.schema.form workspace.schemas.Lookup)', '"returns" "integer" "nil"')
                ask(shell, '(local bad (workspace.try :bad-callback))', '\r\nnil\r\n')
                ask(shell, '(i bad.report {:depth 8})', ':blame')
                ask(shell, '(workspace.error-text bad.report)', 'lookup.returns[2]')
                ask(shell, '(= bad workspace.last)', '\r\ntrue\r\n')
                ask(shell, '(values workspace.effects.implementation workspace.effects.callback)', '\r\n2\t2\r\n')
                ask(shell, '(do (i workspace.schemas.Lookup) workspace.effects.callback)', '\r\n2\r\n')
                # Uncaught failures retain the core's existing short diagnostics;
                # explicit capture is what keeps a rich report in a live value.
                ask(shell, '(workspace.run workspace.config (fn [_] (values 1 :bad)))',
                    'Runtime error: schema-contract: invalid-value')
                ask(shell, 'script-results.n', '\r\n1\r\n')
                shell.close()
            finally:
                shell.cleanup()

            if mode == 'lua':
                lua = shutil.which('lua')
                if lua:
                    env = dict(os.environ, LUA_PATH=str(relocated / '?.lua') + ';;')
                    result = subprocess.run([lua, str(entry), 'good'], cwd=caller,
                                            env=env, capture_output=True, text=True, timeout=20)
                    passed(result, 'returned=2\n')
                    version = subprocess.run([lua, '-e', 'print(_VERSION)'],
                                             capture_output=True, text=True, check=True).stdout.strip()
                    print('Standalone schema entry checked with', version)
        # A changed package byte is rejected before a preparation directory exists.
        copy = root / 'package-copy'
        shutil.copytree(EXAMPLE / 'package', copy)
        (copy / 'lua/finocchio/schema.lua').write_text('return {}')
        saved = prepare.ROOT
        prepare.ROOT = root / 'tampered'
        prepare.ROOT.mkdir()
        copy.rename(prepare.ROOT / 'package')
        try:
            prepare.prepare(root / 'must-not-exist', 'source', EXE)
            raise AssertionError('tampered package accepted')
        except ValueError as error:
            assert 'content mismatch' in str(error), error
        finally:
            prepare.ROOT = saved
        assert not (root / 'must-not-exist').exists()
    assert before == {p.relative_to(EXAMPLE / 'package').as_posix(): p.read_bytes()
                      for p in (EXAMPLE / 'package').rglob('*') if p.is_file()}
    print('Schema checks passed: pinned bytes, source/Lua/relocation, exact arity/nil/errors/effects/limits, live metadata/inspection and optional presentation')


if __name__ == '__main__':
    check()
