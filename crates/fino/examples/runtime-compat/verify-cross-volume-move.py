"""Verify cross-volume Fino moves on two writable POSIX filesystems."""

import argparse
import errno
import os
from pathlib import Path
import resource
import shutil
import signal
import subprocess
import tempfile


SCRIPT = Path(__file__).with_name("fino-cross-volume-move.luau").resolve()
PAYLOAD = bytes(range(256)) * 512
PREVIOUS = b"original destination\x00\xff\n"


def limit_file_size():
    signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
    resource.setrlimit(resource.RLIMIT_FSIZE, (1024, 1024))


def invoke(fino, source, destination, overwrite=False, fault=False):
    args = [fino, SCRIPT, source, destination]
    if overwrite:
        args.append("overwrite")
    return subprocess.run(
        args, capture_output=True, text=True, timeout=15,
        preexec_fn=limit_file_size if fault else None,
    )


def identity(path):
    metadata = path.lstat()
    return metadata.st_dev, metadata.st_ino


def expect_failure(result, error_number):
    assert result.returncode > 0 and f"(os error {error_number})" in result.stderr, result


def assert_missing(path):
    assert not os.path.lexists(path), path


def verify(fino, source_root, destination_root):
    source, destination = source_root / "entry", destination_root / "entry"
    source.write_bytes(PAYLOAD)
    source.chmod(0o751)
    result = invoke(fino, source, destination)
    assert result.returncode == 0, result
    assert_missing(source)
    assert destination.read_bytes() == PAYLOAD
    assert destination.stat().st_mode & 0o777 == 0o751
    print("New destination: full binary copy, original removed, Unix mode preserved")

    source.write_bytes(PAYLOAD)
    destination.write_bytes(PREVIOUS)
    source_id, dest_id = identity(source), identity(destination)
    collision = invoke(fino, source, destination)
    assert collision.returncode > 0 and (
        f"(os error {errno.EEXIST})" in collision.stderr
        or "destination already exists" in collision.stderr
    ), collision
    assert identity(source) == source_id and source.read_bytes() == PAYLOAD
    assert identity(destination) == dest_id and destination.read_bytes() == PREVIOUS

    failed = invoke(fino, source, destination, overwrite=True, fault=True)
    expect_failure(failed, errno.EFBIG)
    assert identity(source) == source_id and source.read_bytes() == PAYLOAD
    assert identity(destination) == dest_id and destination.read_bytes() == PREVIOUS
    assert set(destination_root.iterdir()) == {destination}
    print("Forced copy failure with overwrite: original source and destination entries survived")

    destination.unlink()
    expect_failure(invoke(fino, source, destination, fault=True), errno.EFBIG)
    assert identity(source) == source_id and source.read_bytes() == PAYLOAD
    assert not any(destination_root.iterdir()), list(destination_root.iterdir())
    print("Forced copy failure with a new destination: source survived and no entry was published")

    destination.write_bytes(PREVIOUS)
    result = invoke(fino, source, destination, overwrite=True)
    assert result.returncode == 0, result
    assert_missing(source)
    assert destination.read_bytes() == PAYLOAD
    assert set(destination_root.iterdir()) == {destination}
    print("Retry: complete replacement published and original source removed")

    source_target, destination_target = source_root / "source-target", destination_root / "old-target"
    source_target.write_bytes(PAYLOAD)
    destination_target.write_bytes(PREVIOUS)
    source.symlink_to(source_target.name)
    destination.unlink()
    destination.symlink_to(destination_target.name)
    result = invoke(fino, source, destination, overwrite=True)
    assert result.returncode == 0, result
    assert_missing(source)
    assert destination.readlink() == Path(source_target.name)
    assert_missing(destination_root / source_target.name)
    assert source_target.read_bytes() == PAYLOAD and destination_target.read_bytes() == PREVIOUS
    assert set(destination_root.iterdir()) == {destination, destination_target}
    print("Symlink move: link text preserved, new relative link dangling, both targets untouched")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", required=True, help="path to the Fino binary")
    parser.add_argument("--source-root", type=Path, default=Path(tempfile.gettempdir()))
    parser.add_argument("--destination-root", type=Path, required=True)
    args = parser.parse_args()
    fino = shutil.which(args.fino)
    if fino is None:
        parser.error(f"executable not found: {args.fino}")
    if args.source_root.stat().st_dev == args.destination_root.stat().st_dev:
        parser.error("source and destination roots must be on different filesystems")
    with (
        tempfile.TemporaryDirectory(prefix="fino-cross-source-", dir=args.source_root) as source,
        tempfile.TemporaryDirectory(prefix="fino-cross-destination-", dir=args.destination_root) as destination,
    ):
        verify(Path(fino).resolve(), Path(source).resolve(), Path(destination).resolve())


if __name__ == "__main__":
    main()
