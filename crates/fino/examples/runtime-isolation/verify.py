"""Replay one .finomcp artifact locally and optionally in a pinned Smol pack."""

import argparse
from contextlib import contextmanager
from functools import partial
import hashlib
import json
import os
import select
import signal
from pathlib import Path
import shutil
import subprocess
import tempfile
from time import monotonic
from uuid import uuid4

import lifecycle

HERE = Path(__file__).resolve().parent
ENGINE_VERSION = "smolvm 1.37.5"
EXPECTED = {"file": "notes.txt", "bytes": 18, "lines": 3, "words": 4}
GUEST = "/tmp/fino-replay"


def run(*args, timeout=25, env=None):
    result = subprocess.run(args, capture_output=True, text=True, timeout=timeout, env=env)
    if result.returncode:
        raise ValueError(f"{args!r} exited {result.returncode}\n{result.stdout}{result.stderr}")
    return result.stdout


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def publish(runner, scratch, payload):
    artifacts = [payload / "file-summary.finomcp", scratch / "repeat.finomcp"]
    for index, artifact in enumerate(artifacts):
        source = scratch / f"source-{index}"
        for relative in ("mcp-file-summary/tool.luau", "file-summary/main.luau", "file-summary/types.luau"):
            output = source / relative
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(HERE.parent / relative, output)
        tool = source / "mcp-file-summary/tool.luau"
        run(runner, "--mcp", "mcp", "publish", "--fs-read", tool, "-o", artifact)
        shutil.rmtree(source)
    if artifacts[0].read_bytes() != artifacts[1].read_bytes():
        raise ValueError("separate input trees produced different artifacts")
    return artifacts[0]


def verify_engine(engine, pack, expected_pack):
    actual_version = run(engine, "--version").strip()
    if actual_version != ENGINE_VERSION:
        raise ValueError(f"expected {ENGINE_VERSION}, got {actual_version}")
    if sha256(pack) != expected_pack:
        raise ValueError("pack SHA-256 does not match the requested identity")


@contextmanager
def offline_guest(engine, pack):
    # Preserve only this verifier's engine state if deletion cannot be confirmed.
    state = Path(tempfile.mkdtemp(prefix="fino-replay-engine-"))
    name = f"fino-replay-{uuid4().hex}"
    storage = None

    def engine_command(command, *args):
        return engine, "machine", command, "--state-dir", state, *args

    def smol(command, *args):
        return run(*engine_command(command, *args))

    def inspect_machine():
        machines = json.loads(smol("ls", "--json"))
        return next((machine for machine in machines if machine["name"] == name), None)

    def check_policy():
        machine = inspect_machine()
        if machine is None or machine.get("network") is not False or any(
            machine.get(field, True) for field in ("mounts", "disks", "ports", "shared_folders", "credentials")
        ):
            raise ValueError("guest must have networking disabled and no attachments or credentials")

    def guest_command(*argv):
        return engine_command("exec", "--name", name, "--stream", "--timeout", "15s", "--", *argv)

    def copy_in(source, dest, mode):
        smol("cp", "--mode", mode, source, f"{name}:{dest}")

    try:
        smol("create", "--from", pack, "--name", name, "--cpus", "1", "--mem", "512")
        storage = Path(smol("data-dir", "--name", name).strip())
        check_policy()
        smol("start", "--name", name)
        check_policy()
        for flags in ((), ("-6",)):
            if run(*guest_command("ip", *flags, "route", "show", "default")).strip():
                raise ValueError("offline guest has a default route")
        yield guest_command, copy_in
    finally:
        try:
            if inspect_machine() is not None:
                smol("delete", "--name", name, "--force")
            if inspect_machine() is not None or (storage and storage.exists()):
                raise ValueError("guest or guest storage survived deletion")
            shutil.rmtree(state)
        except Exception as error:
            raise RuntimeError(f"could not confirm guest cleanup in {state}") from error


def offline_replay(open_guest, guest_runner, payload, artifact):
    guest_runner_digest = sha256(guest_runner)
    artifact_digest = sha256(artifact)
    started = monotonic()
    with open_guest() as (guest_command, copy_in):
        def guest(*argv):
            return run(*guest_command(*argv))

        guest("mkdir", "-p", f"{GUEST}/data")
        # An existing guest-only sibling distinguishes confinement from a missing file.
        guest("touch", f"{GUEST}/outside-grant.txt")
        for source, dest, mode in (
            (guest_runner, "fino", "755"),
            (artifact, artifact.name, "644"),
            (payload / "replay.luau", "replay.luau", "644"),
            (payload / "data/notes.txt", "data/notes.txt", "644"),
        ):
            copy_in(source, f"{GUEST}/{dest}", mode)
        path = f"{GUEST}/{artifact.name}"
        binary = f"{GUEST}/fino"
        actual = [line.split()[0] for line in guest("sha256sum", binary, path).splitlines()]
        if actual != [guest_runner_digest, artifact_digest]:
            raise ValueError("staged runner or artifact differs from its selected input")
        report = json.loads(guest(
            binary, "--mcp", f"{GUEST}/replay.luau",
            binary, "--mcp", "mcp", "serve", "--root", f"{GUEST}/data", "--artifact", path,
        ))
    return report, round((monotonic() - started) * 1000, 1), guest_runner_digest


def offline_launch(runner, engine, pack, pack_digest, guest_runner, artifact, data):
    return [
        runner, "--mcp", "mcp", "serve-offline",
        "--engine", engine, "--pack", pack, "--pack-sha256", pack_digest,
        "--guest-runner", guest_runner, "--artifact", artifact,
        "--root", data, "--input", "notes.txt",
    ]


def interrupt_launcher(argv, env):
    start = {
        "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": {"name": "fino-offline-verifier", "version": "1"},
        },
    }
    with subprocess.Popen(
        argv, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        start_new_session=True,
    ) as process:
        try:
            process.stdin.write((json.dumps(start) + "\n").encode())
            process.stdin.flush()
            deadline = monotonic() + 15
            response = bytearray()
            while b"\n" not in response:
                remaining = deadline - monotonic()
                if remaining <= 0 or not select.select([process.stdout], [], [], remaining)[0]:
                    raise ValueError("offline launcher did not reply to initialize")
                data = os.read(process.stdout.fileno(), 4096)
                if not data or len(response) + len(data) > 64 * 1024:
                    raise ValueError("offline launcher ended or exceeded the initialize frame limit")
                response.extend(data)
            reply = json.loads(response.split(b"\n", 1)[0])
            if reply.get("id") != 1 or "result" not in reply:
                raise ValueError(f"offline launcher initialize failed: {reply!r}")
            # Keep stdin open so the signal, not EOF, stops a live session.
            process.send_signal(signal.SIGINT)
            if process.wait(timeout=8) != 130:
                raise ValueError(f"offline launcher returned {process.returncode} after SIGINT")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("runner", "engine", "pack", "guest-runner"):
        parser.add_argument("--" + option, type=Path, required=option == "runner")
    parser.add_argument("--pack-sha256")
    parser.add_argument("--lifecycle", action="store_true", help="exercise guest faults and recovery")
    parser.add_argument("--stdio-bridge", action="store_true", help="qualify the native offline launcher")
    args = parser.parse_args()
    guest_options = (args.engine, args.pack, args.pack_sha256, args.guest_runner)
    if (args.lifecycle or args.stdio_bridge or any(guest_options)) and not all(guest_options):
        parser.error("offline replay needs --engine, --pack, --pack-sha256 and --guest-runner")

    runner = args.runner.resolve(strict=True)
    runner_digest = sha256(runner)
    run(runner, "--mcp", "check", HERE / "replay.luau")
    with tempfile.TemporaryDirectory(prefix="fino-replay-") as temp:
        root = Path(temp).resolve()
        payload = root / "payload"
        data = payload / "data"
        data.mkdir(parents=True)
        (data / "notes.txt").write_bytes(b"one two\n\nlast word")
        (root / "private.txt").write_bytes(b"not selected as input")
        (payload / "outside-grant.txt").touch()
        entry = payload / "replay.luau"
        shutil.copyfile(HERE / "replay.luau", entry)
        artifact = publish(runner, root, payload)

        started = monotonic()
        local = json.loads(run(
            runner, "--mcp", entry, runner, "--mcp", "mcp", "serve", "--root", data, "--artifact", artifact,
        ))
        local_ms = round((monotonic() - started) * 1000, 1)
        if local["value"] != EXPECTED or not (local["rejected_missing"] and local["rejected_traversal"]):
            raise ValueError(f"unexpected local report: {local}")
        evidence = {
            "artifact_sha256": sha256(artifact), "runner_sha256": runner_digest,
            "local_ms": local_ms, "report": local,
        }
        if all(guest_options):
            guest_runner = args.guest_runner.resolve(strict=True)
            engine = args.engine.resolve(strict=True)
            pack = args.pack.resolve(strict=True)
            verify_engine(engine, pack, args.pack_sha256)
            open_guest = partial(offline_guest, engine, pack)
            replay = partial(offline_replay, open_guest, guest_runner, payload, artifact)
            offline, offline_ms, guest_runner_digest = replay()
            if offline != local:
                raise ValueError(f"report mismatch: local {local!r}, guest {offline!r}")
            evidence.update(offline_ms=offline_ms, pack_sha256=args.pack_sha256,
                            engine=ENGINE_VERSION, guest_runner_sha256=guest_runner_digest)
            if args.lifecycle:
                evidence["lifecycle"] = lifecycle.qualify(open_guest, replay, local)
            if args.stdio_bridge:
                (data / "private.txt").write_bytes(b"omit this file even though it is in --root")
                scratch = Path(tempfile.mkdtemp(prefix="fino-offline-verify-")).resolve()
                launch = offline_launch(runner, engine, pack, args.pack_sha256, guest_runner, artifact, data)
                env = {**os.environ, "TMPDIR": str(scratch)}
                started = monotonic()
                result = json.loads(run(runner, "--mcp", entry, *launch, env=env))
                evidence["stdio_bridge_ms"] = round((monotonic() - started) * 1000, 1)
                if result != local:
                    raise ValueError(f"stdio bridge disagreed with the local result: {result!r}")
                # The launcher removes its workspace only after it verifies guest deletion.
                scratch.rmdir()
                scratch.mkdir()
                interrupt_launcher(launch, env)
                scratch.rmdir()
                evidence["stdio_bridge"] = "matched and cleaned up on EOF and SIGINT"
            if sha256(pack) != args.pack_sha256:
                raise ValueError("offline replay changed the base pack")
        print(json.dumps(evidence, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
