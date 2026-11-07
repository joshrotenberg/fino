"""Qualified Builder object API, exact patch and real stream-buffer ownership."""
import importlib.util
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    spec = importlib.util.spec_from_file_location('testbuilder_compat', ROOT / 'scripts/testbuilder_compat.py')
    compatibility = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(compatibility)
    compatibility.check()
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino Builder café ') as tmp:
        root = Path(tmp)
        package = root / 'testmore'
        shutil.copytree(ROOT / 'vendor/testmore', package)
        shutil.copy2(ROOT / 'tests/fixtures/testbuilder_probe.lua', root / 'probe.lua')
        env = dict(os.environ)
        for key in list(env):
            if key.startswith('LUA_INIT'):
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
        assert lua, 'ordinary Lua is required for this cross-host qualification'
        for host, executable in [('Fino Lua 5.4', str(EXE)), ('ordinary Lua', lua)]:
            def command(tree, mode):
                return [executable, str(root / 'probe.lua'), str(package / tree), str(root / 'summary.lua'), mode]
            for mode in ('api', 'exit'):
                result = subprocess.run(command('compat', mode), cwd=root, env=env,
                                        capture_output=True, text=True, timeout=10)
                observations.append({'host': host, 'mode': mode, 'status': result.returncode,
                                     'stdout': result.stdout, 'stderr': result.stderr})
                assert not result.stderr, result
                if mode == 'api':
                    assert result.returncode == 0 and result.stdout.startswith('BUILDER_QUALIFIED Lua 5.'), result
                    assert result.stdout.count('\n') == 1, result
                else:
                    assert result.returncode == 255 and result.stdout == 'BEFORE_BUILDER_EXIT\n', result
            for tree in ('src', 'compat'):
                with subprocess.Popen(command(tree, 'buffer'), cwd=root, env=env,
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE) as process:
                    try:
                        assert select.select([process.stderr], [], [], 10)[0], 'loader did not signal readiness'
                        assert process.stderr.readline() == b'LOADED\n'
                        ready = bool(select.select([process.stdout], [], [], 0.2)[0])
                        assert ready == (tree == 'src'), (host, tree, ready)
                        out, err = process.communicate(b'x', timeout=10)
                        assert process.returncode == 0 and out == b'BUFFER_READY' and not err, (out, err)
                        observations.append({'host': host, 'mode': tree + '-buffer',
                                             'visible_before_release': ready, 'status': process.returncode})
                    finally:
                        if process.poll() is None:
                            process.kill()
                            process.communicate()
    destination = os.environ.get('FINO_TESTBUILDER_DESIGN_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print(json.dumps(observations, indent=2))
    print('Test.Builder qualification passed: source/patch, two hosts, real buffer ownership, failure/pass, live data, error identity and owned output')


if __name__ == '__main__':
    check()
