"""Smoke a staged Fino runner or produce a validated local archive."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "crates/fino/examples"
VERSION = tomllib.loads((ROOT / "crates/fino/Cargo.toml").read_text())["package"]["version"]
TARGETS = {("Darwin", "arm64"): "macos-arm64", ("Linux", "x86_64"): "linux-x86_64"}
# cargo-dist and its installer expect an archive under the name of its Rust target.
TRIPLES = {"macos-arm64": "aarch64-apple-darwin", "linux-x86_64": "x86_64-unknown-linux-gnu"}
LICENSE_FILES = ("LICENSE", "LICENSE-MIT", "LICENSE-APACHE")
FILES = ("fino", *LICENSE_FILES, "THIRD-PARTY-NOTICES.txt", "QUICKSTART.md", "script.luau", "fino.toml")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def require_file(path):
    if not path.is_file() or path.is_symlink() or not path.stat().st_size:
        raise ValueError(f"expected a nonempty regular file: {path}")
    return path


def check_architecture(runner, target):
    if target == "macos-arm64":
        result = subprocess.run(["/usr/bin/lipo", runner, "-verify_arch", "arm64"],
                                capture_output=True)
        if result.returncode:
            raise ValueError(f"expected a Mach-O runner with an arm64 slice: {runner}")
    else:
        # The native Linux lane produces a 64-bit little-endian ELF with e_machine = EM_X86_64.
        with runner.open("rb") as stream:
            header = stream.read(20)
        if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
            raise ValueError(f"expected a Linux x86_64 ELF runner: {runner}")


def run(argv, cwd, env, timeout=25):
    with subprocess.Popen(
        argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True,
    ) as child:
        try:
            out, err = child.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=5)
            raise
        return child.returncode, out, err


def expect(argv, cwd, env, stdout=b""):
    actual = run(argv, cwd, env)
    if actual != (0, stdout, b""):
        raise ValueError(f"{argv!r}: expected exit 0, {stdout!r} and empty stderr, got {actual!r}")


def interactive(runner, work, env):
    transcript = work / "repl.out"
    with transcript.open("wb") as output, subprocess.Popen(
        [runner, "-i", "plain.luau", "literal"], cwd=work, env=env,
        stdin=subprocess.PIPE, stdout=output, stderr=subprocess.PIPE,
    ) as child:
        try:
            child.stdin.write(b"print('smoke ready'); while true do end\n")
            child.stdin.flush()
            deadline = time.monotonic() + 10
            while b"smoke ready\n" not in transcript.read_bytes():
                if child.poll() is not None or time.monotonic() >= deadline:
                    raise ValueError("interactive evaluation did not reach its ready marker")
                time.sleep(0.02)
            child.send_signal(signal.SIGINT)
            _, err = child.communicate(b"workspace == nil\nargv[1]\n", timeout=10)
            if (child.returncode != 0 or b"interrupted" not in err
                    or transcript.read_bytes() != b'42\nsmoke ready\ntrue\n"literal"\n'):
                raise ValueError(f"unexpected interactive result: {child.returncode}, "
                                 f"{transcript.read_bytes()!r}, {err!r}")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=5)


def copy_examples(root, paths):
    for name in paths:
        output = root / name
        output.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(EXAMPLES / name, output)


def smoke(install, scratch):
    runner = install / "fino"
    home, work, temp, empty_path = (scratch / name for name in ("home", "work", "tmp", "path"))
    for directory in (home, work, temp, empty_path):
        directory.mkdir()
    env = {"HOME": str(home), "PATH": str(empty_path), "TMPDIR": str(temp), "LC_ALL": "C", "PYTHONUTF8": "1"}
    print(f"runner_sha256={digest(runner)}", flush=True)
    expect([runner, "--version"], work, env, f"fino {VERSION}\n".encode())
    example = install / "script.luau"
    expect([runner, "check", example], work, env)
    expect([runner, example], work, env, b"hello, Luau\n")
    expect([runner, "tasks", "run", "hello"], install, env, b"hello, Luau\n")

    argv = ["--help", "--", "two words", "", "café"]
    expected = "--help|--|two words||café\n".encode()
    expect([runner, "tasks", "run", "hello", *argv], install, env, expected)

    (work / "bad.luau").write_text("--!strict\nlocal s: string = 42\nreturn s\n")
    code, out, err = run([runner, "check", "bad.luau"], work, env)
    if (code != 1 or out or any(part not in err for part in
                                (b"bad.luau:2:19:", b"TypeError", b"local s: string = 42"))):
        raise ValueError(f"unexpected strict diagnostic: {code}, {out!r}, {err!r}")

    (work / "plain.luau").write_text("--!strict\nlocal value: number = 42\nprint(value)\n")
    expect([runner, "plain.luau"], work, env, b"42\n")

    # A stripped or relinked runner still has to unwind Luau errors and name their frames.
    (work / "fails.luau").write_text('local function inner()\n    error("smoke failure")\nend\ninner()\n')
    code, out, err = run([runner, "fails.luau"], work, env)
    if (code != 1 or out or any(part not in err for part in
                                (b"fails.luau:2: smoke failure\nstack traceback:\n",
                                 b"fails.luau:2: in function 'inner'\n", b"fails.luau:4: in function"))):
        raise ValueError(f"unexpected runtime error report: {code}, {out!r}, {err!r}")
    document = '{"list":[1,2.5,"text",null,[],{"flag":true}]}'
    (work / "json.luau").write_text(
        f"local json = require('@fino/json')\nprint(json.encode(json.decode('{document}')))\n")
    expect([runner, "json.luau"], work, env, f"{document}\n".encode())
    interactive(runner, work, env)

    copy_examples(work, [
        "sqlite.luau", "runtime-isolation/verify.py", "runtime-isolation/lifecycle.py",
        "runtime-isolation/replay.luau", "mcp-file-summary/tool.luau",
        "file-summary/main.luau", "file-summary/types.luau",
    ])
    expect([runner, "check", "sqlite.luau"], work, env)
    expect([runner, "sqlite.luau", "smoke.sqlite3"], work, env,
           b"bound NULL, BLOB and int64; committed 1; rolled back 2\n")
    code, out, err = run([sys.executable, "-B", "runtime-isolation/verify.py", "--runner", runner],
                         work, env, timeout=120)
    if code or err:
        raise ValueError(f"MCP replay failed: {code}, {out!r}, {err!r}")
    print(out.decode().strip(), flush=True)

    author = scratch / "author"
    author.mkdir()
    shutil.copyfile(example, author / example.name)
    for variant, flags in (("source", []), ("bytecode", ["--bytecode"])):
        recipient = scratch / variant
        recipient.mkdir()
        expect([runner, "build", *flags, example.name, "-o", "hello"], author, env)
        (author / "hello").rename(recipient / "hello")

    shutil.rmtree(author)
    shutil.rmtree(install)
    for variant in ("source", "bytecode"):
        app = scratch / variant / "hello"
        samples = []
        for _ in range(4):
            start = time.monotonic()
            expect([app, *argv], app.parent, env, expected)
            samples.append(round((time.monotonic() - start) * 1000, 2))
        print(f"{variant} sha256={digest(app)} first_ms={samples[0]} repeat_ms={samples[1:]}", flush=True)


def stage(runner, dest, legal):
    dest.mkdir()
    inputs = {"fino": runner, "script.luau": EXAMPLES / "script.luau", **legal}
    for name, source in inputs.items():
        shutil.copyfile(source, dest / name)
    if legal:
        # The approved text names the version it was approved for. Nothing else may differ.
        notices = dest / "THIRD-PARTY-NOTICES.txt"
        text, count = re.subn(rb"(?m)^The Fino \S+ executable", f"The Fino {VERSION} executable".encode(),
                              notices.read_bytes())
        if count != 1:
            raise ValueError("the notices do not name the Fino version")
        notices.write_bytes(text)
    (dest / "fino").chmod(0o755)
    (dest / "fino.toml").write_text('version = 1\n\n[tasks.hello]\nfile = "script.luau"\n')
    if legal:
        shutil.copyfile(ROOT / "release/QUICKSTART.md", dest / "QUICKSTART.md")
        for name in FILES[1:]:
            (dest / name).chmod(0o644)


def anonymous(member):
    """Keep the build account out of the archive."""
    member.uid = member.gid = 0
    member.uname = member.gname = ""
    return member


def archive_and_extract(archive, stage_dir, extracted):
    with tarfile.open(archive, "w:gz") as tar:
        for name in FILES:
            tar.add(stage_dir / name, arcname=f"{stage_dir.name}/{name}", recursive=False,
                    filter=anonymous)
    checksum = digest(archive)
    (extracted / stage_dir.name).mkdir(parents=True)
    with tarfile.open(archive, "r:gz") as tar:
        members = tar.getmembers()
        expected = [f"{stage_dir.name}/{name}" for name in FILES]
        if [member.name for member in members] != expected:
            raise ValueError("archive member names differ from the expected inventory")
        for member, name in zip(members, FILES):
            original = stage_dir / name
            mode = 0o755 if name == "fino" else 0o644
            if not member.isfile() or member.mode != mode or member.size != original.stat().st_size:
                raise ValueError(f"unexpected archive metadata: {member.name}")
            output = extracted / member.name
            with tar.extractfile(member) as source, output.open("xb") as dest:
                shutil.copyfileobj(source, dest)
            output.chmod(mode)
            if digest(output) != digest(original):
                raise ValueError(f"archive member checksum mismatch: {member.name}")
    return checksum


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", type=Path, required=True)
    parser.add_argument("--output", type=Path, help="fresh directory for the validated archive")
    parser.add_argument("--fixture-inputs", type=Path,
                        help="local rehearsal only, with the project license files and release/notices/<target>.txt")
    args = parser.parse_args()
    runner = require_file(args.runner.absolute())
    target = TARGETS.get((platform.system(), platform.machine()))
    if target is None:
        raise ValueError("candidate smoke requires native macOS arm64 or Linux x86_64")
    check_architecture(runner, target)
    # Nobody has approved the notices in a fixture archive, so its name says that it is a draft.
    stem = f"fino-{TRIPLES[target]}" + ("-draft" if args.fixture_inputs else "")
    legal = {}
    if args.output is not None:
        if os.path.lexists(args.output):
            raise ValueError(f"output already exists: {args.output}")
        inputs = ROOT if args.fixture_inputs is None else args.fixture_inputs.resolve()
        if args.fixture_inputs is not None and inputs.is_relative_to(ROOT):
            raise ValueError("place disposable fixture inputs outside the checkout")
        legal = {name: inputs / name for name in LICENSE_FILES}
        legal["THIRD-PARTY-NOTICES.txt"] = inputs / "release/notices" / f"{target}.txt"
        problems = []
        for path in legal.values():
            try:
                require_file(path)
            except ValueError as error:
                problems.append(str(error))
                continue
            if args.fixture_inputs is None:
                tracked = path.relative_to(ROOT).as_posix()
                blob = subprocess.run(["git", "cat-file", "blob", f"HEAD:{tracked}"], cwd=ROOT,
                                      stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
                if blob.returncode or blob.stdout != path.read_bytes():
                    problems.append(f"expected the file checked in at HEAD: {tracked}")
        if problems:
            raise ValueError("missing or invalid packaging inputs:\n" + "\n".join(problems))
    elif args.fixture_inputs is not None:
        parser.error("--fixture-inputs requires --output")
    with tempfile.TemporaryDirectory(prefix="fino-candidate-") as directory:
        scratch = Path(directory).resolve()
        if scratch.is_relative_to(ROOT):
            raise ValueError("set TMPDIR to a writable directory outside the checkout")
        stage_dir = scratch / stem
        stage(runner, stage_dir, legal)
        if args.output is None:
            smoke(stage_dir, scratch)
            return
        archive = scratch / f"{stem}.tar.gz"
        extracted = scratch / "extracted"
        checksum = archive_and_extract(archive, stage_dir, extracted)
        shutil.rmtree(stage_dir)
        smoke(extracted / stem, scratch)
        args.output.mkdir()
        try:
            output = args.output / archive.name
            shutil.copyfile(archive, output)
            if digest(output) != checksum:
                raise ValueError(f"archive checksum mismatch: {output}")
            (args.output / f"{archive.name}.sha256").write_text(f"{checksum}  {archive.name}\n")
            # cargo-dist takes the checksum for sha256.sum and the installer from here.
            (args.output / f"{TRIPLES[target]}-dist-manifest.json").write_text(json.dumps({"artifacts": {
                archive.name: {"name": archive.name, "kind": "executable-zip",
                               "target_triples": [TRIPLES[target]], "checksums": {"sha256": checksum}}}}))
        except BaseException:
            shutil.rmtree(args.output)
            raise
        print(f"{checksum}  {archive.name}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.TimeoutExpired, tarfile.TarError) as error:
        sys.exit(f"candidate: {error}")
