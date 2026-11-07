"""Relocated actual TOML diagnostics, large-input cutoffs and complete source evidence."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from terminal_pty import EXE, ROOT


def check():
    assert EXE.is_file(), 'build all targets first'
    lua = shutil.which('lua')
    assert lua, 'ordinary Lua is required for this cross-host check'
    records = []
    with tempfile.TemporaryDirectory(prefix='fino TOML diagnostics café ') as tmp:
        root = Path(tmp)
        modules = root / 'modules/fino'
        modules.mkdir(parents=True)
        shutil.copy2(EXE, root / 'fino-host')
        shutil.copy2(ROOT / 'lua/fino/toml.lua', modules / 'toml.lua')
        shutil.copy2(ROOT / 'vendor/tinytoml/compat/tinytoml.lua', modules / '_tinytoml.lua')
        shutil.copy2(ROOT / 'tests/fixtures/toml_diagnostics.lua', root / 'corpus.lua')
        supplied = json.loads((ROOT / 'vendor/tinytoml/manifest.json').read_text())
        names = list(supplied['files']) + ['manifest.json', 'compat/README.md',
                 'compat/tinytoml.lua', 'compat/manifest.json', 'compat/numeric-errors.patch']
        for name in names:
            source = ROOT / 'vendor/tinytoml' / name
            destination = root / 'vendor/tinytoml' / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, destination)
            if name in supplied['files']:
                assert hashlib.sha256(destination.read_bytes()).hexdigest() == supplied['files'][name]
        manifest = json.loads((root / 'vendor/tinytoml/compat/manifest.json').read_text())
        for name, field in [('compat/tinytoml.lua', 'derived_sha256'),
                            ('compat/numeric-errors.patch', 'patch_sha256')]:
            assert hashlib.sha256((root / 'vendor/tinytoml' / name).read_bytes()).hexdigest() == manifest[field]
        assert (modules / '_tinytoml.lua').read_bytes() == (root / 'vendor/tinytoml/compat/tinytoml.lua').read_bytes()
        filename = 'f' * 180 + '.toml'
        (root / filename).write_text('x=word')
        # Test the exact private helper bytes separately from unmodified engine
        # execution. The defensive prose cap is beyond current reachable prose.
        source = (modules / '_tinytoml.lua').read_text()
        first = source.index('local sbyte = string.byte')
        last = source.index('local function _error(', first)
        helper_source = source[first:last]
        (root / 'helpers.lua').write_text(helper_source +
                                        '\nreturn diagnostic_prefix,diagnostic_path\n')
        (root / 'run.lua').write_text('''
package.preload['fino.toml']=nil;package.preload['fino._tinytoml']=nil
assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)
package.path=arg[3];package.cpath='/no-native/?.so'
local fennel=package.loaded.fennel
if fennel then fennel.path='/no-fennel/?.fnl';fennel['macro-path']='/no-fennel/?.fnlm' end
dofile('corpus.lua')
local engine=require('fino._tinytoml')
local marker,payload,calls={},nil,0
local ok,e=pcall(engine.parse,arg[2],{failure=function(message,line)
  calls=calls+1;payload=message;assert(line==1);error(marker,0)
end})
assert(not ok and rawequal(e,marker) and calls==1 and #payload<=4096)
assert(payload:find("In '"..string.rep('f',160).."...', line 1:",1,true))
assert(engine.parse('x=1',{load_from_string=true}).x==1)
print('TOML_DIAGNOSTICS_FILE: bounded filename, original callback, fresh recovery')
local prefix,path=dofile('helpers.lua')
assert(prefix(string.rep('p',2048),1024)==string.rep('p',1024)..'...')
assert(prefix('éx',1)=='...' and prefix('éx',2)=='é...')
assert(prefix('😀x',3)=='...' and prefix('😀x',4)=='😀...')
assert(prefix('x',0)=='...' and prefix('',0)=='')
local reads=0
local keys=setmetatable({}, {__len=function() return 1000000 end,
  __index=function() reads=reads+1;return '' end})
assert(path(keys)==string.rep('.',80)..'...' and reads<=300)
print('TOML_DIAGNOSTICS_HELPERS: exact private bytes, defensive prose cap, UTF-8 and bounded path traversal')
''')
        path = str(root / 'modules/?.lua')
        env = dict(os.environ, LC_ALL='C', LUA_PATH=path, LUA_PATH_5_4=path, LUA_PATH_5_5=path,
                   LUA_CPATH='/no-native/?.so', LUA_CPATH_5_4='/no-native/?.so', LUA_CPATH_5_5='/no-native/?.so')
        for name in ('LUA_INIT', 'LUA_INIT_5_4', 'LUA_INIT_5_5', 'FENNEL_PATH', 'FENNEL_MACRO_PATH'):
            env.pop(name, None)
        for executable in (str(root / 'fino-host'), lua):
            started = time.monotonic()
            result = subprocess.run([executable, str(root / 'run.lua'), 'large', filename, path],
                                    cwd=root, env=env, capture_output=True, text=True, timeout=60)
            records.append({'executable': executable, 'status': result.returncode,
                            'seconds': round(time.monotonic() - started, 3),
                            'stdout': result.stdout, 'stderr': result.stderr,
                            'derived_sha256': manifest['derived_sha256'],
                            'helper_sha256': hashlib.sha256(helper_source.encode()).hexdigest(),
                            'evidence_files': sorted(names)})
            destination = os.environ.get('FINO_TOML_DIAGNOSTICS_EVIDENCE')
            if destination:
                Path(destination).write_text(json.dumps(records, indent=2) + '\n')
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout.startswith('TOML_DIAGNOSTICS\t')
            assert 'TOML_DIAGNOSTICS_FILE:' in result.stdout
            assert 'TOML_DIAGNOSTICS_HELPERS:' in result.stdout
    print('TOML diagnostics passed in two relocated hosts with large/near-16MiB input, literal error channels, bounded copies and complete Tinytoml source evidence.')


if __name__ == '__main__':
    check()
