"""Private TOML inline-key/byte-limit proof with independent TOML decoding."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

from terminal_pty import EXE, ROOT


def check():
    result = subprocess.run([sys.executable, str(ROOT/'scripts/toml_compat.py')],
                            capture_output=True, text=True, timeout=15)
    assert result.returncode == 0 and not result.stderr, result
    keys = ['', 'a b', 'a.b', 'a=b', '[x]', '{x}', '#comment', 'comma,key',
            'quote"key', "single'key", 'back\\slash', '1979-05-27', 'true', '01',
            'café', 'λ', '你好', '🦀', 'é.e\u0301', ' leading ', 'a\u2028b']
    keys += ['control'+chr(code)+'key' for code in [*range(32), 127]]
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino TOML keys café ') as tmp:
        root = Path(tmp)
        for source, name in [('vendor/tinytoml/compat/tinytoml.lua', 'engine.lua'),
                             ('vendor/tinytoml/LICENSE', 'LICENSE'),
                             ('vendor/tinytoml/compat/manifest.json', 'manifest.json'),
                             ('vendor/tinytoml/compat/numeric-errors.patch', 'numeric-errors.patch'),
                             ('tests/fixtures/toml_keys_limits_probe.lua', 'probe.lua')]:
            shutil.copy2(ROOT/source, root/name)
        (root/'keys.lua').write_text('return {'+','.join(
            '"'+''.join('\\%03d' % byte for byte in key.encode())+'"' for key in keys)+'}\n')
        for executable in [str(EXE), shutil.which('lua')]:
            if not executable:
                continue
            env = dict(os.environ, LUA_PATH='/no-ambient/?.lua', LUA_CPATH='/no-native/?.so',
                       LUA_PATH_5_4='/no-ambient/?.lua', LUA_PATH_5_5='/no-ambient/?.lua',
                       LUA_CPATH_5_4='/no-native/?.so', LUA_CPATH_5_5='/no-native/?.so')
            result = subprocess.run([executable, str(root/'probe.lua'), str(root/'engine.lua'),
                                     str(root/'keys.lua')], cwd=root, env=env,
                                    capture_output=True, text=True, timeout=30)
            assert result.returncode == 0 and not result.stderr, result
            header, text = result.stdout.split('\n', 1)
            assert header.startswith('TOML_KEYS_LIMITS\t'), header
            doc = tomllib.loads(text)
            expected = {key: index for index, key in enumerate(keys, 1)}
            assert doc == {'direct': expected, 'values': [expected], 'deeper': [[expected]]}, doc
            observations.append({'executable': executable, 'header': header,
                                 'independent_toml': text})
    destination = os.environ.get('FINO_TOML_KEYS_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2)+'\n')
    print('TOML private keys/limits passed in', len(observations), 'hosts:', len(keys),
          'keys, independent tomllib decoding, exact/over byte limits and pre-scanner rejection; TL1 remains partial')


if __name__ == '__main__':
    check()
