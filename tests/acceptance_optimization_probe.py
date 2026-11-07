"""Verify assertion-dependent gate entries stop before fixture effects under -O."""
import ast
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MESSAGE = ('Acceptance checks require enabled Python assertions. '
           'Remove -O/-OO and set PYTHONOPTIMIZE=0.\n')
INDEPENDENT = 'development_defaults_context_probe.py'
UNCONDITIONAL = {'provenance_probe.py', 'acceptance_optimization_probe.py'}
MODES = (
    ('-O', ['-O'], None, 1),
    ('-OO', ['-OO'], None, 2),
    ('environment-1', [], '1', 1),
    ('environment-2', [], '2', 2),
)

AUDITOR = """
import atexit
import json
import os
import sys

destination = os.environ['FINO_ACCEPTANCE_AUDIT']
events = []
recording = True
watched = {'os.fork', 'os.forkpty', 'os.posix_spawn', 'os.exec',
           'subprocess.Popen', 'os.mkdir', 'os.remove', 'os.rename',
           'os.rmdir', 'tempfile.mkdtemp', 'tempfile.mkstemp', 'shutil.copyfile'}
write_flags = os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND

def audit(event, args):
    if not recording:
        return
    if event in watched:
        events.append(event)
    elif event == 'open' and args[2] & write_flags:
        events.append(event)

def finish():
    global recording
    recording = False
    with open(destination, 'w') as stream:
        json.dump({'optimization': sys.flags.optimize, 'events': events}, stream)

sys.addaudithook(audit)
atexit.register(finish)
"""

CANARY = """
import os
from pathlib import Path
import subprocess
import sys

Path('canary-data').write_bytes(b'written')
Path('canary-directory').mkdir()
pid = os.fork()
if pid == 0:
    os._exit(0)
os.waitpid(pid, 0)
subprocess.run([sys.executable, '-S', '-c', 'pass'], check=True)
"""


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def gate_entries():
    text = (ROOT / 'ROADMAP.md').read_text()
    block = re.search(r'\x60{3}sh\n(\s*cargo test --offline --locked.*?)\n\s*\x60{3}', text, re.S)
    require(block is not None, 'missing ROADMAP gate')
    entries = []
    for line in block.group(1).splitlines():
        if line.strip().startswith('python3 '):
            parts = line.split()
            require(len(parts) == 2 and parts[1].startswith('tests/')
                    and parts[1].endswith('.py'), 'review Python gate command ' + line)
            entries.append(ROOT / parts[1])
    require(len(entries) == len(set(entries)), 'duplicate Python gate entry')
    require(UNCONDITIONAL <= {p.name for p in entries}, 'unconditional gate entry missing')
    return entries


def reaches_terminal(name, graph):
    pending = [name]
    seen = set()
    while pending:
        name = pending.pop()
        if name == 'terminal_pty':
            return True
        if name not in seen:
            seen.add(name)
            pending.extend(graph.get(name, []))
    return False


def check():
    require(os.access(ROOT / 'target/debug/fino', os.X_OK),
            'Build Fino first with cargo build --offline --locked --all-targets')
    entries = gate_entries()
    graph = {}
    for path in (ROOT / 'tests').glob('*.py'):
        tree = ast.parse(path.read_text())
        imports = []
        for node in tree.body:
            if isinstance(node, ast.ImportFrom):
                imports.append(node.module)
            elif isinstance(node, ast.Import):
                imports.extend(alias.name for alias in node.names)
        graph[path.stem] = imports
    guarded = []
    for path in entries:
        if path.name in UNCONDITIONAL:
            require(not any(isinstance(node, ast.Assert)
                            for node in ast.walk(ast.parse(path.read_text()))),
                    'unconditional entry contains assert ' + path.name)
        else:
            require(path.name == INDEPENDENT or reaches_terminal(path.stem, graph),
                    'gate entry needs a top-level assertion policy ' + path.name)
            guarded.append(path)
    require({'terminal_pty.py', INDEPENDENT} <= {p.name for p in guarded},
            'normal control entries missing')
    observations = []
    evidence = os.environ.get('FINO_ACCEPTANCE_OPTIMIZATION_EVIDENCE')
    try:
        with tempfile.TemporaryDirectory(prefix='fino Python acceptance ; ? café ') as tmp:
            root = Path(tmp).resolve()
            require(not root.is_relative_to(ROOT.resolve()), 'fixture inside checkout')
            site = root / 'site'
            site.mkdir()
            (site / 'sitecustomize.py').write_text(AUDITOR)
            caller = root / 'caller'
            caller.mkdir()
            scratch = root / 'tmp'
            scratch.mkdir()

            def invoke(label, path, flags, optimization, level, blocked):
                report = root / 'audit.json'
                report.unlink(missing_ok=True)
                env = dict(os.environ, PYTHONPATH=str(site), PYTHONDONTWRITEBYTECODE='1',
                           FINO_ACCEPTANCE_AUDIT=str(report), TMPDIR=str(scratch))
                for key in ('PYTHONOPTIMIZE', 'PYTHONHOME', 'PYTHONSTARTUP', 'PYTHONSAFEPATH'):
                    env.pop(key, None)
                if optimization is not None:
                    env['PYTHONOPTIMIZE'] = optimization
                try:
                    result = subprocess.run([sys.executable, *flags, str(path)], cwd=caller,
                                            env=env, capture_output=True, text=True,
                                            timeout=15 if blocked else 90)
                except subprocess.TimeoutExpired as error:
                    observations.append({'entry': path.name, 'mode': label, 'status': 'timeout',
                                         'stdout': repr(error.stdout), 'stderr': repr(error.stderr)})
                    raise
                require(report.is_file(), 'Python audit did not initialize ' + repr(result))
                audit = json.loads(report.read_text())
                record = {'entry': path.name, 'mode': label, 'status': result.returncode,
                          'stdout': result.stdout, 'stderr': result.stderr, 'audit': audit}
                observations.append(record)
                require(audit['optimization'] == level, repr(record))
                if blocked:
                    require(result.returncode == 1 and not result.stdout
                            and result.stderr == MESSAGE, repr(record))
                    require(not audit['events'], 'fixture effects before guard ' + repr(record))
                else:
                    require(result.returncode == 0 and not result.stderr, repr(record))
                    require(audit['events'], 'normal control did not exercise fixture effects')
                return audit

            canary = root / 'canary.py'
            canary.write_text(CANARY)
            audit = invoke('audit-canary', canary, [], '0', 0, False)
            require({'open', 'os.mkdir', 'os.fork', 'subprocess.Popen'} <= set(audit['events']),
                    'auditor missed real canary operations')
            for mode, flags, optimization, level in MODES:
                for path in guarded:
                    invoke(mode, path, flags, optimization, level, True)
            for mode, optimization in (('normal', None), ('environment-0', '0')):
                for name in ('terminal_pty.py', INDEPENDENT):
                    invoke(mode, ROOT / 'tests' / name, [], optimization, 0, False)
            require(set(p.name for p in caller.iterdir()) == {'canary-data', 'canary-directory'},
                    'guarded entries wrote into caller directory')
    finally:
        if evidence:
            Path(evidence).write_text(json.dumps({
                'guarded': [p.name for p in guarded],
                'unconditional': sorted(UNCONDITIONAL),
                'observations': observations}, indent=2) + '\n')
    print('Acceptance optimization checks passed for ' + str(len(guarded)) +
          ' entries in four optimized modes, four normal controls and a live audit canary.')


if __name__ == '__main__':
    check()
