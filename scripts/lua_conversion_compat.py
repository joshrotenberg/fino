"""Qualify Fino's optional conversion routes with two pinned pure-Lua rocks."""

import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from urllib.request import urlopen
from zipfile import ZipFile

FIXTURE = Path(__file__).resolve().parents[1] / "crates/fino/examples/lua-conversion-rocks"
ROCKS = {
    "luassert-1.9.0-1": "146a7b2ec8e0cadf7dbca6dc993debcd2090e0e4fdf5c632d9f4ec20670357dd",
    "say-1.4.1-3": "90a1c0253ec38d6628007eef0b424d0707d0f3e0442fce478a627111eb02bb07",
}
MODULE_ENTRY = re.compile(r'^\s*\["([a-z.]+)"\]\s*=\s*"([^"]+\.lua)"', re.M)
PACKAGE_IMPORT = re.compile(r"""(\brequire\s*\(?\s*)(['"])([a-z.]+)\2""")


def archive(package, digest, archive_dir):
    name = f"{package}.src.rock"
    if archive_dir is None:
        with urlopen(f"https://luarocks.org/{name}", timeout=30) as response:
            data = response.read()
    else:
        data = (archive_dir / name).read_bytes()
    if sha256(data).hexdigest() != digest:
        raise ValueError(f"SHA-256 mismatch for {name}")
    return ZipFile(BytesIO(data))


def rock_modules(archive_dir):
    modules = {}
    for package, digest in ROCKS.items():
        with archive(package, digest, archive_dir) as rock:
            rockspec = rock.read(f"{package}.rockspec").decode()
            if package.startswith("luassert-"):
                for name, source in MODULE_ENTRY.findall(rockspec):
                    modules[name] = rock.read(f"luassert/{source}").decode()
            else:
                modules["say"] = rock.read("say/src/say/init.lua").decode()
    if len(modules) != 29:
        raise ValueError(f"expected 29 pinned modules, found {len(modules)}")
    return modules


def stage(root, modules):
    """Map the pinned rocks' names to the current Fino relative module layout."""
    shutil.copytree(FIXTURE / "project", root)
    rocks = root / "rocks"
    rocks.mkdir()
    aliases = {
        "luassert": "luassert.init",
        "luassert.formatters": "luassert.formatters.init",
        "luassert.matchers": "luassert.matchers.init",
    }

    def replace(match):
        prefix, quote, name = match.groups()
        name = aliases.get(name, name)
        if name not in modules:
            raise ValueError(f"undeclared import {name!r}")
        return f"{prefix}{quote}./{name}.lua{quote}"

    for name, source in sorted(modules.items()):
        if name == "luassert.formatters.init":
            # The optional terminal module is absent from this pinned graph.
            optional = "local ok, term = pcall(require, 'term')"
            if source.count(optional) != 1:
                raise ValueError("expected exactly one optional terminal import")
            source = source.replace(optional, "local ok, term = false, nil")
        source = PACKAGE_IMPORT.sub(replace, source)
        if name == "luassert.util":
            source = 'local debug = require("../lua-host.lua").debug; ' + source
        elif name == "luassert.formatters.init":
            # Its first upstream line is a comment. Keep the declarations off that comment.
            source = (
                'local host = require("../lua-host.lua"); local debug, io, package = '
                'host.debug, host.io, host.package '
                + source
            )
        (rocks / f"{name}.lua").write_bytes(("-- fino: lua51\n" + source).encode("utf-8"))


def run(binary, root, *args, status=0):
    result = subprocess.run(
        [binary, *args], cwd=root, capture_output=True, encoding="utf-8", timeout=30
    )
    if result.returncode != status:
        raise ValueError(f"{binary.name} {args}: {result.returncode}\n{result.stdout}{result.stderr}")
    return result


def require_text(text, expected):
    if expected not in text:
        raise ValueError(f"missing {expected!r} in output:\n{text}")


def write_aot(enabled, source_root, output_root):
    shutil.copytree(source_root, output_root)
    for path in sorted(source_root.rglob("*.lua")):
        relative = path.relative_to(source_root)
        lines = path.read_text(encoding="utf-8").splitlines()
        dialect = lines[0].removeprefix("-- fino: ")
        result = run(enabled, source_root, "convert", "--json", "--from", dialect, str(relative))
        emitted = json.loads(result.stdout)
        source_map = emitted["source_map"]
        if source_map != {
            "path": str(relative),
            "generated_start": 1,
            "generated_end": len(lines),
            "original_start": 1,
        }:
            raise ValueError(f"unexpected source map for {relative}: {source_map}")
        (output_root / relative).write_bytes(emitted["luau"].encode("utf-8"))


def check_output(binary, root, *entry):
    for locale, message in (("en", "Expected objects"), ("fr", "Les objets attendus")):
        if run(binary, root, *entry, locale).stdout != f"{locale}:42\n":
            raise ValueError(f"unexpected result from the {locale} assertion")
        failure = run(binary, root, *entry, locale, "fail", status=1)
        require_text(failure.stderr, "check-values.lua:7:")
        require_text(failure.stderr, "main.luau:8:")
        # The adapter adds one marker line to the vendored assert.lua.
        require_text(failure.stderr, "luassert.assert.lua:52:")
        require_text(failure.stderr, message)


def check_project(binary, root):
    run(binary, root, "check", "main.luau")
    check_output(binary, root, "main.luau")
    bad_type = run(binary, root, "check", "--json", "bad-type.luau", status=1)
    errors = [item for item in json.loads(bad_type.stdout)["diagnostics"] if item["severity"] == "error"]
    if len(errors) != 1 or errors[0]["code"] != "TypeError":
        raise ValueError(bad_type.stdout)
    error = errors[0]
    if error["path"] != "bad-type.luau" or error["range"]["start"] != {"line": 3, "column": 24}:
        raise ValueError(bad_type.stdout)


def check_shebang_conversion(enabled, disabled, root):
    shebang = "#!/usr/bin/env lua\n-- fino: lua54\nlocal n <const> = 42\nreturn n\n"
    (root / "shebang.lua").write_bytes(shebang.encode("utf-8"))
    emitted = run(enabled, root, "convert", "--json", "--from", "lua54", "shebang.lua")
    result = json.loads(emitted.stdout)
    if result["source_map"] != {
        "path": "shebang.lua",
        "generated_start": 1,
        "generated_end": 4,
        "original_start": 1,
    }:
        raise ValueError(f"unexpected shebang source map: {result['source_map']}")

    original = run(enabled, root, "-e", "return require('./shebang.lua')")
    if original.stdout != "42\n":
        raise ValueError(f"unexpected shebang module result: {original.stdout!r}")
    for extension in ("lua", "luau"):
        name = f"shebang-emitted.{extension}"
        (root / name).write_bytes(result["luau"].encode("utf-8"))
        output = run(disabled, root, "-e", f'return require("./{name}")')
        if output.stdout != original.stdout:
            raise ValueError(f"unexpected emitted shebang module result: {output.stdout!r}")


def relocate_bundles(root, enabled, disabled, source, emitted):
    build = root / "build"
    recipient = root / "recipient"
    build.mkdir()
    recipient.mkdir()
    suffix = ".exe" if os.name == "nt" else ""
    source_app = build / f"source-app{suffix}"
    bytecode_app = build / f"bytecode-app{suffix}"
    run(enabled, source, "build", "main.luau", "-o", str(source_app))
    run(disabled, emitted, "build", "--bytecode", "main.luau", "-o", str(bytecode_app))
    apps = [app.rename(recipient / app.name) for app in (source_app, bytecode_app)]
    for tree in (build, source, emitted):
        shutil.rmtree(tree)
    return recipient, apps


def qualify(enabled, disabled, archive_dir):
    modules = rock_modules(archive_dir)
    with tempfile.TemporaryDirectory(prefix="fino lua conversion ") as temporary:
        root = Path(temporary)
        source = root / "on-load"
        stage(source, modules)
        eager = root / "ahead-of-time"
        write_aot(enabled, source, eager)
        check_shebang_conversion(enabled, disabled, root)
        check_project(enabled, source)
        check_project(disabled, eager)
        for args in (
            ("check", "main.luau"),
            ("main.luau",),
            ("convert", "--from", "lua51", "lua-host.lua"),
        ):
            missing = run(disabled, source, *args, status=1)
            require_text(missing.stderr, "build with --features lua-conversion")

        recipient, apps = relocate_bundles(root, enabled, disabled, source, eager)
        for app in apps:
            check_output(app, recipient)
        print("Pinned luassert and say passed ahead-of-time and on-load qualification.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("enabled", type=Path, help="Fino binary with lua-conversion")
    parser.add_argument("disabled", type=Path, help="Fino binary without lua-conversion")
    parser.add_argument("--archives", type=Path, help="read the two pinned archives without network access")
    args = parser.parse_args()
    qualify(args.enabled.resolve(), args.disabled.resolve(), args.archives)
