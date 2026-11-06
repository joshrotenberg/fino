"""Focused portable TOML API corpus; later consumer/interactive delivery is separate."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino TOML API café ') as tmp:
        root = Path(tmp)
        (root/'fino').mkdir()
        shutil.copy2(ROOT/'lua/fino/toml.lua', root/'fino/toml.lua')
        shutil.copy2(ROOT/'vendor/tinytoml/compat/tinytoml.lua', root/'fino/_tinytoml.lua')
        shutil.copytree(ROOT/'vendor/tinytoml', root/'vendor/tinytoml')
        shutil.copy2(ROOT/'tests/fixtures/toml_api.lua', root/'corpus.lua')
        (root/'run.lua').write_text("""
package.preload['fino.toml']=nil; package.preload['fino._tinytoml']=nil
assert(package.loaded['fino.toml']==nil and package.loaded['fino._tinytoml']==nil)
dofile('corpus.lua')
""")
        (root/'locale.lua').write_text("""
local t=require('fino.toml')
local original=os.setlocale(nil,'numeric')
local comma=false
for _,name in ipairs({'de_DE.UTF-8','fr_FR.UTF-8','de_DE','fr_FR'}) do
  if os.setlocale(name,'numeric') and string.format('%.1f',0.5)~='0.5' then
    comma=true
    local v,e=t.decode('x=0.5');assert(v==nil and e.kind=='decode' and e.message:find('dot-decimal',1,true))
    v,e=t.encode({x=0.5});assert(v==nil and e.kind=='encode' and e.message:find('dot-decimal',1,true))
    break
  end
end
assert(os.setlocale(original,'numeric'))
assert(t.decode('x=0.5').x==0.5)
print('TOML_API_LOCALE: comma-exercised='..tostring(comma))
""")
        for executable in [str(EXE), shutil.which('lua')]:
            if not executable:
                continue
            path = str(root/'?.lua')
            env = dict(os.environ, LUA_PATH=path, LUA_PATH_5_4=path, LUA_PATH_5_5=path,
                       LUA_CPATH='/no-native/?.so', LUA_CPATH_5_4='/no-native/?.so',
                       LUA_CPATH_5_5='/no-native/?.so')
            result = subprocess.run([executable, str(root/'run.lua')], cwd=root,
                                    env=env, capture_output=True, text=True, timeout=60)
            assert result.returncode == 0 and not result.stderr, result
            assert result.stdout.startswith('TOML_API:'), result
            observations.append({'executable': executable, 'stdout': result.stdout})
            locale = subprocess.run([executable, str(root/'locale.lua')], cwd=root,
                                    env=env, capture_output=True, text=True, timeout=15)
            assert locale.returncode == 0 and not locale.stderr, locale
            assert locale.stdout.startswith('TOML_API_LOCALE:'), locale
            observations[-1]['locale'] = locale.stdout
    destination = os.environ.get('FINO_TOML_API_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2)+'\n')
    print('TOML public boundary corpus passed in', len(observations),
          'copied-source Lua hosts; consumer/interactive milestone remains partial')


if __name__ == '__main__':
    check()
