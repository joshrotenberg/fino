"""Check provenance validation and write ownership under Python optimization."""
import difflib
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = (
    {'name': 'toml', 'script': 'toml_compat.py', 'package': 'tinytoml',
     'source': 'tinytoml.lua', 'derived': 'compat/tinytoml.lua',
     'patch': 'compat/numeric-errors.patch'},
    {'name': 'builder', 'script': 'testbuilder_compat.py', 'package': 'testmore',
     'source': 'src/Test/Builder.lua', 'derived': 'compat/Test/Builder.lua',
     'patch': 'compat/host-streams.patch'},
)
MODES = (
    ('normal', [], None, 0),
    ('-O', ['-O'], None, 1),
    ('-OO', ['-OO'], None, 2),
    ('environment-1', [], '1', 1),
    ('environment-2', [], '2', 2),
)


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def snapshot(package):
    files = {}
    for path in package.rglob('*'):
        name = path.relative_to(package).as_posix()
        if path.is_symlink():
            files[name] = {'symlink': os.readlink(path)}
        elif path.is_file():
            files[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    return files


def mutations(spec):
    original_error = 'ValueError: immutable upstream source changed'
    revision_error = 'ValueError: unexpected upstream revision'
    blob_error = 'ValueError: upstream blob mismatch'
    if spec['name'] == 'builder':
        original_error = 'ValueError: upstream SHA-256 mismatch'
        revision_error = 'ValueError: compatibility upstream revision mismatch'
        blob_error = 'ValueError: compatibility upstream blob mismatch'
    cases = [
        ('original', False, original_error),
        ('derived', True, 'ValueError: derived snapshot needs regeneration'),
        ('missing-derived', True, 'FileNotFoundError:'),
        ('invalid-patch', False, 'ValueError: patch application failed'),
        ('noncanonical-patch', False, 'ValueError: patch differs'),
        ('upstream_revision', False, revision_error),
        ('upstream_blob', False, blob_error),
        ('upstream_sha256', True, 'ValueError: compatibility hash mismatch (upstream_sha256)'),
        ('derived_sha256', True, 'ValueError: compatibility hash mismatch (derived_sha256)'),
        ('patch_sha256', True, 'ValueError: compatibility hash mismatch (patch_sha256)'),
        ('invalid-json', False, 'JSONDecodeError:'),
        ('missing-hash', True, "KeyError: 'derived_sha256'"),
        ('missing-reference', False, "KeyError: 'upstream_revision'"),
    ]
    if spec['name'] == 'builder':
        cases += [
            ('policy', False, 'ValueError: unexpected compatibility policy'),
            ('original-manifest', False, 'ValueError: immutable upstream manifest changed'),
            ('source-symlink', False, 'ValueError: upstream file is a symlink'),
            ('patch-scope', False, 'ValueError: patch exceeds the reviewed two-line scope')]
        manifest = json.loads((ROOT / 'vendor/testmore/manifest.json').read_text())
        for name in manifest['files']:
            if name != spec['source']:
                cases.append(('original-file/' + name, False, original_error))
                cases.append(('symlink-file/' + name, False, 'ValueError: upstream file is a symlink'))
    return cases


def mutate(package, spec, case):
    source = package / spec['source']
    derived = package / spec['derived']
    patch = package / spec['patch']
    relationship = package / 'compat/manifest.json'
    if case == 'original':
        source.write_bytes(source.read_bytes() + b'\n-- changed original\n')
    elif case.startswith('original-file/'):
        path = package / case.removeprefix('original-file/')
        path.write_bytes(path.read_bytes() + b'\nchanged original\n')
    elif case == 'derived':
        derived.write_bytes(derived.read_bytes() + b'\n-- changed derived\n')
    elif case == 'missing-derived':
        derived.unlink()
    elif case == 'invalid-patch':
        patch.write_bytes(b'not a patch\n')
    elif case == 'noncanonical-patch':
        patch.write_bytes(patch.read_bytes() + b'\n')
    elif case == 'patch-scope':
        changed = derived.read_bytes() + b'\n-- extra unreviewed change\n'
        patch.write_text(''.join(difflib.unified_diff(
            source.read_text().splitlines(keepends=True),
            changed.decode().splitlines(keepends=True),
            fromfile='a/Test/Builder.lua', tofile='b/Test/Builder.lua')))
    elif case == 'original-manifest':
        path = package / 'manifest.json'
        path.write_bytes(path.read_bytes() + b'\n')
    elif case == 'source-symlink' or case.startswith('symlink-file/'):
        path = source if case == 'source-symlink' else package / case.removeprefix('symlink-file/')
        retained = path.with_name(path.name + '.retained')
        path.rename(retained)
        path.symlink_to(retained)
    elif case == 'invalid-json':
        relationship.write_text('{')
    else:
        value = json.loads(relationship.read_text())
        if case in ('missing-hash', 'missing-reference'):
            key = 'derived_sha256' if case == 'missing-hash' else 'upstream_revision'
            del value[key]
        else:
            value[case] = 'changed'
        relationship.write_text(json.dumps(value, indent=2) + '\n')


WRITE_FAILURE = """
import importlib.util
from pathlib import Path
import sys
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('compatibility', sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
target = Path(sys.argv[2]).resolve()
method = sys.argv[3]
original = getattr(Path, method)

def write(path, *args, **kwargs):
    if path.resolve() == target:
        raise OSError('owned write failed ' + str(target))
    return original(path, *args, **kwargs)

with patch.object(Path, method, write):
    module.check(write=True)
"""

IMPORTED_CHECK = """
import importlib.util
import json
import sys

spec = importlib.util.spec_from_file_location('compatibility', sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
print(json.dumps(module.check(), sort_keys=True))
"""


def check():
    observations = []
    destination = os.environ.get('FINO_PROVENANCE_EVIDENCE')
    try:
        with tempfile.TemporaryDirectory(prefix='fino provenance ; ? café ') as tmp:
            root = Path(tmp).resolve()
            require(not root.resolve().is_relative_to(ROOT.resolve()), 'fixture is inside checkout')
            for mode, flags, optimization, level in MODES:
                env = dict(os.environ, PYTHONDONTWRITEBYTECODE='1')
                env.pop('PYTHONOPTIMIZE', None)
                if optimization is not None:
                    env['PYTHONOPTIMIZE'] = optimization
                prefix = [sys.executable, *flags]
                actual = subprocess.run(prefix + ['-c', 'import sys; print(sys.flags.optimize)'],
                                        env=env, capture_output=True, text=True, timeout=10)
                require(actual.returncode == 0 and actual.stdout == str(level) + '\n'
                        and not actual.stderr, repr(actual))
                for spec in PACKAGES:
                    supply = root / (spec['name'] + '-' + mode)
                    script = supply / 'scripts' / spec['script']
                    script.parent.mkdir(parents=True)
                    shutil.copy2(ROOT / 'scripts' / spec['script'], script)
                    package = supply / 'vendor' / spec['package']
                    baseline = ROOT / 'vendor' / spec['package']
                    genuine = snapshot(baseline)

                    def reset():
                        if package.exists():
                            shutil.rmtree(package)
                        shutil.copytree(baseline, package)

                    def invoke(label, args, success, error=None):
                        result = subprocess.run(prefix + args, cwd=root, env=env,
                                                capture_output=True, text=True, timeout=20)
                        observations.append({
                            'package': spec['name'], 'mode': mode, 'optimization': level,
                            'case': label, 'status': result.returncode,
                            'stdout': result.stdout, 'stderr': result.stderr})
                        require(result.returncode == (0 if success else 1), repr(observations[-1]))
                        if success:
                            require(not result.stderr, repr(observations[-1]))
                        else:
                            require(not result.stdout, repr(observations[-1]))
                            require(error and result.stderr and
                                    error in result.stderr.rstrip().splitlines()[-1],
                                    repr(observations[-1]))
                        return result

                    reset()
                    invoke('genuine-check', [str(script)], True)
                    require(snapshot(package) == genuine, 'check wrote package files')
                    invoke('genuine-write', [str(script), '--write'], True)
                    require(snapshot(package) == genuine, 'genuine write changed canonical bytes')
                    imported = invoke('imported-check', ['-c', IMPORTED_CHECK, str(script)], True)
                    relationship = json.loads((package / 'compat/manifest.json').read_text())
                    require(json.loads(imported.stdout) == {
                        key: relationship[key] for key in
                        ('upstream_sha256', 'derived_sha256', 'patch_sha256')},
                        'imported check returned unexpected hashes')
                    for case, repairable, error in mutations(spec):
                        reset()
                        mutate(package, spec, case)
                        before = snapshot(package)
                        invoke(case + '-check', [str(script)], False, error)
                        require(snapshot(package) == before, 'failed check wrote package files')
                        invoke(case + '-write', [str(script), '--write'], repairable, error)
                        if repairable:
                            # Re-added hash keys keep dict insertion order, so compare JSON values.
                            repaired = snapshot(package)
                            repaired['compat/manifest.json'] = genuine['compat/manifest.json']
                            require(repaired == genuine, 'write failed to regenerate source bytes')
                            require(json.loads((package / 'compat/manifest.json').read_text()) ==
                                    json.loads((baseline / 'compat/manifest.json').read_text()),
                                    'write failed to regenerate relationship fields')
                            invoke(case + '-recheck', [str(script)], True)
                        else:
                            require(snapshot(package) == before, 'rejected write changed package files')
                    for name, method in ((spec['derived'], 'write_bytes'),
                                         ('compat/manifest.json', 'write_text')):
                        reset()
                        derived = package / spec['derived']
                        derived.write_bytes(derived.read_bytes() + b'\n-- stale snapshot\n')
                        before = snapshot(package)
                        target = package / name
                        invoke('write-error/' + name,
                               ['-c', WRITE_FAILURE, str(script), str(target), method],
                               False, 'OSError: owned write failed ' + str(target))
                        if method == 'write_text':
                            before[spec['derived']] = genuine[spec['derived']]
                        require(snapshot(package) == before, 'unexpected state after owned write failure')
    finally:
        if destination:
            Path(destination).write_text(json.dumps(observations, indent=2) + '\n')
    print('Provenance checks passed across five Python modes with genuine, tampered, '
          'regenerated and partial-write trees (' + str(len(observations)) + ' processes).')


if __name__ == '__main__':
    check()
