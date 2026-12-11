"""Qualify the unchanged import names of a pinned Lunajson package graph."""

import argparse
import json
import os
from pathlib import Path
import shutil
import tempfile

from lua_conversion_compat import FIXTURE, archive, require_text, run, write_aot

PACKAGE = "lunajson-1.2.3-1"
DIGEST = "7ed424b5ba8952a1fb3ec444c9443f0ca61e217dc1cd749173a158e8c682dd61"
MODULES = ("lunajson.lua", "lunajson/decoder.lua", "lunajson/encoder.lua", "lunajson/sax.lua")
EXPECTED = '["Fino",{"qty":2},null,"🚀"]\n'


def stage(root, archives):
    shutil.copytree(FIXTURE / "named", root)
    with archive(PACKAGE, DIGEST, archives) as rock:
        for module in MODULES:
            target = root / "vendor" / module
            target.parent.mkdir(parents=True, exist_ok=True)
            upstream = rock.read(f"lunajson/src/{module}")
            target.write_bytes(b"-- fino: lua51\n" + upstream)


def check_output(binary, root, *entry):
    output = run(binary, root, *entry)
    if output.stdout != EXPECTED:
        raise ValueError(f"unexpected Lunajson output: {output.stdout!r}")

    invalid = run(binary, root, *entry, "invalid", status=1)
    diagnostic = invalid.stderr.replace("\\", "/")
    # The staged module adds one dialect-marker line to the upstream source.
    require_text(diagnostic, "lunajson/decoder.lua:37: parse error at 5: invalid value")
    require_text(diagnostic, "main.luau:32:")
    file = run(binary, root, *entry, "file", status=1)
    require_text(file.stderr, "this fixture only parses strings")


def check_project(binary, root):
    run(binary, root, "check", "main.luau")
    source = (root / "main.luau").read_text(encoding="utf-8")
    (root / "bad-type.luau").write_text(
        source + "local wrong: number = json.encode({42})\n", encoding="utf-8"
    )
    invalid = run(binary, root, "check", "--json", "bad-type.luau", status=1)
    errors = [
        diagnostic
        for diagnostic in json.loads(invalid.stdout)["diagnostics"]
        if diagnostic["severity"] == "error"
    ]
    if len(errors) != 1:
        raise ValueError(invalid.stdout)
    error = errors[0]
    if (
        error["code"] != "TypeError"
        or error["path"] != "bad-type.luau"
        or error["range"]["start"]["line"] != source.count("\n") + 1
    ):
        raise ValueError(invalid.stdout)
    check_output(binary, root, "main.luau")


def qualify(enabled, disabled, archives):
    with tempfile.TemporaryDirectory(prefix="fino lunajson qualification ") as temporary:
        root = Path(temporary)
        source = root / "on-load"
        emitted = root / "ahead-of-time"
        stage(source, archives)
        write_aot(enabled, source, emitted)

        check_project(enabled, source)
        check_project(disabled, emitted)
        unavailable = run(disabled, source, "main.luau", status=1)
        require_text(unavailable.stderr, "build with --features lua-conversion")

        build = root / "build"
        recipient = root / "recipient"
        build.mkdir()
        recipient.mkdir()
        suffix = ".exe" if os.name == "nt" else ""
        source_app = build / f"lunajson-source{suffix}"
        bytecode_app = build / f"lunajson-bytecode{suffix}"
        run(enabled, source, "build", "main.luau", "-o", str(source_app))
        run(disabled, emitted, "build", "--bytecode", "main.luau", "-o", str(bytecode_app))
        source_app = source_app.rename(recipient / source_app.name)
        bytecode_app = bytecode_app.rename(recipient / bytecode_app.name)
        for tree in (build, source, emitted):
            shutil.rmtree(tree)
        check_output(source_app, recipient)
        check_output(bytecode_app, recipient)
        print("Pinned Lunajson passed named on-load, ahead-of-time, and relocated bundle qualification.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("enabled", type=Path, help="Fino binary with lua-conversion")
    parser.add_argument("disabled", type=Path, help="Fino binary without lua-conversion")
    parser.add_argument("--archives", type=Path, help="directory containing the pinned source rock")
    args = parser.parse_args()
    qualify(args.enabled.resolve(), args.disabled.resolve(), args.archives)
