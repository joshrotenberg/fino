"""Replay the #82 comparison. See README.md for pinned inputs."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

if not __debug__:
    raise SystemExit("Run without -O or PYTHONOPTIMIZE so verification assertions stay enabled")

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
ARCHIVE_SHA = "9b31ad62b53b3708dd5077bb3db3eb840ef755a379567055df47eae3c6fbbf9f"
BATTERY_SHA = "b01324beec22d3997c293b279ab08476186327ed085e9d607795ee113204fda0"


def run(args):
    return subprocess.run(args, capture_output=True, cwd=ROOT, timeout=15, text=True)


def verify_cases(name, command):
    choice = "--format expects text or csv"
    if name.endswith("cli_builder"):
        choice = "error: option '--format' must be one of text, csv (got 'xml')"
    elif name.endswith(" builder"):
        choice = "argument for option '--format' must be one of 'text', 'csv'"
    limit = "--limit expects a positive integer"
    for argv, expected, kind in [
        ("file-summary src -r --format csv", "src true csv", "ok"),
        ("file-summary src --recursive", "src true text", "ok"),
        ("file-summary src", "src false text", "ok"),
        ("journal replay review.db --limit 5", "review.db 5", "ok"),
        ("journal replay review.db", "review.db 10", "ok"),
        ("file-summary --help", "format", "help"),
        ("journal replay --help", "limit", "help"),
        ("file-summary src --format xml", choice, "error"),
        ("journal replay review.db --limit bogus", limit, "error"),
        ("journal replay review.db --limit 9007199254740991", "review.db 9007199254740991", "ok"),
        ("journal replay review.db --limit 9007199254740992", limit, "error"),
        ("journal replay review.db --limit 9007199254740993", limit, "error"),
        ("journal replay review.db --limit 1e20", limit, "error"),
        ("journal replay review.db --limit 9007199254740990.5", limit, "error"),
    ]:
        p = run([*command, *argv.split()])
        output = p.stdout + p.stderr
        invalid = kind == "error"
        expected_status = 1 if invalid and name == "Lute battery" else 0
        assert p.returncode == expected_status and expected in output, (name, argv, p)
        if kind == "help":
            assert "Usage:" in output and "error:" not in output.lower(), (name, argv, p)
        elif kind == "ok":
            assert output.splitlines()[0] == expected, (name, argv, p)
        if invalid and name == "Fino local Luau":
            assert not p.stdout and expected in p.stderr, p
        if name.endswith("cli_builder"):
            assert output.splitlines()[-1].split() == ["status", "2" if invalid else "0"], p
    if name.endswith("cli_builder"):
        missing = run([*command, "journal"])
        assert missing.returncode == 0, missing
        assert missing.stdout.splitlines()[0] == "error: expected journal replay", missing
        assert missing.stdout.splitlines()[-1].split() == ["status", "2"], missing
    print(f"{name}: both commands, alias, defaults, help and invalid inputs passed")


def checked(fino, path, expression, expected=None):
    path.write_text("--!strict\n" + expression + "\n")
    p = run([fino, "check", path])
    if expected is None:
        assert p.returncode == 0, p
    else:
        assert p.returncode != 0 and expected in p.stderr, p


def study(opts, tmp):
    assert hashlib.sha256(opts.cli_builder.read_bytes()).hexdigest() == ARCHIVE_SHA
    assert hashlib.sha256(opts.lute_cli.read_bytes()).hexdigest() == BATTERY_SHA
    lua = run([opts.lua, "-v"])
    assert lua.returncode == 0 and (lua.stdout + lua.stderr).split()[:2] == ["Lua", "5.5.1"], lua
    assert run([opts.lune, "--version"]).stdout.strip() == "lune 0.11.2"
    assert run([opts.lute, "--version"]).stdout.strip() == "1.0.0"
    with tarfile.open(opts.cli_builder) as archive:
        archive.extractall(tmp/"cli-builder", filter="data")
    shutil.copyfile(opts.lute_cli, tmp/"lute-cli.luau")
    for name in ("lute-battery", "lune-builder", "commands"):
        shutil.copyfile(HERE/f"{name}.luau", tmp/f"{name}.luau")
    local_cli = [opts.fino, HERE/"cli.luau"]
    verify_cases("Fino local Luau", local_cli)
    verify_cases("Lute battery", [opts.lute, "run", tmp/"lute-battery.luau"])
    verify_cases("Lune cli_builder", [opts.lune, "run", tmp/"lune-builder.luau"])

    # Probe the stock facade before directly importing its unchanged builder modules.
    entry = tmp/"stock.luau"
    entry.write_text('-- fino: script\nprint(type(require("./cli-builder/src").cli))')
    stock = run([opts.fino, entry])
    assert stock.returncode and "@self/builders/argument" in stock.stderr, stock
    direct = '''local b = {cli = require("./cli-builder/src/builders/cli"),
        command = require("./cli-builder/src/builders/command"),
        option = require("./cli-builder/src/builders/option"),
        argument = require("./cli-builder/src/builders/argument")}'''
    s = (HERE/"lune-builder.luau").read_text().replace('local b = require("./cli-builder/src")', direct)
    s = s.replace('local process = require("@lune/process")', 'local _, argv = ...')
    entry.write_text('-- fino: script\n'+s.replace('app:run(process.args)', 'app:run(argv)'))
    verify_cases("Fino direct cli_builder", [opts.fino, entry])

    shutil.copyfile(ROOT/"vendor/argparse/argparse.lua", tmp/"luarocks.luau")
    wrapper = (ROOT/"lua/fino/cli.lua").read_text().replace('require("fino._argparse")', 'require("./luarocks")')
    (tmp/"earlier-wrapper.luau").write_text(wrapper)
    legacy = HERE/"lua-parsers.lua"
    shutil.copyfile(HERE/"legacy-examples.lua", tmp/"legacy-examples.luau")
    entry.write_text('-- fino: script\nlocal _, arg = ...\nlocal parse = require("./legacy-examples")\n'
                     'print(parse(require("./luarocks"), require("./earlier-wrapper"), '
                     'arg[1], arg[2], {table.unpack(arg, 3)}))')
    for kind in ("builder", "wrapper"):
        verify_cases("Lua "+kind, [opts.lua, legacy, kind])
        verify_cases("Fino "+kind, [opts.fino, entry, kind])

    probe = tmp/"types.luau"
    commands = 'local c = require("./commands")\nlocal a = c.parse({"journal","replay","db"})\n'
    checked(opts.fino, probe, commands+'if a.kind == "replay" then local n: number = a.limit end')
    checked(opts.fino, probe, commands+'if a.kind == "replay" then print(a.limt) end', "limt")
    checked(opts.fino, probe, commands+'if a.kind == "replay" then local s: string = a.limit end', "number")
    command = 'local c = require("./cli-builder/src/builders/command")\nreturn function(a: c.CommandContext)\n'
    checked(opts.fino, probe, command+'local v = a.commandOptions.limt\nreturn v end')
    checked(opts.fino, probe, command+'local n: number = a.commandOptions.limit\nreturn n end', "boolean | number | string")
    battery = 'local p = require("./lute-cli").parser()\np:add("limit","option",{})\n'
    checked(opts.fino, probe, battery+'local v: string? = p:get("limt")')
    checked(opts.fino, probe, battery+'local n: number = p:get("limit")', "string?")
    print("Strict checker: concrete record catches limt; both builder lookups accept it")

    args = ["--help", "--", "", "-i"]
    expected = ['1 "--help"', '2 "--"', '3 ""', '4 "-i"']
    for cmd in ([opts.fino, HERE/"argv.luau"], [opts.fino, "task", HERE/"argv.luau", "echo"]):
        p = run([*cmd, *args])
        assert p.returncode == 0 and p.stdout.splitlines() == expected, p
    p = run([opts.fino, "--", HERE/"argv.luau"])
    assert p.returncode and "--:" in p.stderr, p
    p = run([opts.fino, HERE/"cli.luau", "file-summary", "--", "--help"])
    assert p.returncode == 0 and p.stdout.strip() == "--help false text", p
    print("File and named task preserved --help, --, an empty string and -i; caller interpreted --")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("fino", "lune", "lute", "lua"):
        parser.add_argument("--"+name, required=True, type=Path)
    parser.add_argument("--cli-builder", required=True, type=Path)
    parser.add_argument("--lute-cli", required=True, type=Path)
    options = parser.parse_args()
    for name, value in vars(options).items():
        setattr(options, name, value.resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="fino-argv-") as directory:
        study(options, Path(directory))
