"""Pinned raw TOML qualification; explicitly records hazards, not API acceptance."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    source = ROOT / 'vendor/tinytoml'
    manifest = json.loads((source / 'manifest.json').read_text())
    assert manifest['revision'] == '5517aa5d398ae0c992799decc460ec253a62552a'
    expected = {'tinytoml.lua': 'ef81455977faf10da76894b85a431252ba525da1',
                'LICENSE': '5727a2c34ea8b2bada06d4e52cd5e250ee8264ec',
                'README.md': '02f49f26649ac04526c8c0fe19a2c8277cdcb91e',
                'tinytoml-1.0.0-1.rockspec': '5b8d91e2f4e795603c6ef80966df69b07498635e',
                'spec/encoder.lua': '8a7a9e64d028d2f528d9abd7262fb986ea01be57',
                'spec/decoder.lua': 'e74f847a0ed389f48cb6f8ac9712320911844d6f'}
    assert set(manifest['files']) == set(expected)
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino TOML qualification café ') as tmp:
        root = Path(tmp)
        for name, blob in expected.items():
            data = (source / name).read_bytes()
            assert hashlib.sha256(data).hexdigest() == manifest['files'][name], name
            assert hashlib.sha1(b'blob ' + str(len(data)).encode() + b'\0' + data).hexdigest() == blob, name
            assert manifest['git_blobs'][name] == blob
            target = root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
        shutil.copy2(ROOT / 'tests/fixtures/toml_engine_probe.lua', root / 'probe.lua')
        for executable in [str(EXE), shutil.which('lua')]:
            if not executable:
                continue
            env = dict(os.environ, LUA_PATH='/no-ambient/?.lua', LUA_CPATH='/no-native/?.so',
                       LUA_PATH_5_4='/no-ambient/?.lua', LUA_PATH_5_5='/no-ambient/?.lua',
                       LUA_CPATH_5_4='/no-native/?.so', LUA_CPATH_5_5='/no-native/?.so')
            result = subprocess.run([executable, str(root / 'probe.lua'), str(root / 'tinytoml.lua')],
                                    cwd=root, env=env, capture_output=True, text=True, timeout=15)
            assert result.returncode == 0 and not result.stderr, result
            lines = result.stdout.splitlines()
            assert lines[0].startswith('TOML_ENGINE\t'), result
            cases = dict(line.split('\t', 1) for line in lines[1:])
            assert len(cases) == 19 and all(value == 'true' for value in cases.values()), cases
            observations.append({'executable': executable, 'host': lines[0], 'cases': cases})
    destination = os.environ.get('FINO_TOML_PROBE_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print('TOML raw qualification passed in', len(observations),
          'hosts: unchanged pin/notices, 10 baseline cases and 9 reproduced hazards; raw engine remains unexposed unchanged')


if __name__ == '__main__':
    check()
