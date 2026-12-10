"""Measure OCI pack preparation and serial offline MCP sessions on arm64."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import sys
import tempfile
from threading import Event
from time import monotonic

from verify import ENGINE_VERSION, EXPECTED, HERE, offline_guest, offline_launch, publish, run, sha256

# Docker Official Image Alpine 3.22.8, linux/arm64 child manifest.
IMAGE = "docker.io/library/alpine@sha256:e233f2058b0628266762f745a2c17e623b418e0090f47d223909d1f9a7d4367e"
RELEASE = "3.22.8"
REPEATS = 5


def prepare(engine, root):
    state = root / "pack-state"
    staging = root / "pack-staging"
    staging.mkdir()
    target = root / "base"
    started = monotonic()
    run(
        engine, "pack", "create", "--state-dir", state, "--staging-dir", staging,
        "--image", IMAGE, "--oci-platform", "linux/arm64", "--cpus", "1", "--mem", "512",
        "--output", target, timeout=180,
    )
    elapsed = round((monotonic() - started) * 1000, 1)
    if json.loads(run(engine, "machine", "ls", "--state-dir", state, "--json")) != []:
        raise ValueError("the pack builder left a machine in its private engine state")
    return target.with_suffix(".smolmachine"), elapsed


def observe_workspace(scratch, done):
    while not done.is_set():
        if any(path.is_dir() for path in scratch.glob("fino-offline-*")):
            return True
        done.wait(0.01)
    return False


def time_session(runner, entry, argv, scratch):
    env = {**os.environ, "TMPDIR": str(scratch)}
    done = Event()
    with ThreadPoolExecutor(max_workers=1) as workers:
        observed = workers.submit(observe_workspace, scratch, done)
        started = monotonic()
        try:
            report = json.loads(run(runner, "--mcp", entry, *argv, env=env))
            elapsed = round((monotonic() - started) * 1000, 1)
        finally:
            done.set()
        if not observed.result():
            raise ValueError("did not observe a native launcher workspace during the session")
    # The native launcher removes its workspace after verifying guest deletion.
    scratch.rmdir()
    return report, elapsed


def measure(engine, runner, guest_runner, root):
    if run(engine, "--version").strip() != ENGINE_VERSION:
        raise ValueError(f"expected {ENGINE_VERSION}")
    entry = HERE / "replay.luau"
    run(runner, "--mcp", "check", entry)
    payload = root / "payload"
    data = payload / "data"
    data.mkdir(parents=True)
    (data / "notes.txt").write_bytes(b"one two\n\nlast word")
    (payload / "outside-grant.txt").touch()
    artifact = publish(runner, root, payload)
    expected = json.loads(run(
        runner, "--mcp", entry, runner, "--mcp", "mcp", "serve", "--root", data, "--artifact", artifact,
    ))
    if expected["value"] != EXPECTED or not (expected["rejected_missing"] and expected["rejected_traversal"]):
        raise ValueError(f"unexpected local baseline: {expected!r}")
    # The host root contains a real file withheld from the guest input list.
    (data / "private.txt").write_text("not selected as input")

    pack, prepare_ms = prepare(engine, root)
    pack_digest = sha256(pack)
    argv = offline_launch(runner, engine, pack, pack_digest, guest_runner, artifact, data)

    sessions = []
    for index in range(REPEATS + 1):
        scratch = root / f"session-{index}"
        scratch.mkdir()
        report, elapsed = time_session(runner, entry, argv, scratch)
        if report != expected:
            raise ValueError(f"session {index} disagreed with the local baseline: {report!r}")
        sessions.append(elapsed)

    # Inspect the release only after timing, so the first timed guest is the first boot of this pack.
    with offline_guest(engine, pack) as (command, _):
        release = run(*command("cat", "/etc/alpine-release")).strip()
    if release != RELEASE:
        raise ValueError(f"expected Alpine {RELEASE}, got {release!r}")
    if sha256(pack) != pack_digest:
        raise ValueError("the offline sessions changed the base pack")
    return {
        "host_os": platform.platform(),
        "engine": ENGINE_VERSION,
        "image": IMAGE,
        "guest_release": release,
        "pack_sha256": pack_digest,
        "pack_bytes": pack.stat().st_size,
        "runner_sha256": sha256(runner),
        "guest_runner_sha256": sha256(guest_runner),
        "artifact_sha256": sha256(artifact),
        "prepare_ms": prepare_ms,
        "first_session_ms": sessions[0],
        "repeat_session_ms": sessions[1:],
        "repeat_median_ms": statistics.median(sessions[1:]),
        "file_summary": expected["value"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("runner", "guest-runner", "engine"):
        parser.add_argument(f"--{option}", type=Path, required=True)
    args = parser.parse_args()
    if platform.machine() not in {"arm64", "aarch64"}:
        parser.error("the pinned pack requires an arm64 host")

    root = Path(tempfile.mkdtemp(prefix="fino-pack-timing-")).resolve()
    try:
        result = measure(
            args.engine.resolve(strict=True), args.runner.resolve(strict=True),
            args.guest_runner.resolve(strict=True), root,
        )
        shutil.rmtree(root)
    except (Exception, KeyboardInterrupt):
        print(f"Pack timing workspace retained at {root}", file=sys.stderr)
        raise
    print(json.dumps(result, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
