"""Opt-in #12 fixture. Only the disposable project receives restored files."""

import gzip
from hashlib import sha256
from io import BytesIO
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile


SOURCE = "https://github.com/pesde-pkg/index synpixel/base64 3.0.1 luau lib.luau"
ARCHIVE = "68964b29d06481f69008c2f67a9b7a7df9a27e8567cc4284f08edf16cd18d889"
MODULE = "565a95281088c19543b21cda8149fdc1e0fb34cc5cca29c30678555eb27ada9c"
MAX_MODULE = 16 * 1024


def bounded(stream, limit):
    data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"fixture input exceeds {limit} bytes")
    return data


def lines(path):
    with path.open("rb") as stream:
        return bounded(stream, 512).decode("ascii").splitlines()


def read_member(blob):
    with gzip.GzipFile(fileobj=BytesIO(blob), mode="rb") as stream:
        raw = bounded(stream, 64 * 1024)
    with tarfile.open(fileobj=BytesIO(raw), mode="r:") as archive:
        # The pinned tar is flat. Reject alternate spellings such as ./lib.luau.
        entries = archive.getmembers()
        if any(not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", m.name) for m in entries):
            raise ValueError("expected flat archive names")
        matches = [m for m in entries if m.name == "lib.luau"]
        if len(matches) != 1:
            raise ValueError("expected exactly one lib.luau")
        member = matches[0]
        if member.type not in (tarfile.REGTYPE, tarfile.AREGTYPE) or member.sparse is not None:
            raise ValueError("expected a regular lib.luau")
        if not 0 < member.size <= MAX_MODULE:
            raise ValueError("invalid lib.luau size")
        with archive.extractfile(member) as stream:
            data = bounded(stream, MAX_MODULE)
        if len(data) != member.size:
            raise ValueError("truncated lib.luau")
        return data


def verified_module(project, cache):
    lock = lines(project / "codec.lock")
    if len(lock) != 3 or lock[0] != SOURCE or lines(project / "codec.request") != [SOURCE]:
        raise ValueError("source request differs from lock or fixture")
    _, archive_hash, module_hash = lock
    if not all(re.fullmatch("[0-9a-f]{64}", h) for h in (archive_hash, module_hash)):
        raise ValueError("expected lowercase SHA-256 digests")
    if archive_hash != ARCHIVE:
        raise ValueError("unexpected archive pin")

    path = cache / archive_hash
    if path.is_symlink() or not path.is_file():
        raise ValueError("missing locked archive or non-regular cache entry")
    with path.open("rb") as stream:
        blob = bounded(stream, 16 * 1024)
    if sha256(blob).hexdigest() != archive_hash:
        raise ValueError("archive SHA-256 mismatch")
    module = read_member(blob)
    if sha256(module).hexdigest() != module_hash:
        raise ValueError("module SHA-256 mismatch")
    return module


def restore(project, cache):
    module = verified_module(project, cache)
    vendor = project / "vendor"
    if vendor.is_symlink():
        raise ValueError("vendor must not be a symlink")
    vendor.mkdir(exist_ok=True)
    temp = tempfile.NamedTemporaryFile(dir=vendor, delete=False)
    try:
        with temp:
            temp.write(module)
        os.replace(temp.name, vendor / "codec.luau")
    finally:
        Path(temp.name).unlink(missing_ok=True)


def verify_bundles(project, fino):
    build = project.parent / "build"
    recipient = project.parent / "recipient"
    caller = project.parent / "caller"
    build.mkdir()
    recipient.mkdir()
    caller.mkdir()
    apps = []
    for mode, flags in (("source", []), ("bytecode", ["--bytecode"])):
        output = build / f"verify-{mode}"
        subprocess.run([fino, "build", *flags, "verify.luau", "-o", output],
                       cwd=project, check=True, stdin=subprocess.DEVNULL, timeout=30)
        apps.append(output.rename(recipient / output.name))

    sample = caller / "sample.txt"
    adjacent = recipient / sample.name
    shutil.copyfile(project / "sample.txt", sample)
    shutil.copyfile(sample, adjacent)
    shutil.rmtree(project)
    shutil.rmtree(build)
    if project.exists() or build.exists():
        raise AssertionError("expected the standalone build inputs to be removed")
    if set(recipient.iterdir()) != {*apps, adjacent} or set(caller.iterdir()) != {sample}:
        raise AssertionError("expected relocated executables and separate caller and adjacent files")

    check_bundle_runs(apps, recipient, has_sample=True)
    adjacent.unlink()
    check_bundle_runs(apps, recipient, has_sample=False)

    incorrect = b"sample beside the executable is not the caller file\n"
    adjacent.write_bytes(incorrect)
    check_bundle_runs(apps, caller, has_sample=True)
    if adjacent.read_bytes() != incorrect:
        raise AssertionError("the adjacent file changed during the caller-file runs")

    # Put valid data beside the executable to expose an unintended fallback.
    shutil.copyfile(sample, adjacent)
    sample.unlink()
    check_bundle_runs(apps, caller, has_sample=False)
    print("relocated source and bytecode codec checks passed")


def check_bundle_runs(apps, cwd, *, has_sample):
    for app in apps:
        result = subprocess.run([app], cwd=cwd, env={"PATH": ""}, capture_output=True,
                                stdin=subprocess.DEVNULL, timeout=30)
        if has_sample:
            expected = (0, b"codec.decode matched sample.txt\n", b"")
            passed = (result.returncode, result.stdout, result.stderr) == expected
        else:
            passed = (result.returncode == 1 and not result.stdout
                      and b'fs.read "sample.txt"' in result.stderr)
        if not passed:
            raise AssertionError(
                f"{app.name}: unexpected result in {cwd.name} with sample present={has_sample}: {result!r}"
            )


def exercise(project, cache, fino):
    reference = Path(__file__).resolve().parents[1] / "reference-project"
    shutil.copytree(reference, project)
    (project / "codec.request").write_text(f"{SOURCE}\n")
    lock = project / "codec.lock"
    lock.write_text(f"{SOURCE}\n{ARCHIVE}\n{MODULE}\n")
    (project / "fino.modules.toml").write_text('[aliases]\ncodec = "./vendor/codec.luau"\n')
    (project / "verify.luau").write_text("""--!strict
-- fino: script
local host = require("@fino/host")
local codec = require("codec")
local ctx = host.arguments(...)
local decoded = codec.decode(buffer.fromstring("dGVhCmNvZmZlZQo="))
assert(buffer.tostring(decoded) == ctx.fs.read("sample.txt"))
print("codec.decode matched sample.txt")
""")

    dest = project / "vendor" / "codec.luau"
    if dest.exists():
        raise AssertionError("expected a fresh project")
    restore(project, cache)
    original = dest.read_bytes()
    if sha256(original).hexdigest() != MODULE:
        raise AssertionError("wrong restored module")

    if fino:
        for entry in ("verify.luau", "main.luau", "tests/lines.test.luau"):
            subprocess.run([fino, "check", entry], cwd=project, check=True)
        subprocess.run([fino, "test", "--json"], cwd=project, check=True)
        subprocess.run([fino, "tasks", "run", "report"], cwd=project, check=True)

    # Reach the last validation step with a good archive and a bad member pin.
    before = dest.stat()
    lock.write_text(f"{SOURCE}\n{ARCHIVE}\n{'0' * 64}\n")
    try:
        restore(project, cache)
    except ValueError as error:
        if str(error) != "module SHA-256 mismatch":
            raise
    else:
        raise AssertionError("accepted a bad module digest")
    if not os.path.samestat(before, dest.stat()) or dest.read_bytes() != original:
        raise AssertionError("failed restore changed the installed module")
    print("fresh restore and failed update passed")

    if fino:
        lock.write_text(f"{SOURCE}\n{ARCHIVE}\n{MODULE}\n")
        verify_bundles(project, fino)


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit("usage: verify.py CACHE [FINO]")
    runner = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    with tempfile.TemporaryDirectory(prefix="fino-codec-", dir="/tmp") as scratch:
        exercise(Path(scratch) / "project", Path(sys.argv[1]), runner)
