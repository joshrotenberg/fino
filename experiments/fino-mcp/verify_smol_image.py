"""Run the published tool on different inputs in two fresh VMs from one pack."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

from build_smol_image import HERE, PACK
from verify_smol import PUBLISHED, observed


def verify(host, pack, engine):
    env = dict(os.environ, SMOLVM=str(engine), PATH=str(host.parent) + os.pathsep + os.environ["PATH"])
    script = HERE / "scripts/smol/packed-word-count.luau"
    subprocess.run([host, "check", script], check=True, env=env)
    with pack.open("rb") as stream:
        before = hashlib.file_digest(stream, "sha256").hexdigest()
    names = set()
    with tempfile.TemporaryDirectory(prefix="fino-packed-") as tmp:
        notes = Path(tmp) / "notes.txt"
        for text, count in [("alpha café\r\n\ntwo\twords", 4), ("two words", 2)]:
            notes.write_bytes(text.encode())
            baseline = subprocess.run([host, PUBLISHED, tmp, notes.name], env=env,
                                      capture_output=True, text=True, check=True, timeout=20)
            assert (baseline.stdout, baseline.stderr) == (f"{count}\n", ""), baseline
            with observed([host, script, pack, PUBLISHED, notes], engine, env) as (proc, name):
                assert name not in names, name
                names.add(name)
                out, err = proc.communicate(timeout=45)
                assert proc.returncode == 0 and err == "", (out, err)
                assert json.loads(out) == dict(stdout=baseline.stdout, stderr=baseline.stderr,
                                               exit_code=baseline.returncode), out
                print(f"Fresh VM {name} matched host word count {count}.")
    with pack.open("rb") as stream:
        assert hashlib.file_digest(stream, "sha256").hexdigest() == before
    print(f"Reused {pack.name} ({pack.stat().st_size:,} bytes, sha256 {before}).")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, default=HERE / "target/debug/fino")
    parser.add_argument("--pack", type=Path, default=PACK)
    parser.add_argument("--engine", type=Path, required=True)
    args = parser.parse_args()
    verify(args.host.resolve(strict=True), args.pack.resolve(strict=True), args.engine.resolve(strict=True))
