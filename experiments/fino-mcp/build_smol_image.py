"""Bake the Fino runtime and file-summary modules into a local Smol pack."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import uuid

HERE = Path(__file__).resolve().parent
GUEST = HERE / "target/smol-guest/aarch64-unknown-linux-musl/debug/fino"
PACK = HERE / "target/smol-images/fino-runtime.smolmachine"
RESOURCES = (
    "clients/fino/mcp.luau", "clients/typed/file-summary-tool.luau", "scripts/summary-cli.luau",
    "tools/file-summary.clj", "tools/file-summary.luau", "tools/summary.luau",
)


def bake(engine, guest, output, analyzer=None):
    if output.suffix != ".smolmachine":
        raise ValueError("expected an output ending in .smolmachine")
    if output.exists():
        raise FileExistsError(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    name = f"fino-bake-{uuid.uuid4().hex}"

    def smol(*args, timeout=120):
        subprocess.run([engine, *args], check=True, timeout=timeout)

    with tempfile.TemporaryDirectory(dir=output.parent, prefix=".bake-") as tmp:
        root = Path(tmp)
        modules = root / "modules"
        for name_in_guest in RESOURCES:
            dst = modules / name_in_guest
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(HERE / name_in_guest, dst)
        smol("machine", "create", "--name", name, "--image", "alpine:3.22")
        try:
            smol("machine", "start", "--name", name)
            smol("machine", "cp", "--mode", "755", guest, f"{name}:/usr/local/bin/fino")
            if analyzer:
                smol("machine", "cp", "--mode", "755", analyzer, f"{name}:/usr/local/bin/luau-analyze")
            smol("machine", "cp", modules, f"{name}:/opt/fino")
            smol("machine", "exec", "--name", name, "--", "fino", "-e", "(+ 1 1)")
            smol("machine", "stop", "--name", name)
            smol("pack", "create", "--from-vm", name, "--cpus", "1", "--mem", "512", "--output", root / "runtime", timeout=300)
        finally:
            smol("machine", "delete", "--name", name, "--force")
        # Publish the completed sidecar atomically. Named machines boot it directly.
        os.link(root / "runtime.smolmachine", output)
    print(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--guest", type=Path, default=GUEST)
    parser.add_argument("--output", type=Path, default=PACK)
    parser.add_argument("--analyzer", type=Path, help="Linux luau-analyze to support packed save.publish")
    args = parser.parse_args()
    bake(args.engine.resolve(strict=True), args.guest.resolve(strict=True), args.output.resolve(),
         args.analyzer.resolve(strict=True) if args.analyzer else None)
