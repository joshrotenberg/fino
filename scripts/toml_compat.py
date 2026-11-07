"""Reproduce/check the reviewed Lua compatibility snapshot from immutable source.

Git is a development-only patch applicator; generated Lua has no Git dependency.
Run without arguments to check, or --write after reviewing an edited patch.
"""
import argparse
import difflib
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
COMPAT = ROOT / 'vendor/tinytoml/compat'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check(write=False):
    upstream = (COMPAT.parent / 'tinytoml.lua').read_bytes()
    blob = hashlib.sha1(b'blob ' + str(len(upstream)).encode() + b'\0' + upstream).hexdigest()
    if blob != 'ef81455977faf10da76894b85a431252ba525da1':
        raise ValueError('immutable upstream source changed')
    patch = (COMPAT / 'numeric-errors.patch').read_bytes()
    manifest = json.loads((COMPAT / 'manifest.json').read_text())
    if manifest['upstream_revision'] != '5517aa5d398ae0c992799decc460ec253a62552a':
        raise ValueError('unexpected upstream revision')
    if manifest['upstream_blob'] != blob:
        raise ValueError('upstream blob mismatch')
    with tempfile.TemporaryDirectory(prefix='fino TOML patch café ') as tmp:
        root = Path(tmp)
        (root / 'tinytoml.lua').write_bytes(upstream)
        result = subprocess.run(['git', 'apply', '--no-index', '--whitespace=nowarn', '--', str(COMPAT / 'numeric-errors.patch')],
                                cwd=root, capture_output=True, text=True, timeout=15)
        if result.returncode != 0:
            raise ValueError(f'patch application failed ({result.stderr.strip()})')
        derived = (root / 'tinytoml.lua').read_bytes()
    canonical = ''.join(difflib.unified_diff(
        upstream.decode().splitlines(keepends=True), derived.decode().splitlines(keepends=True),
        fromfile='a/tinytoml.lua', tofile='b/tinytoml.lua')).encode()
    if patch != canonical:
        raise ValueError('patch differs from the exact source-to-snapshot diff')
    expected = {'upstream_sha256': digest(upstream), 'derived_sha256': digest(derived),
                'patch_sha256': digest(patch)}
    if write:
        (COMPAT / 'tinytoml.lua').write_bytes(derived)
        manifest.update(expected)
        (COMPAT / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
    if (COMPAT / 'tinytoml.lua').read_bytes() != derived:
        raise ValueError('derived snapshot needs regeneration')
    for name, value in expected.items():
        if manifest[name] != value:
            raise ValueError(f'compatibility hash mismatch ({name})')
    return expected


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--write', action='store_true', help='write the derived engine and hashes')
    check(parser.parse_args().write)
    print('TOML compatibility snapshot matches immutable source + exact patch + SHA-256 manifest.')
