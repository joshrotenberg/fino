"""Pinned raw LuaUnit hazards, isolated from Fino's runtime and host process."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    package = ROOT / 'vendor/luaunit'
    manifest_bytes = (package / 'manifest.json').read_bytes()
    assert hashlib.sha256(manifest_bytes).hexdigest() == '35aeadf732c67c3281c8474b897abf03d614ebdcc119bfa46621cda57bee9797'
    manifest = json.loads(manifest_bytes)
    assert manifest['revision'] == '9678c933e71cb26adcdfa6cf1baceb926398eb48'
    assert {p.name for p in package.iterdir()} == set(manifest['files']) | {'manifest.json'}
    for name, digest in manifest['files'].items():
        path = package / name
        assert not path.is_symlink()
        data = path.read_bytes()
        assert hashlib.sha256(data).hexdigest() == digest, name
        blob = b'blob ' + str(len(data)).encode() + b'\0' + data
        assert hashlib.sha1(blob).hexdigest() == manifest['git_blobs'][name], name
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino Lua tests café ') as tmp:
        root = Path(tmp)
        shutil.copytree(package, root / 'library')
        shutil.copy2(ROOT / 'tests/fixtures/luaunit_probe.lua', root / 'probe.lua')
        env = dict(os.environ)
        for key in list(env):
            if key.startswith(('LUA_INIT', 'LUAUNIT_')):
                del env[key]
        for key in ('LUA_PATH', 'LUA_CPATH', 'LUA_PATH_5_4', 'LUA_CPATH_5_4',
                    'LUA_PATH_5_5', 'LUA_CPATH_5_5'):
            env[key] = '/missing-fino-qualification/?.lua'
        compiled = subprocess.run(
            [str(EXE), '--compile', '-o', str(root / 'summary.lua'),
             str(ROOT / 'examples/report/summary.fnl')], cwd=root, env=env,
            capture_output=True, text=True, timeout=10)
        assert compiled.returncode == 0 and not compiled.stdout and not compiled.stderr, compiled
        # The actual Fennel implementation runs as emitted ordinary Lua, with
        # no source-checkout module path or ambient dependency lookup.
        hosts = [('Fino Lua 5.4', str(EXE))]
        lua = shutil.which('lua')
        assert lua, 'ordinary Lua is required for this cross-host qualification'
        hosts.append(('ordinary Lua', lua))
        for host, executable in hosts:
            for mode in ('cases', 'captured-argv'):
                result = subprocess.run(
                    [executable, str(root / 'probe.lua'),
                     str(root / 'library/luaunit.lua'), str(root / 'summary.lua'), mode],
                    cwd=root, env=env, capture_output=True, text=True, timeout=10)
                observations.append({'host': host, 'mode': mode, 'status': result.returncode,
                                     'stdout': result.stdout, 'stderr': result.stderr})
                if mode == 'cases':
                    assert result.returncode == 0 and not result.stderr, result
                    assert 'LUAUNIT_RAW_PASS Lua 5.' in result.stdout, result
                    if host == 'Fino Lua 5.4':
                        assert 'RAW_FAILURE ERROR error in error handling\n' in result.stdout, result
                    else:
                        assert 'RAW_FAILURE FAIL' in result.stdout, result
                else:
                    assert result.returncode == 255 and not result.stderr, result
                    assert result.stdout.startswith('BEFORE_CAPTURED_ARGV\n'), result
                    assert 'fino-qualification-invalid-option' in result.stdout, result
                    assert 'Usage:' in result.stdout, result
                    assert 'AFTER_CAPTURED_ARGV' not in result.stdout and 'BODY_RAN' not in result.stdout, result
    destination = os.environ.get('FINO_LUA_TEST_DESIGN_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print(json.dumps(observations, indent=2))
    print('Raw LuaUnit qualification passed: exact pin, import/cache effects, real Fennel failure/pass, diagnostic/object loss and captured-argv host exit')


if __name__ == '__main__':
    check()
