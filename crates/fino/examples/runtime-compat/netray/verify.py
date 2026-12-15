"""Verify the pinned NetRay compiler migration with locally supplied inputs."""

import argparse
import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

REVISION = "bf31a779fe8d24743d611206d092f97a3c0e950d"
ARCHIVE_SHA = "024883e3c32005b66905c5995b6f8f0d54d85d87522fea5461cf4ae29f2966e1"
SCHEMA = Path("Benchmark/RemoteScope.idl")
OUTPUT_HASHES = {
    "Server.luau": "b4206ff8ada8233e53f59fcdedd100e8efc969ab2df211c4ddd98bec68f23260",
    "Client.luau": "3ea4071d02163e23440ced6697ef4c2a778d179bc1c429789937d611a9db84bd",
    "Types.luau": "81bbb11e62021312bbdd5e02513eaabb2ffabad633078fc6214bf22748d27095",
    "CompileInfo.txt": "ea9a171370dd377c738cc9adf50adb30b64383fba64969748f7c21bc9f3c6cea",
    "Schema.idl": "c60e008b61a145cd983e17133bf8d10e6ba4f46da4e2278ce16ea342ba41ed25",
}
LUNE_IMPORTS = b"""local fs = require("@lune/fs")
local process = require("@lune/process")
local stdio = require("@lune/stdio")
"""
EXIT_WRAPPER = b"""-- fino: script
local ctx, argv, outcome = ...
local fs, _, stdio = require("./cli-host")(ctx, argv)
require("./exit-host")(ctx, argv, outcome, function(process)
"""


def stage(archive, project):
    data = archive.read_bytes()
    if hashlib.sha256(data).hexdigest() != ARCHIVE_SHA:
        raise SystemExit("NetRay archive SHA-256 mismatch")
    prefix = f"NetRay-Compile-{REVISION}/"
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar:
            if not member.name.startswith(prefix):
                continue
            name = member.name.removeprefix(prefix)
            if not (name in ("LICENSE", "cli/netray.luau", SCHEMA.as_posix())
                    or (name.startswith("src/") and name.endswith(".luau"))):
                continue
            path = Path(name)
            if not member.isfile() or path.is_absolute() or ".." in path.parts:
                raise SystemExit(f"unexpected archive member: {member.name}")
            target = project / path
            target.parent.mkdir(parents=True, exist_ok=True)
            with tar.extractfile(member) as source:
                target.write_bytes(source.read())


def stage_cli(project, *, embedded=False):
    cli = project / "cli"
    original = (cli / "netray.luau").read_bytes()
    header, _, body = original.partition(b"\n")
    if header != b"--!strict" or body.count(LUNE_IMPORTS) != 1:
        raise SystemExit("unexpected NetRay CLI header or host imports")
    shutil.copyfile(Path(__file__).with_name("cli-host.luau"), cli / "cli-host.luau")
    if embedded:
        shutil.copyfile(Path(__file__).with_name("exit-host.luau"), cli / "exit-host.luau")
        entry = cli / "fino-exit.luau"
        entry.write_bytes(header + b"\n" + EXIT_WRAPPER
                          + body.replace(LUNE_IMPORTS, b"") + b"\nend)\n")
        return entry
    binding = b'local fs, process, stdio = require("./cli-host")(...)\n'
    entry = cli / "fino-netray.luau"
    entry.write_bytes(header + b"\n-- fino: script\n" + body.replace(LUNE_IMPORTS, binding))
    return entry


def compile_args(output):
    return ["compile", SCHEMA, "--out-dir", output, "--scope", "Research"]


def run(command, cwd, env=None, missing=False):
    result = subprocess.run(command, cwd=cwd, env=env, capture_output=True,
                            text=True, timeout=60)
    if missing:
        if result.returncode > 0 and "missing.idl" in result.stderr:
            return
    elif result.returncode == 0:
        return result.stdout
    raise SystemExit(
        f"{command} returned {result.returncode}\n{result.stdout}{result.stderr}"
    )


def compare_outputs(mode, output, reference):
    if {path.name for path in output.iterdir()} != reference.keys():
        raise SystemExit(f"{mode}: unexpected output files")
    for name, expected in reference.items():
        if (output / name).read_bytes() != expected:
            raise SystemExit(f"{mode}: {name} differs from Lune")


def verify_fino(mode, command, directory, schema, reference, env=None):
    output = directory / "output"
    run([*command, schema, output], directory, env)
    compare_outputs(mode, output, reference)

    rejected = directory / "missing-output"
    run([*command, "missing.idl", rejected], directory, env, missing=True)
    if rejected.exists():
        raise SystemExit(f"{mode}: created output directory for missing input")
    print(f"{mode}: four files match Lune, missing input rejected")


def verify_exits(host, fino, lune, project):
    def capture(command):
        return subprocess.run(command, cwd=project, capture_output=True, timeout=10)

    def expect(command, code, stdout, stderr):
        result = capture(command)
        if (result.returncode, result.stdout, result.stderr) != (code, stdout, stderr):
            raise SystemExit(f"unexpected status or stream bytes: {result!r}")

    bad = ["compile", SCHEMA, "--wut"]
    help_args = ["compile", "--help"]
    original = [lune, "run", "cli/netray.luau"]
    rejected = capture([*original, *bad])
    helped = capture([*original, *help_args])
    if (rejected.returncode, rejected.stdout, len(rejected.stderr)) != (1, b"", 433):
        raise SystemExit(f"unexpected Lune rejection: {rejected!r}")
    if (helped.returncode, len(helped.stdout), helped.stderr) != (0, 398, b""):
        raise SystemExit(f"unexpected Lune help: {helped!r}")

    entry = stage_cli(project, embedded=True)

    def check(name, argv, code, stdout, stderr, *, reuse=False):
        proof = project / f"{name}.log"
        flags = ["--reuse"] if reuse else []
        expect([host, *flags, entry, proof, *argv], code, stdout, stderr)
        lines = [f"entry returned {code}, same VM evaluated 17"]
        if reuse:
            lines.append("reused entry returned 0")
        lines.append("embedder guard dropped")
        if not proof.is_file() or proof.read_text().splitlines() != lines:
            raise SystemExit(f"{name}: missing or out-of-order embedding proof")

    check("rejection", bad, 1, b"", rejected.stderr)
    check("help", help_args, 0, helped.stdout, b"")
    check("reuse", bad, 1, helped.stdout, rejected.stderr, reuse=True)

    direct = project / "return-seven.luau"
    direct.write_bytes(b"--!strict\n-- fino: script\nreturn 7\n")
    expect([fino, direct], 0, b"", b"")
    print("embedding: rejection 1, nested help 0, VM reuse, cleanup and direct return 7 passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("archive", "lune", "fino"):
        parser.add_argument(f"--{flag}", type=Path, required=True)
    parser.add_argument("--scratch-parent", type=Path, required=True)
    parser.add_argument("--exit-host", type=Path, help="path to the embed_netray_exit example")
    args = parser.parse_args()
    archive, lune, fino = (path.resolve(strict=True)
                           for path in (args.archive, args.lune, args.fino))

    with tempfile.TemporaryDirectory(prefix="netray-", dir=args.scratch_parent.resolve()) as temp:
        scratch = Path(temp)
        project = scratch / "project"
        stage(archive, project)
        if run([lune, "--version"], scratch).strip() != "lune 0.11.2":
            raise SystemExit("expected Lune 0.11.2")
        lune_output = scratch / "lune-output"
        run([lune, "run", "cli/netray.luau", *compile_args(lune_output)], project)
        if {path.name for path in lune_output.iterdir()} != OUTPUT_HASHES.keys():
            raise SystemExit("Lune: unexpected output files")
        scopes = [line for line in (lune_output / "CompileInfo.txt").read_text().splitlines()
                  if line.startswith("RemoteScope = ")]
        if scopes != ['RemoteScope = "Foo"']:
            raise SystemExit(f"unexpected Lune effective scope: {scopes}")

        cli_reference = {}
        for name, expected_hash in OUTPUT_HASHES.items():
            payload = (lune_output / name).read_bytes()
            if hashlib.sha256(payload).hexdigest() != expected_hash:
                raise SystemExit(f"unexpected Lune SHA-256 for {name}")
            cli_reference[name] = payload
        print("Lune 0.11.2: five SHA-256 pins and effective scope Foo verified")

        cli_output = scratch / "fino-cli-output"
        run([fino, stage_cli(project), *compile_args(cli_output)], project)
        compare_outputs("direct CLI", cli_output, cli_reference)
        print("direct CLI: five files match Lune, including CompileInfo.txt with scope Foo")

        reference = {name: data for name, data in cli_reference.items()
                     if name != "CompileInfo.txt"}
        entry = project / "cli/fino-compile.luau"
        shutil.copyfile(Path(__file__).with_name("compile.luau"), entry)
        verify_fino("direct", [fino, entry], project, SCHEMA, reference)

        recipient = scratch / "recipient"
        recipient.mkdir()
        standalones = {}
        for mode, flags in (("source", []), ("bytecode", ["--bytecode"])):
            artifact = project / f"netray-{mode}"
            run([fino, "build", *flags, entry, "-o", artifact], project)
            relocated = recipient / mode
            relocated.mkdir()
            artifact.rename(relocated / "netray")
            shutil.copyfile(project / SCHEMA, relocated / SCHEMA.name)
            standalones[mode] = relocated

        if args.exit_host is not None:
            verify_exits(args.exit_host.resolve(strict=True), fino, lune, project)

        shutil.rmtree(project)
        standalone_env = dict(os.environ, PATH=str(recipient / "empty-path"))
        for mode, relocated in standalones.items():
            verify_fino(mode, [relocated / "netray"], relocated, SCHEMA.name, reference,
                        standalone_env)


if __name__ == "__main__":
    main()
