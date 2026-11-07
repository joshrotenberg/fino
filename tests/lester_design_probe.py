"""Cross-host compatibility observations for the unchanged Lester baseline."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    package = ROOT / 'vendor/lester'
    manifest_bytes = (package / 'manifest.json').read_bytes()
    assert hashlib.sha256(manifest_bytes).hexdigest() == '477dccf865e525fbcfe2a176431a5a882fdcc51d36e414779bb02bb5b510e5a6'
    manifest = json.loads(manifest_bytes)
    assert manifest['revision'] == '334482cba6d7938c7f98ade951017e0d9ee7ecec'
    assert {p.name for p in package.iterdir()} == set(manifest['files']) | {'manifest.json'}
    for name, digest in manifest['files'].items():
        data = (package / name).read_bytes()
        assert not (package / name).is_symlink()
        assert hashlib.sha256(data).hexdigest() == digest, name
        blob = b'blob ' + str(len(data)).encode() + b'\0' + data
        assert hashlib.sha1(blob).hexdigest() == manifest['git_blobs'][name], name
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino Lester café ') as tmp:
        root = Path(tmp)
        shutil.copytree(package, root / 'library')
        shutil.copy2(ROOT / 'tests/fixtures/lester_probe.lua', root / 'probe.lua')
        env = dict(os.environ)
        for key in list(env):
            if key.startswith(('LUA_INIT', 'LESTER_')):
                del env[key]
        for key in ('LUA_PATH', 'LUA_CPATH', 'LUA_PATH_5_4', 'LUA_CPATH_5_4',
                    'LUA_PATH_5_5', 'LUA_CPATH_5_5'):
            env[key] = '/missing-fino-qualification/?.lua'
        compiled = subprocess.run(
            [str(EXE), '--compile', '-o', str(root / 'summary.lua'),
             str(ROOT / 'examples/report/summary.fnl')], cwd=root, env=env,
            capture_output=True, text=True, timeout=10)
        assert compiled.returncode == 0 and not compiled.stdout and not compiled.stderr, compiled
        lua = shutil.which('lua')
        assert lua, 'ordinary Lua is required for cross-host qualification'
        for host, executable in [('Fino Lua 5.4', str(EXE)), ('ordinary Lua', lua)]:
            for mode in ('default', 'no-trace', 'pass-exit', 'fail-exit'):
                result = subprocess.run(
                    [executable, str(root / 'probe.lua'), str(root / 'library/lester.lua'),
                     str(root / 'summary.lua'), mode], cwd=root, env=env,
                    capture_output=True, text=True, timeout=10)
                observations.append({'host': host, 'mode': mode, 'status': result.returncode,
                                     'stdout': result.stdout, 'stderr': result.stderr})
                assert result.returncode == (1 if mode == 'fail-exit' else 0), result
                assert not result.stderr, result
                if mode.endswith('-exit'):
                    assert 'BEFORE_LESTER_EXIT' in result.stdout and 'AFTER_LESTER_EXIT' not in result.stdout, result
                else:
                    expected = 'missing-debug' if host == 'Fino Lua 5.4' else 'assertion-retained'
                    assert 'RAW_LESTER_FAILURE ' + expected in result.stdout, result
                    assert 'LESTER_RAW_PASS Lua 5.' in result.stdout, result
                    assert '0 failures' in result.stdout and '1 failures' in result.stdout, result
                    if mode == 'no-trace':
                        assert result.stdout.startswith('o\n[FAIL] summary | lines'), result
    destination = os.environ.get('FINO_LESTER_DESIGN_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print(json.dumps(observations, indent=2))
    print('Raw Lester qualification passed: pin, import/cache, failure/pass, debug dependency, explicit selection, quiet output and host exit')


if __name__ == '__main__':
    check()
