"""Unchanged pinned factories in Fino 5.4 and relocated ordinary Lua."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    source = ROOT / 'vendor/lunajson'
    manifest = json.loads((source / 'manifest.json').read_text())
    assert manifest['revision'] == 'e3a9666eb1275741e887e29926b144f8daee3bef'
    expected = {'decoder.lua': '98a0babc11b72339975e44520274638e54c5ff2a',
                'encoder.lua': '606767a3e0aed8ac90d82077674940f844aaa83b',
                'LICENSE': '64547378c68866300a4e4217a8be56da42597c23',
                'README.md': 'a5848fee7e24736b0cb482affe6c579de245b458',
                'CHANGELOG.md': 'eb2a19cbeceecd851af77cac0893fc2d86a36106'}
    assert set(manifest['files']) == set(expected)
    with tempfile.TemporaryDirectory(prefix='fino json qualification café ') as tmp:
        root = Path(tmp)
        for name, blob in expected.items():
            data = (source / name).read_bytes()
            assert hashlib.sha256(data).hexdigest() == manifest['files'][name]
            assert hashlib.sha1(b'blob ' + str(len(data)).encode() + b'\0' + data).hexdigest() == blob
            assert manifest['git_blobs'][name] == blob
            shutil.copy2(source / name, root / name)
        shutil.copy2(ROOT / 'tests/fixtures/json_engine_probe.lua', root / 'probe.lua')
        observations = []
        for executable in [str(EXE), shutil.which('lua')]:
            if not executable:
                continue
            env = dict(os.environ, LUA_PATH='/no-ambient/?.lua', LUA_CPATH='/no-native/?.so',
                       LUA_PATH_5_4='/no-ambient/?.lua', LUA_PATH_5_5='/no-ambient/?.lua')
            result = subprocess.run([executable, str(root / 'probe.lua'), str(root / 'decoder.lua'),
                                     str(root / 'encoder.lua')], cwd=root, env=env,
                                    capture_output=True, text=True, timeout=10)
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout.startswith('JSON_ENGINE:'), result
            observations.append({'executable': executable, 'stdout': result.stdout})
        destination = os.environ.get('FINO_JSON_PROBE_EVIDENCE')
        if destination:
            Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print('JSON design probe passed: pinned unchanged bytes/notices, source-free factory qualification in',
          len(observations), 'Lua hosts')


if __name__ == '__main__':
    check()
