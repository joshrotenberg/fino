"""Offline qualification of the pinned parser; no Fino runtime API changes."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from terminal_pty import EXE, ROOT


def check():
    package = ROOT / 'vendor/argparse'
    manifest_bytes = (package / 'manifest.json').read_bytes()
    assert hashlib.sha256(manifest_bytes).hexdigest() == 'd8e3d3d441f47cf94698bdceda236896fad9186a74ea16257223085a7d1815e5'
    manifest = json.loads(manifest_bytes)
    assert manifest['revision'] == 'a5ab54f8161f9f508b058411f64c2c72d974733b'
    assert {p.name for p in package.iterdir()} == set(manifest['files']) | {'manifest.json'}
    for name, digest in manifest['files'].items():
        assert not (package / name).is_symlink()
        assert hashlib.sha256((package / name).read_bytes()).hexdigest() == digest, name
    data = (package / 'argparse.lua').read_bytes()
    assert hashlib.sha1(b'blob ' + str(len(data)).encode() + b'\0' + data).hexdigest() == '858911e64f7f18f3fa3cb037662cadd2cc2f66ad'
    probe = ROOT / 'tests/fixtures/cli_argparse_probe.lua'
    observations = []
    with tempfile.TemporaryDirectory(prefix='fino cli qualification café ') as tmp:
        root = Path(tmp)
        copied = root / 'argparse'
        shutil.copytree(package, copied)
        shutil.copy2(probe, root / 'probe.lua')
        for mode in ['default-help', 'default-error', 'safe']:
            r = subprocess.run([str(EXE), str(root / 'probe.lua'), str(copied / 'argparse.lua'), mode],
                               cwd=root, capture_output=True, text=True, timeout=10)
            observations.append({'engine':'Fino Lua 5.4','mode':mode,'status':r.returncode,
                                 'stdout':r.stdout,'stderr':r.stderr})
            if mode == 'default-help':
                assert r.returncode == 0 and 'DEFAULT_BEFORE' in r.stdout and 'Usage:' in r.stdout, r
                assert 'DEFAULT_AFTER' not in r.stdout and not r.stderr, r
            elif mode == 'default-error':
                assert r.returncode == 1 and r.stdout == 'DEFAULT_BEFORE\n' and 'unknown option' in r.stderr, r
                assert 'DEFAULT_AFTER' not in r.stdout, r
            else:
                assert r.returncode == 0 and r.stdout.startswith('ARGPARSE_SAFE:') and not r.stderr, r
        lua = shutil.which('lua')
        if lua:
            version = subprocess.run([lua, '-v'], capture_output=True, text=True, timeout=10)
            r = subprocess.run([lua, str(root / 'probe.lua'), str(copied / 'argparse.lua'), 'safe'],
                               cwd=root, capture_output=True, text=True, timeout=10)
            observations.append({'engine':lua,'version':version.stdout + version.stderr,
                                 'mode':'safe','status':r.returncode,'stdout':r.stdout,'stderr':r.stderr})
            assert r.returncode == 0 and r.stdout.startswith('ARGPARSE_SAFE:') and not r.stderr, r
    destination = os.environ.get('FINO_CLI_DESIGN_EVIDENCE')
    if destination:
        Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print(json.dumps(observations, indent=2))
    print('CLI design probe passed: pinned bytes/license, relocated source, default exit hazards and effect-free configured parsing')


if __name__ == '__main__':
    check()
