"""Check/reproduce the two-line Test.Builder host-stream compatibility patch."""
import argparse
import difflib
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / 'vendor/testmore'


def check(write=False):
    manifest_bytes = (PACKAGE / 'manifest.json').read_bytes()
    if hashlib.sha256(manifest_bytes).hexdigest() != 'f627f284a395ef41a8e82854ea5bc7687472215fda265eb0d4812bb218ec23d3':
        raise ValueError('immutable upstream manifest changed')
    manifest = json.loads(manifest_bytes)
    if manifest['revision'] != 'f770bd642bac24d381d648ffec330c1f9e1110e5':
        raise ValueError('unexpected upstream revision')
    for name, digest in manifest['files'].items():
        path = PACKAGE / name
        if path.is_symlink():
            raise ValueError(f'upstream file is a symlink ({name})')
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'upstream SHA-256 mismatch ({name})')
        blob = b'blob ' + str(len(data)).encode() + b'\0' + data
        if hashlib.sha1(blob).hexdigest() != manifest['git_blobs'][name]:
            raise ValueError(f'upstream Git blob mismatch ({name})')
    upstream = (PACKAGE / 'src/Test/Builder.lua').read_bytes()
    compat = PACKAGE / 'compat'
    patch = (compat / 'host-streams.patch').read_bytes()
    relationship = json.loads((compat / 'manifest.json').read_text())
    if relationship['policy'] != 'host-streams-1':
        raise ValueError('unexpected compatibility policy')
    if relationship['upstream_revision'] != manifest['revision']:
        raise ValueError('compatibility upstream revision mismatch')
    if relationship['upstream_blob'] != manifest['git_blobs']['src/Test/Builder.lua']:
        raise ValueError('compatibility upstream blob mismatch')
    with tempfile.TemporaryDirectory(prefix='fino Builder patch café ') as tmp:
        target = Path(tmp) / 'Test/Builder.lua'
        target.parent.mkdir()
        target.write_bytes(upstream)
        result = subprocess.run(
            ['git', 'apply', '--no-index', '--whitespace=nowarn', '--',
             str(compat / 'host-streams.patch')], cwd=tmp,
            capture_output=True, text=True, timeout=10)
        if result.returncode != 0:
            raise ValueError(f'patch application failed ({result.stderr.strip()})')
        derived = target.read_bytes()
    removed = b"testout:setvbuf('no')\ntesterr:setvbuf('no')\n"
    if upstream.count(removed) != 1:
        raise ValueError('expected exactly one stream-buffering block')
    if derived != upstream.replace(removed, b'', 1):
        raise ValueError('patch exceeds the reviewed two-line scope')
    canonical = ''.join(difflib.unified_diff(
        upstream.decode().splitlines(keepends=True), derived.decode().splitlines(keepends=True),
        fromfile='a/Test/Builder.lua', tofile='b/Test/Builder.lua')).encode()
    if patch != canonical:
        raise ValueError('patch differs from the exact source-to-snapshot diff')
    hashes = {'upstream_sha256': hashlib.sha256(upstream).hexdigest(),
              'derived_sha256': hashlib.sha256(derived).hexdigest(),
              'patch_sha256': hashlib.sha256(patch).hexdigest()}
    if write:
        (compat / 'Test/Builder.lua').write_bytes(derived)
        relationship.update(hashes)
        (compat / 'manifest.json').write_text(json.dumps(relationship, indent=2) + '\n')
    if (compat / 'Test/Builder.lua').read_bytes() != derived:
        raise ValueError('derived snapshot needs regeneration')
    for name, value in hashes.items():
        if relationship[name] != value:
            raise ValueError(f'compatibility hash mismatch ({name})')
    return hashes


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--write', action='store_true', help='regenerate the derived source and hashes')
    check(parser.parse_args().write)
    print('Test.Builder source, notices, two-line patch and derived hashes verified.')
