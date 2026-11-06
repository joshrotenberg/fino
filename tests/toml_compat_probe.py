"""Private compatibility proof: Python integer oracle, both Lua hosts, exact patch."""
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile

from terminal_pty import EXE, ROOT


def numeric_cases():
    cases = []
    rng = random.Random(20261106)
    low, high = -(2**63), 2**63-1
    values = [low, low+1, low+2, high-2, high-1, high, -1, 0, 1, 2**53+1]
    values += [rng.randint(low, high) for _ in range(80)]

    def add(token, value):
        assert low <= value <= high
        cases.append((token, str(value)))

    for value in values:
        add(str(value), value)
        if value >= 0:
            add('+' + str(value), value)
            for prefix, spec in [('0x','x'), ('0o','o'), ('0b','b')]:
                digits = format(value,spec)
                add(prefix + digits, value)
                add(prefix + '000' + '_'.join(digits.upper()), value)
    for token in ['-0','+0','0xa_1','0xA_1','0x1_a','0xA_B_C']:
        add(token, int(token.replace('_',''), 0))
    outside = [high+1, high+2, high+1000, 2**64-1, 2**64, 10**100]
    outside += [high + rng.randint(1, 2**64) for _ in range(30)]
    for value in outside:
        cases.append((str(value), None))
        cases.append((str(-value-1), None))
        for prefix, spec in [('0x','x'), ('0o','o'), ('0b','b')]:
            digits = format(value,spec)
            cases.append((prefix+digits,None))
            cases.append((prefix+'00'+'_'.join(digits.upper()),None))
    cases += [(token,None) for token in ['01','-01','+01','0_1','0x_1','0x1_',
              '0x1__a','0xg','-0x1','+0o1','0b102','0o8','1_','_1','1__0']]
    return cases


def check():
    proof = subprocess.run([sys.executable, str(ROOT/'scripts/toml_compat.py')],
                           cwd=ROOT,capture_output=True,text=True,timeout=15)
    assert proof.returncode==0 and not proof.stderr,proof
    observations=[]
    with tempfile.TemporaryDirectory(prefix='fino TOML compatibility café ') as tmp:
        root=Path(tmp)
        # Runtime delivery needs only derived Lua; include license/provenance in
        # the relocated evidence tree. No source lookup into the checkout.
        for source,name in [('vendor/tinytoml/compat/tinytoml.lua','engine.lua'),
                            ('vendor/tinytoml/LICENSE','LICENSE'),
                            ('vendor/tinytoml/compat/manifest.json','manifest.json'),
                            ('vendor/tinytoml/compat/numeric-errors.patch','numeric-errors.patch'),
                            ('tests/fixtures/toml_numeric_probe.lua','probe.lua')]:
            shutil.copy2(ROOT/source,root/name)
        cases=numeric_cases()
        (root/'cases.lua').write_text('return {\n'+',\n'.join(
            '{'+json.dumps(token)+','+(json.dumps(value) if value is not None else 'false')+'}'
            for token,value in cases)+'\n}\n')
        for executable in [str(EXE),shutil.which('lua')]:
            if not executable:continue
            env=dict(os.environ,LUA_PATH='/no-ambient/?.lua',LUA_CPATH='/no-native/?.so',
                     LUA_PATH_5_4='/no-ambient/?.lua',LUA_PATH_5_5='/no-ambient/?.lua',
                     LUA_CPATH_5_4='/no-native/?.so',LUA_CPATH_5_5='/no-native/?.so')
            r=subprocess.run([executable,str(root/'probe.lua'),str(root/'engine.lua'),str(root/'cases.lua')],
                             cwd=root,env=env,capture_output=True,text=True,timeout=20)
            assert r.returncode==0 and not r.stderr,r
            assert r.stdout.startswith('TOML_NUMERIC\t'),r
            observations.append({'executable':executable,'stdout':r.stdout,'numeric_cases':len(cases)})
    destination=os.environ.get('FINO_TOML_COMPAT_EVIDENCE')
    if destination:Path(destination).write_text(json.dumps(observations,indent=2)+'\n')
    print('TOML private numeric/error compatibility passed:',len(cases),'integer cases in',
          len(observations),'hosts; float/special/underflow/locale/error identity and exact patch verified; TL1 remains partial')


if __name__=='__main__':check()
