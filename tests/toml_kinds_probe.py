"""Private kind preservation, copied Lua hosts and independent TOML decoding."""
import datetime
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
    proof = subprocess.run([sys.executable, str(ROOT/'scripts/toml_compat.py')],
                           cwd=ROOT, capture_output=True, text=True, timeout=15)
    assert proof.returncode == 0 and not proof.stderr, proof
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino TOML kinds café ') as tmp:
        root = Path(tmp)
        for source, name in [('vendor/tinytoml/compat/tinytoml.lua', 'engine.lua'),
                             ('vendor/tinytoml/LICENSE', 'LICENSE'),
                             ('vendor/tinytoml/compat/manifest.json', 'manifest.json'),
                             ('vendor/tinytoml/compat/numeric-errors.patch', 'numeric-errors.patch'),
                             ('tests/fixtures/toml_kinds_probe.lua', 'probe.lua')]:
            shutil.copy2(ROOT/source, root/name)
        for executable in [str(EXE), shutil.which('lua')]:
            if not executable:
                continue
            env = dict(os.environ, LUA_PATH='/no-ambient/?.lua', LUA_CPATH='/no-native/?.so',
                       LUA_PATH_5_4='/no-ambient/?.lua', LUA_PATH_5_5='/no-ambient/?.lua',
                       LUA_CPATH_5_4='/no-native/?.so', LUA_CPATH_5_5='/no-native/?.so')
            result = subprocess.run([executable, str(root/'probe.lua'), str(root/'engine.lua')],
                                    cwd=root, env=env, capture_output=True, text=True, timeout=20)
            assert result.returncode == 0 and not result.stderr, result
            header, text = result.stdout.split('\n', 1)
            assert header.startswith('TOML_KINDS\t'), header
            doc = tomllib.loads(text)
            assert type(doc['array']) is list and doc['array'] == []
            assert type(doc['object']) is dict and doc['object'] == {}
            assert type(doc['nested'][0]) is list and type(doc['nested'][1]) is dict
            assert type(doc['plain']) is str and doc['plain'] == '2024-02-29'
            assert type(doc['date']) is datetime.date and doc['date'] == datetime.date(2024, 2, 29)
            assert type(doc['time']) is datetime.time and doc['time'].microsecond == 123456
            assert doc['localtime'].tzinfo is None and doc['localtime'].hour == 7
            assert doc['offset'].utcoffset() == datetime.timedelta(hours=-7, minutes=-30)
            observations.append({'executable': executable, 'header': header,
                                 'independent_toml': text})
    destination = os.environ.get('FINO_TOML_KINDS_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2)+'\n')
    print('TOML private kinds passed in', len(observations),
          'hosts: mutable empty containers, explicit temporals, ordinary strings, edits/rejections/GC; Python tomllib agrees; TL1 remains partial')


if __name__ == '__main__':
    check()
