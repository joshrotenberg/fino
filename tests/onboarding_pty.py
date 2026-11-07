"""Execute the quickstart against a copied release executable outside the checkout."""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import tempfile
import time

from terminal_pty import ROOT, Shell

EMBEDDED_SOURCES = {
    'vendor/fennel-1.6.1.lua': 'FENNEL-LICENSE',
    'vendor/argparse/argparse.lua': 'ARGPARSE-LICENSE',
    'vendor/lunajson/decoder.lua': 'LUNAJSON-LICENSE',
    'vendor/lunajson/encoder.lua': 'LUNAJSON-LICENSE',
    'vendor/tinytoml/compat/tinytoml.lua': 'TINYTOML-LICENSE',
}
EMBEDDED_NOTICES = {
    'FENNEL-LICENSE': 'vendor/FENNEL-LICENSE',
    'ARGPARSE-LICENSE': 'vendor/argparse/LICENSE',
    'LUNAJSON-LICENSE': 'vendor/lunajson/LICENSE',
    'TINYTOML-LICENSE': 'vendor/tinytoml/LICENSE',
}


def check_local_copy(root, release):
    embedded = set()
    for source in (ROOT / 'src').rglob('*.rs'):
        text = source.read_text()
        paths = re.findall(r'include_str!\(\s*"([^"]+)"\s*\)', text)
        # Fail for new nonliteral forms so the inventory cannot silently miss them.
        assert len(paths) == len(re.findall(r'\binclude_str!\s*\(', text)), source
        for path in paths:
            relative = (source.parent / path).resolve().relative_to(ROOT.resolve()).as_posix()
            if relative.startswith('vendor/'):
                embedded.add(relative)
    assert embedded == set(EMBEDDED_SOURCES), embedded
    assert set(EMBEDDED_SOURCES.values()) == set(EMBEDDED_NOTICES)
    text = (ROOT / 'docs/local-running.md').read_text()
    recipe = re.findall(r'<!-- fino-local:copy -->\n```sh\n(.*?)\n```', text, re.S)
    assert len(recipe) == 1
    source = root / 'local source ; ? café'
    (source / 'target/release').mkdir(parents=True)
    for name in EMBEDDED_NOTICES.values():
        destination = source / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / name, destination)
    binary = source / 'target/release/fino'
    shutil.copy2(release, binary)

    def stage():
        return subprocess.run(['/bin/sh', '-c', recipe[0]], cwd=source,
                              capture_output=True, text=True, timeout=10)

    passed(stage(), '')
    copied = source / 'target/local'
    files = {p.relative_to(copied).as_posix(): p.read_bytes() for p in copied.rglob('*') if p.is_file()}
    assert set(files) == {'bin/fino'} | set(EMBEDDED_NOTICES)
    assert {p.relative_to(copied).as_posix() for p in copied.rglob('*')} == {'bin'} | set(files)
    assert files['bin/fino'] == release.read_bytes()
    for name, original in EMBEDDED_NOTICES.items():
        assert files[name] == (ROOT / original).read_bytes()
    assert stage().returncode != 0
    assert files == {p.relative_to(copied).as_posix(): p.read_bytes() for p in copied.rglob('*') if p.is_file()}
    assert {p.relative_to(copied).as_posix() for p in copied.rglob('*')} == {'bin'} | set(files)
    caller = root / 'notice caller'
    caller.mkdir()
    env = dict(os.environ)
    for key in list(env):
        if key.startswith(('LUA_INIT', 'LUA_PATH', 'LUA_CPATH')):
            del env[key]
    for key in ('LUA_PATH', 'LUA_PATH_5_4', 'LUA_PATH_5_5', 'LUA_CPATH',
                'LUA_CPATH_5_4', 'LUA_CPATH_5_5', 'FENNEL_PATH', 'FENNEL_MACRO_PATH'):
        env[key] = '/missing-notice-delivery/?.lua'
    result = subprocess.run([str(copied / 'bin/fino'), '--no-init', '--no-history', '--language', 'lua', '-e',
        "assert(require('fennel').version=='1.6.1');"
        "assert(require('fino.cli').parse({name='notices',options={},operand='FILE'},{}));"
        "assert(require('fino.json').decode('{\"x\":1}').x==1);assert(require('fino.toml').decode('x=1').x==1)"],
        cwd=caller, env=env, capture_output=True, text=True, timeout=10)
    passed(result, '')
    shutil.rmtree(copied)  # Only the temporary fixture copy.
    # This declared order copies Tinytoml last; the first three notices must remain.
    tinytoml = source / EMBEDDED_NOTICES['TINYTOML-LICENSE']
    tinytoml.unlink()
    assert stage().returncode != 0
    partial = {p.relative_to(copied).as_posix(): p.read_bytes() for p in copied.rglob('*') if p.is_file()}
    assert partial == {name: data for name, data in files.items() if name != 'TINYTOML-LICENSE'}
    assert {p.relative_to(copied).as_posix() for p in copied.rglob('*')} == {'bin'} | set(partial)
    shutil.rmtree(copied)
    copied.symlink_to(source / 'missing destination', target_is_directory=True)
    assert stage().returncode != 0 and copied.is_symlink() and not copied.exists()
    copied.unlink()
    binary.unlink()
    assert stage().returncode != 0 and not copied.exists()


def blocks():
    text = (ROOT / 'docs/quickstart.md').read_text()
    found = re.findall(r'<!-- fino-onboarding:(\w+) -->\n```sh\n(.*?)\n```', text, re.S)
    assert [name for name, _ in found] == ['stage', 'scripts', 'projects', 'schema', 'compile']
    return dict(found)


def passed(result, expected=None):
    assert result.returncode == 0 and not result.stderr, result
    if expected is not None:
        assert result.stdout == expected, result


def ask(shell, code, expected):
    shell.send(code + '\r' if '\t' in code else '\x1b[200~' + code + '\x1b[201~\r')
    shell.expect(expected)
    shell.expect(']> ')


def check_receipt(schema):
    receipt = json.loads((schema / 'prepared.json').read_text())
    assert receipt['mode'] == 'lua'
    assert receipt['dependency_revision'] == 'bb0f0441dcf58481c813bef2e3df6ddb4264726d'
    manifest = schema / 'dependency-manifest.json'
    assert hashlib.sha256(manifest.read_bytes()).hexdigest() == receipt['dependency_manifest_sha256']
    actual = {p.relative_to(schema).as_posix() for p in schema.rglob('*') if p.is_file()}
    assert actual == set(receipt['files']) | {'prepared.json'}
    for name, digest in receipt['files'].items():
        path = schema / name
        assert not path.is_symlink() and hashlib.sha256(path.read_bytes()).hexdigest() == digest, name
    for name in ['LICENSE-MIT', 'LICENSE-APACHE', 'FENNEL-LICENSE']:
        assert (schema / name).is_file()
    assert not list(schema.rglob('*.fnl'))
    return receipt


def check():
    configured = os.environ.get('FINO_ONBOARDING_EXE')
    if configured:
        release = Path(configured).resolve()
    else:
        subprocess.run(['cargo', 'build', '--offline', '--locked', '--release', '--bin', 'fino'],
                       cwd=ROOT, check=True, timeout=240)
        release = ROOT / 'target/release/fino'
    assert release.is_file(), release
    recipe = blocks()
    with tempfile.TemporaryDirectory(prefix='fino onboarding café ') as tmp:
        root = Path(tmp)
        assert not root.resolve().is_relative_to(ROOT.resolve())
        check_local_copy(root, release)
        kit = root / 'private demo'
        kit.mkdir()
        setup_env = dict(os.environ, FINO_SOURCE=str(ROOT), FINO_BINARY=str(release), FINO_DEMO=str(kit))
        missing = dict(setup_env, FINO_BINARY=str(root / 'missing executable'))
        rejected = subprocess.run(['/bin/sh', '-c', recipe['stage']], cwd=ROOT,
                                  env=missing, capture_output=True, text=True, timeout=10)
        assert rejected.returncode != 0 and not list(kit.iterdir())
        setup = subprocess.run(['/bin/sh', '-c', recipe['stage']], cwd=ROOT,
                               env=setup_env, capture_output=True, text=True, timeout=30)
        passed(setup)
        receipt = check_receipt(kit / 'schema')
        expected = {'bin/fino', 'FENNEL-LICENSE', 'ARGPARSE-LICENSE', 'LUNAJSON-LICENSE', 'TINYTOML-LICENSE', 'ARGPARSE-README.md',
                    'ARGPARSE-manifest.json', 'examples/fino/cli.lua', 'examples/fino/_argparse.lua',
                    'examples/fino/json.lua', 'examples/fino/_lunajson_decoder.lua',
                    'examples/fino/_lunajson_encoder.lua', 'LUNAJSON-README.md',
                    'LUNAJSON-CHANGELOG.md', 'LUNAJSON-manifest.json',
                    'examples/summarize.fnl',
                    'examples/report/summary.fnl', 'examples/project/fino.toml',
                    'examples/project/src/tasks.fnl', 'examples/project/src/build.fnl',
                    'examples/project/src/prepare.fnl',
                    'work/hello.fnl', 'work/notes.txt'}
        actual = {p.relative_to(kit).as_posix() for p in kit.rglob('*') if p.is_file()
                  and not p.is_relative_to(kit / 'schema')}
        assert actual == expected, actual
        for name in expected:
            if name.startswith('examples/') and not name.startswith('examples/fino/'):
                assert (kit / name).read_bytes() == (ROOT / name).read_bytes(), name
        for source, name in [('lua/fino/cli.lua', 'examples/fino/cli.lua'),
                             ('vendor/argparse/argparse.lua', 'examples/fino/_argparse.lua'),
                             ('vendor/argparse/README.md', 'ARGPARSE-README.md'),
                             ('vendor/argparse/manifest.json', 'ARGPARSE-manifest.json'),
                             ('lua/fino/json.lua', 'examples/fino/json.lua'),
                             ('vendor/lunajson/decoder.lua', 'examples/fino/_lunajson_decoder.lua'),
                             ('vendor/lunajson/encoder.lua', 'examples/fino/_lunajson_encoder.lua'),
                             ('vendor/lunajson/LICENSE', 'LUNAJSON-LICENSE'),
                             ('vendor/lunajson/README.md', 'LUNAJSON-README.md'),
                             ('vendor/lunajson/CHANGELOG.md', 'LUNAJSON-CHANGELOG.md'),
                             ('vendor/lunajson/manifest.json', 'LUNAJSON-manifest.json')]:
            assert (kit / name).read_bytes() == (ROOT / source).read_bytes(), name
        assert hashlib.sha256((kit / 'bin/fino').read_bytes()).digest() == hashlib.sha256(release.read_bytes()).digest()
        for name, original in EMBEDDED_NOTICES.items():
            assert (kit / name).read_bytes() == (ROOT / original).read_bytes()
        retry = subprocess.run(['/bin/sh', '-c', recipe['stage']], cwd=ROOT,
                               env=setup_env, capture_output=True, text=True, timeout=30)
        assert retry.returncode != 0
        assert check_receipt(kit / 'schema') == receipt
        home = root / 'home'
        (home / '.config/fennel-repl').mkdir(parents=True)
        (home / '.config/fennel-repl/init.fnl').write_text('(error :PERSONAL_INIT_MUST_NOT_RUN)')
        work = kit / 'work'
        (work / '.repl.fnl').write_text('(error :PROJECT_INIT_MUST_NOT_RUN)')
        env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / '.config'),
                   XDG_STATE_HOME=str(home / '.state'), PATH=str(kit / 'bin') + ':/usr/bin:/bin',
                   FINO_DEMO=str(kit), NO_COLOR='1', TERM='xterm-256color')
        for name in ['FINO_SOURCE', 'FINO_BINARY', 'LUA_PATH', 'LUA_CPATH', 'FENNEL_PATH', 'FENNEL_MACRO_PATH',
                     'LUA_PATH_5_4', 'LUA_CPATH_5_4']:
            env.pop(name, None)
        env.update(LUA_PATH='/fino-no-ambient/?.lua', LUA_CPATH='/fino-no-ambient/?.so',
                   LUA_PATH_5_4='/fino-no-ambient/?.lua', LUA_CPATH_5_4='/fino-no-ambient/?.so',
                   FENNEL_PATH='/fino-no-ambient/?.fnl', FENNEL_MACRO_PATH='/fino-no-ambient/?.fnlm')
        logs = {}
        for name in ['scripts', 'projects', 'schema', 'compile']:
            assert 'FINO_SOURCE' not in recipe[name] and 'FINO_BINARY' not in recipe[name]
            result = subprocess.run(['/bin/sh', '-eu', '-c', recipe[name]], cwd=work,
                                    env=env, capture_output=True, text=True, timeout=30)
            passed(result)
            logs[name] = result.stdout
        row = 'notes.txt: 8 bytes, 1 lines, 2 words\n'
        prefix = 'Hello, Ada!\nHello, Ada!\n42\n42\n' + row
        assert logs['scripts'].startswith(prefix + 'Usage: summarize.fnl [-h] [--format FORMAT] [FILE] ...\n')
        assert '-h, --help' in logs['scripts'] and '_fino_operands' not in logs['scripts']
        assert 'compile FINO SOURCE OUTPUT' in logs['projects'] and logs['projects'].endswith(row)
        assert logs['schema'] == 'returned=2\n'
        assert logs['compile'] == 'Compiled 2 of 2 file(s).\n' + row
        for name in ['fino/cli.lua', 'fino/_argparse.lua', 'ARGPARSE-LICENSE',
                     'ARGPARSE-README.md', 'ARGPARSE-manifest.json', 'fino/json.lua',
                     'fino/_lunajson_decoder.lua', 'fino/_lunajson_encoder.lua', 'LUNAJSON-LICENSE',
                     'LUNAJSON-README.md', 'LUNAJSON-CHANGELOG.md', 'LUNAJSON-manifest.json']:
            source = kit / ('examples/' + name if name.startswith('fino/') else name)
            assert (kit / 'compiled' / name).read_bytes() == source.read_bytes(), name
        executable = kit / 'bin/fino'
        project = kit / 'examples/project'
        paths = subprocess.run([str(executable), '--language', 'lua', '-e',
                                'assert(package.path == "/fino-no-ambient/?.lua"); assert(package.cpath == "/fino-no-ambient/?.so")'],
                               cwd=work, env=env, capture_output=True, text=True, timeout=10)
        passed(paths, '')
        json_probe = subprocess.run([str(executable), '--language', 'lua', '-e',
            '''local j=require('fino.json')
local text,e=j.encode({items=j.array({j.null,j.object(),j.array(),false})})
assert(text,e and e.message)
local value,failure=j.decode(text)
assert(not failure and #value.items==4 and value.items[0]==nil and value.items[1]==j.null)
assert(j.encode(value.items[2])=='{}' and j.encode(value.items[3])=='[]' and value.items[4]==false)'''],
            cwd=work, env=env, capture_output=True, text=True, timeout=10)
        passed(json_probe, '')
        shell = Shell('--color', 'never', '--no-history', '-i', 'hello.fnl', 'Ada',
                      executable=executable, cwd=work, env=env)
        try:
            shell.expect('Hello, Ada!\r\n')
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.na\t', '\r\n"Ada"\r\n')
            ask(shell, '(workspace.greet :Fino)', '\r\n"Hello, Fino!"\r\n')
            ask(shell, '(h workspace.greet)', 'Return a greeting without printing')
            ask(shell, '(s workspace.greet)', '(fn greet [name]')
            ask(shell, '(i workspace)', 'Keys: greet, name')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert str(ROOT).encode() not in shell.transcript
        shell = Shell('--color', 'never', '--no-history', '--project', str(project), '-i',
                      '--task', 'report', 'notes.txt', executable=executable, cwd=work, env=env)
        try:
            shell.expect(row.strip())
            shell.expect('fnl[1]> ')
            ask(shell, 'workspace.byt\t', '\r\n8\r\n')
            ask(shell, '(h workspace.refresh)', 'Recompute totals from the current in-memory rows')
            ask(shell, '(s workspace.refresh)', '(fn refresh []')
            ask(shell, '(local tasks (require :tasks))', '\r\nnil\r\n')
            ask(shell, '(h tasks.report)', 'Report positional filenames')
            ask(shell, '(= workspace (. script-results 1))', '\r\ntrue\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert str(ROOT).encode() not in shell.transcript
        shell = Shell('--color', 'never', '--no-history', '-i', str(kit / 'schema/run.lua'), 'good',
                      executable=executable, cwd=work, env=env)
        try:
            shell.expect('returned=2')
            shell.expect('fnl[1]> ')
            ask(shell, '(h workspace.run)', 'Check Config and Lookup contracts')
            ask(shell, '(i workspace.schemas.Config)', 'Schema\r\n')
            ask(shell, '(= workspace.effects.callback 1)', '\r\ntrue\r\n')
            shell.close()
        finally:
            shell.cleanup()
        assert not (home / '.state').exists()
        assert not list(kit.rglob('Cargo.toml')) and not (kit / 'vendor').exists()

        # Move only the demo, discard the reporting sources, and keep running
        # from a caller outside it. The compiler/task/module tree is explicit.
        moved = root / 'moved demo'
        shutil.move(kit, moved)
        shutil.rmtree(moved / 'examples/report')
        shutil.rmtree(moved / 'examples/fino')
        (moved / 'examples/summarize.fnl').unlink()
        caller = root / 'unrelated caller'
        caller.mkdir()
        (caller / 'notes.txt').write_bytes(b'one two\n')
        env.update(FINO_DEMO=str(moved), PATH=str(moved / 'bin') + ':/usr/bin:/bin')
        exe = moved / 'bin/fino'
        for source, args, expected in [(moved / 'compiled/summarize.lua', ['notes.txt'], row),
                                       (moved / 'schema/run.lua', ['good'], 'returned=2\n')]:
            r = subprocess.run([str(exe), str(source), *args], cwd=caller, env=env,
                               capture_output=True, text=True, timeout=10)
            passed(r, expected)
        lua = shutil.which('lua')
        if lua:
            lua_env = dict(env, LUA_PATH=str(moved / 'compiled/?.lua'),
                           LUA_PATH_5_4=str(moved / 'compiled/?.lua'),
                           LUA_PATH_5_5=str(moved / 'compiled/?.lua'))
            r = subprocess.run([lua, str(moved / 'compiled/summarize.lua'), 'notes.txt'],
                               cwd=caller, env=lua_env, capture_output=True, text=True, timeout=10)
            passed(r, row)
        for runner, runner_env in [(str(exe), env)] + ([(lua, lua_env)] if lua else []):
            r = subprocess.run([runner, str(moved / 'compiled/summarize.lua'),
                                '--format=json', 'notes.txt'], cwd=caller, env=runner_env,
                               capture_output=True, text=True, timeout=10)
            passed(r)
            assert json.loads(r.stdout) == {'files': [{'file': 'notes.txt', 'bytes': 8,
                                                       'lines': 1, 'words': 2}],
                                            'totals': {'bytes': 8, 'lines': 1, 'words': 2}}
        check_receipt(moved / 'schema')
        missing = subprocess.run([str(exe), '-i', str(moved / 'compiled/summarize.lua'), 'missing'],
                                 cwd=caller, env=env, capture_output=True, text=True, timeout=10)
        assert missing.returncode == 1 and not missing.stdout and 'missing' in missing.stderr, missing
        invalid = subprocess.run([str(exe), str(moved / 'schema/run.lua'), 'bad-config'],
                                 cwd=caller, env=env, capture_output=True, text=True, timeout=10)
        assert invalid.returncode == 1 and not invalid.stdout and 'contract' in invalid.stderr, invalid
        samples = []
        command = [str(exe), '--no-init', '--no-history', '-e', '(values)']
        for _ in range(7):
            started = time.perf_counter()
            r = subprocess.run(command, cwd=caller, env=env, capture_output=True, text=True, timeout=10)
            samples.append((time.perf_counter() - started) * 1000)
            passed(r, '')
        observation = {
            'platform': platform.platform(), 'machine': platform.machine(),
            'binary_bytes': exe.stat().st_size, 'binary_sha256': hashlib.sha256(exe.read_bytes()).hexdigest(),
            'embedded_source_notices': {
                name: {'source': original, 'sha256': hashlib.sha256((moved / name).read_bytes()).hexdigest()}
                for name, original in EMBEDDED_NOTICES.items()},
            'dependency_revision': receipt['dependency_revision'],
            'workload': 'seven successive process launches after functional tests: fino --no-init --no-history -e (values)',
            'milliseconds': samples, 'median_ms': statistics.median(samples),
            'scope': 'wall time including spawn, VM initialization and expression compilation; warm workload, no performance guarantee',
            'commands': logs,
        }
        for tool in ['rustc', 'cargo']:
            r = subprocess.run([tool, '--version'], capture_output=True, text=True, timeout=10)
            assert r.returncode == 0, r
            observation[tool] = r.stdout.strip()
        if platform.system() == 'Darwin' and Path('/usr/bin/otool').exists():
            r = subprocess.run(['/usr/bin/otool', '-L', str(exe)], capture_output=True, text=True, timeout=10)
            assert r.returncode == 0, r
            observation['shared_libraries'] = r.stdout
        destination = os.environ.get('FINO_ONBOARDING_EVIDENCE')
        if destination:
            Path(destination).write_text(json.dumps(observation, indent=2) + '\n')
        print('Onboarding observation:', json.dumps({k: observation[k] for k in ['machine', 'binary_bytes', 'median_ms']}))
    print('Onboarding checks passed: documented staging/commands, copied release/four source notices, fresh destination guards, isolated paths, first script/live values, tasks, pinned Lua dependency, compilation, relocation/source removal, failures and measurements')


if __name__ == '__main__':
    check()
