"""Run the published tool in a real local Smol VM, then audit its lifetime."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import subprocess
import tempfile
import time

from build_smol_image import RESOURCES

HERE = Path(__file__).resolve().parent
PUBLISHED = HERE / "scripts/published/word-count.tool.luau"


def engine_output(engine, *args):
    return subprocess.check_output([engine, "machine", *args], text=True, timeout=15)


@contextmanager
def observed(command, engine, env):
    before = set(engine_output(engine, "ls", "--quiet").splitlines())
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, env=env, start_new_session=True) as proc:
        name = None
        try:
            assert select.select([proc.stderr], [], [], 90)[0], "VM failed to become ready"
            marker = proc.stderr.readline().strip()
            assert re.fullmatch(r"fino-[0-9a-f]{32}", marker), marker + "\n" + proc.stderr.read()
            name = marker
            assert name not in before
            assert name in engine_output(engine, "ls", "--quiet").splitlines()
            storage = Path(engine_output(engine, "data-dir", "--name", name).strip())
            assert storage.is_dir(), storage
            yield proc, name
            assert proc.poll() is not None
            assert name not in engine_output(engine, "ls", "--quiet").splitlines(), name
            assert not storage.exists(), storage
            print(f"{name} removed from the engine and its storage directory deleted.")
        finally:
            if proc.poll() is None:
                os.killpg(proc.pid, signal.SIGINT)
                try:
                    proc.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
            if name and name not in before and name in engine_output(engine, "ls", "--quiet").splitlines():
                # Only tear down the fresh machine this invocation reported.
                engine_output(engine, "delete", "--name", name, "--force")


def verify(host, guest, engine):
    env = dict(os.environ, PATH=str(host.parent) + os.pathsep + os.environ["PATH"], SMOLVM=str(engine))
    script = HERE / "scripts/smol/word-count.luau"
    subprocess.run([host, "check", script], env=env, check=True)
    with tempfile.TemporaryDirectory(prefix="fino-smol-") as tmp:
        root = Path(tmp)
        payload = root / "payload"
        (payload / "bin").mkdir(parents=True)
        shutil.copy2(guest, payload / "bin/fino")
        shutil.copy2(PUBLISHED, payload / PUBLISHED.name)
        for name in RESOURCES:
            (payload / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(HERE / name, payload / name)
        notes = root / "notes.txt"
        notes.write_bytes("alpha café\r\n\ntwo\twords".encode())
        expected = subprocess.run([host, PUBLISHED, root, notes.name], env=env,
                                  capture_output=True, text=True, timeout=20)
        assert (expected.returncode, expected.stdout, expected.stderr) == (0, "4\n", ""), expected
        with observed([host, script, payload, notes], engine, env) as (proc, _):
            out, err = proc.communicate(timeout=60)
            assert proc.returncode == 0 and err == "", (out, err)
            report = json.loads(out)
            assert report["tool_digest"].split()[0] == hashlib.sha256(PUBLISHED.read_bytes()).hexdigest()
            assert report["default_route"] == ""
            assert report["result"] == dict(exit_code=expected.returncode, stdout=expected.stdout, stderr=expected.stderr), report
            print(f"Host and offline guest returned {report['result']}. Published script SHA-256 matched.")

    # Give the observer a live handle before raising an error or sending SIGINT.
    prefix = '''local smol = require("@fino/smol")
local ctx = ...
return smol.with_machine(ctx, {image = "alpine:3.22", network = false}, function(vm)
    ctx.io["write-error-line"](vm.name)
'''
    lisp_failure = """(let [smol (require "@fino/smol")]
  (smol.with_machine ctx {:target "local" :image "alpine:3.22" :network false}
    (fn [vm]
      ((get ctx.io "write-error-line") vm.name)
      (vm.write_file "/tmp/status" "started")
      (vm.exec ["sleep" "1"])
      (error "intentional callback error"))))"""
    sleeping = prefix + 'return vm.exec({"sh","-c","touch /tmp/sleep-started && exec sleep 120"})\nend)'
    for label, language, source in [("callback error", "fino", lisp_failure), ("SIGINT", "luau", sleeping)]:
        subprocess.run([host, "check", "--lang", language, "-e", source], check=True, env=env)
        with observed([host, "--lang", language, "-e", source], engine, env) as (proc, name):
            if label == "SIGINT":
                deadline = time.monotonic() + 10
                while subprocess.run([engine, "machine", "exec", "--name", name, "--", "test", "-f",
                                      "/tmp/sleep-started"], capture_output=True, timeout=5).returncode:
                    assert time.monotonic() < deadline, "sleep failed to start in guest"
                    time.sleep(0.05)
                os.killpg(proc.pid, signal.SIGINT)
            _, err = proc.communicate(timeout=20)
            assert proc.returncode != 0, err
            assert ("intentional callback error" if label == "callback error" else "interrupt") in err.lower(), err
            print(f"{label} unwound the callback.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", type=Path, default=HERE / "target/debug/fino")
    parser.add_argument("--guest", type=Path, default=HERE / "target/smol-guest/aarch64-unknown-linux-musl/debug/fino")
    parser.add_argument("--engine", type=Path, required=True, help="matching local smolvm engine")
    args = parser.parse_args()
    verify(args.host.resolve(strict=True), args.guest.resolve(strict=True), args.engine.resolve(strict=True))
