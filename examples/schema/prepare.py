"""Verify the pinned example dependency and prepare a new source or Lua tree."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent
REVISION = 'bb0f0441dcf58481c813bef2e3df6ddb4264726d'
MANIFEST_SHA256 = '6006c81ae79b71504787702c490b97b4f909c41176ee75112db133760fd3f4b5'
CONSUMER = ('run', 'schema_workspace', 'schema_repl')


def verify():
    package = ROOT / 'package'
    data = (package / 'manifest.json').read_bytes()
    if hashlib.sha256(data).hexdigest() != MANIFEST_SHA256:
        raise ValueError('dependency manifest does not match the pinned export')
    manifest = json.loads(data)
    if manifest['revision'] != REVISION:
        raise ValueError('unexpected dependency revision')
    expected = set(manifest['files']) | {'manifest.json'}
    actual = {p.relative_to(package).as_posix() for p in package.rglob('*') if p.is_file()}
    if actual != expected:
        raise ValueError('dependency file set differs from the export')
    for name, digest in manifest['files'].items():
        path = package / name
        if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError('dependency content mismatch: ' + name)
    return manifest


def prepare(out, mode, fino):
    manifest = verify()
    # Never overwrite an existing tree, including incomplete earlier effects.
    out.mkdir(parents=True, exist_ok=False)
    source = ROOT / 'package' / ('src' if mode == 'source' else 'lua')
    shutil.copytree(source / 'finocchio', out / 'finocchio')
    for name in ('LICENSE-MIT', 'LICENSE-APACHE', 'FENNEL-LICENSE'):
        shutil.copy2(ROOT / 'package' / name, out / name)
    shutil.copy2(ROOT / 'package/manifest.json', out / 'dependency-manifest.json')
    for name in CONSUMER:
        if mode == 'source':
            shutil.copy2(ROOT / (name + '.fnl'), out / (name + '.fnl'))
        else:
            subprocess.run([str(fino), '--compile', '-o', str(out / (name + '.lua')),
                            str(ROOT / (name + '.fnl'))], check=True)
    prepared = {'format': 1, 'mode': mode, 'dependency_revision': manifest['revision'],
                'dependency_manifest_sha256': MANIFEST_SHA256,
                'files': {p.relative_to(out).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                          for p in sorted(out.rglob('*')) if p.is_file()}}
    (out / 'prepared.json').write_text(json.dumps(prepared, indent=2, sort_keys=True) + '\n')
    print(json.dumps({'directory': str(out), 'mode': mode, 'revision': manifest['revision']}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--mode', choices=['source', 'lua'], default='source')
    parser.add_argument('--fino', type=Path, default=ROOT.parents[1] / 'target/debug/fino')
    args = parser.parse_args()
    prepare(args.out.resolve(), args.mode, args.fino.resolve())
