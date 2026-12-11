"""Compare Fino's Lua conversion paths against pinned stock Lua interpreters."""

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import subprocess
import tempfile


@dataclass(frozen=True)
class Case:
    name: str
    dialect: str
    source: str
    diagnostic: str | None = None
    differing_stdout: tuple[bytes, bytes] | None = None


CASES = (
    Case("decimal-escape", "lua51", r'print(string.byte("\065"))'),
    Case("legacy-hex-spelling", "lua51", r'print("\x41")'),
    Case("legacy-backslash-z", "lua51", r'print("<" .. "\z  x" .. ">")'),
    Case("legacy-unknown-escapes", "lua51", r"""print('\u{41}\q\x41\z  x')"""),
    Case("env-as-name", "lua51", 'local _ENV = "ordinary"; print(_ENV)'),
    Case("literal-backslashes-51", "lua51", r'print("\\x41\\z x" .. [[\x41\z x]])'),
    Case("escaped-newline-51", "lua51", 'print("\\x41\\\n\\z  x")'),
    Case("hex-escape", "lua54", r'print(string.byte("\x41"))'),
    Case("skip-space-escape", "lua54", r'print("<" .. "\z  x" .. ">")'),
    Case("skip-newline-54", "lua54", 'print("<\\z\n  x>")'),
    Case("literal-backslashes-54", "lua54", r'print("\\x41\\z x" .. [[\x41\z x]])'),
    Case("const", "lua54", "local n <const> = 42; print(n)"),
    Case("close", "lua54", 'local x <close> = nil; print("done")', "2:10: unsupported Lua local attribute"),
    Case("env", "lua54", "local _ENV = {}; return name", "2:7: lexical _ENV is unsupported"),
    Case("floor-division", "lua54", "print(-7 // 2)"),
    Case(
        "integer-precision",
        "lua54",
        "print((9007199254740992 + 1) - 9007199254740992)",
        differing_stdout=(b"1\n", b"0\n"),
    ),
    Case(
        "pairs-library",
        "lua54",
        'local m = setmetatable({}, {["__pairs"] = function() return next, {present = true}, nil end})\n'
        "for k in pairs(m) do print(k) end",
        "2:30: the Lua __pairs metamethod is unsupported",
    ),
)
VERSIONS = {"lua51": "5.1.5", "lua54": "5.4.8"}


def invoke(binary, root, *args):
    env = {name: value for name, value in os.environ.items() if not name.startswith("LUA_INIT")}
    return subprocess.run(
        [binary, *args], cwd=root, env=env, capture_output=True, timeout=15
    )


def check_success(process):
    if process.returncode != 0 or process.stderr:
        raise ValueError(f"{process.args}: exit {process.returncode}, stderr {process.stderr!r}")


def stdout_for_comparison(output):
    # A native Windows Lua interpreter can expand LF when printing to stdout.
    return output.replace(b"\r\n", b"\n") if os.linesep == "\r\n" else output


def check_case(case, root, stock, enabled, disabled):
    source = f"-- fino: {case.dialect}\n{case.source}\n"
    (root / "input.lua").write_bytes(source.encode("utf-8"))
    reference = invoke(stock, root, "input.lua")
    check_success(reference)
    on_load = invoke(enabled, root, "-e", "local value = require('./input.lua')")
    converted = invoke(enabled, root, "convert", "--json", "--from", case.dialect, "input.lua")

    if case.diagnostic is not None:
        diagnostic = f"input.lua:{case.diagnostic}".encode()
        for mode, process in (("on-load", on_load), ("ahead-of-time", converted)):
            if process.returncode != 1 or diagnostic not in process.stderr:
                raise ValueError(f"{case.name} {mode}: expected {diagnostic!r}, got {process!r}")
        return "source diagnostic"

    check_success(converted)
    output = json.loads(converted.stdout)
    if output["source_map"] != {
        "path": "input.lua",
        "generated_start": 1,
        "generated_end": source.count("\n"),
        "original_start": 1,
    }:
        raise ValueError(f"{case.name}: unexpected source map {output['source_map']!r}")
    (root / "emitted.luau").write_bytes(output["luau"].encode())
    ahead = invoke(disabled, root, "-e", "local value = require('./emitted.luau')")
    stock_output = stdout_for_comparison(reference.stdout)
    expected = stock_output
    if case.differing_stdout is not None:
        stock_expected, expected = case.differing_stdout
        if stock_output != stock_expected:
            raise ValueError(f"{case.name}: stock Lua gave {stock_output!r}")
    for mode, process in (("on-load", on_load), ("ahead-of-time", ahead)):
        check_success(process)
        actual = stdout_for_comparison(process.stdout)
        if actual != expected:
            raise ValueError(f"{case.name} {mode}: expected {expected!r}, got {actual!r}")
    return "documented difference" if case.differing_stdout is not None else "matches stock Lua"


def qualify(enabled, disabled, interpreters):
    with tempfile.TemporaryDirectory(prefix="fino Lua conformance ") as temporary:
        root = Path(temporary)
        for dialect, binary in interpreters.items():
            result = invoke(binary, root, "-v")
            result.check_returncode()
            version = f"Lua {VERSIONS[dialect]}".encode()
            if not (result.stdout + result.stderr).startswith(version + b" "):
                raise ValueError(f"{binary}: expected {version!r}")

        unavailable = invoke(disabled, root, "convert", "--from", "lua51", "input.lua")
        if unavailable.returncode != 1 or b"build with --features lua-conversion" not in unavailable.stderr:
            raise ValueError("the second Fino binary must be built without lua-conversion")

        for case in CASES:
            directory = root / case.name
            directory.mkdir()
            outcome = check_case(case, directory, interpreters[case.dialect], enabled, disabled)
            print(f"{case.dialect}/{case.name}: {outcome}")
    print(f"{len(CASES)} cases passed with on-load and ahead-of-time Fino conversion.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("enabled", type=Path, help="Fino binary with lua-conversion")
    parser.add_argument("disabled", type=Path, help="Fino binary without lua-conversion")
    parser.add_argument("--lua51", type=Path, required=True, help="stock Lua 5.1.5 binary")
    parser.add_argument("--lua54", type=Path, required=True, help="stock Lua 5.4.8 binary")
    args = parser.parse_args()
    qualify(
        args.enabled.resolve(),
        args.disabled.resolve(),
        {"lua51": args.lua51.resolve(), "lua54": args.lua54.resolve()},
    )
