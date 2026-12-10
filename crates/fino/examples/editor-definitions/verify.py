"""Exercise go-to-definition and diagnostics in the pinned Luau language server."""

import argparse
import asyncio
from contextlib import suppress
from itertools import count
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from urllib.parse import unquote, urlsplit


HERE = Path(__file__).resolve().parent
STDLIB = HERE.parent.parent / "stdlib"
LSP_VERSION = "1.70.1"
SOLVER = ["--flag", "LuauSolverV2=true"]
TYPE_ERROR = "Expected this to be 'string', but got 'number'"


def executable(value):
    path = shutil.which(value)
    if path is None:
        raise argparse.ArgumentTypeError(f"executable not found: {value}")
    return Path(path).absolute()


def run(argv, root, status=0):
    result = subprocess.run(argv, cwd=root, capture_output=True, timeout=30)
    if result.returncode != status:
        raise SystemExit(f"{argv!r}: expected status {status}\n{result.stdout!r}\n{result.stderr!r}")
    return result


def expect(actual, expected):
    if actual != expected:
        raise SystemExit(f"expected {expected!r}, got {actual!r}")


class Client:
    def __init__(self, process):
        self.stdin = process.stdin
        self.stdout = process.stdout
        self.ids = count(1)

    async def send(self, message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode("utf-8")
        self.stdin.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
        await self.stdin.drain()

    async def until(self, matches):
        while True:
            headers = await self.stdout.readuntil(b"\r\n\r\n")
            length = next(
                int(line.split(b":", 1)[1])
                for line in headers.split(b"\r\n")
                if line.lower().startswith(b"content-length:")
            )
            message = json.loads(await self.stdout.readexactly(length))
            if matches(message):
                return message
            if "method" in message and "id" in message:
                raise SystemExit(f"unexpected LSP request: {message!r}")

    async def request(self, method, params=None):
        request_id = next(self.ids)
        await self.send({"id": request_id, "method": method, "params": params})
        reply = await self.until(lambda message: message.get("id") == request_id)
        if "error" in reply:
            raise SystemExit(f"{method} failed: {reply['error']!r}")
        return reply["result"]

    async def open(self, file):
        uri = file.as_uri()
        await self.send({"method": "textDocument/didOpen", "params": {"textDocument": {
            "uri": uri, "languageId": "luau", "version": 1, "text": file.read_text(encoding="utf-8"),
        }}})
        reply = await self.until(lambda message: (
            message.get("method") == "textDocument/publishDiagnostics"
            and message["params"]["uri"] == uri
        ))
        return reply["params"]["diagnostics"]


async def navigate(client, source, expression, module):
    lines = source.read_text(encoding="utf-8").splitlines()
    line = next(index for index, text in enumerate(lines) if expression in text)
    character = lines[line].index(expression) + expression.index(".") + 1
    results = await client.request("textDocument/definition", {
        "textDocument": {"uri": source.as_uri()},
        "position": {"line": line, "character": character},
    })
    expect(len(results or []), 1)
    target = results[0]
    path = Path(unquote(urlsplit(target["uri"]).path)).resolve()
    expect(path, module)
    start = target["range"]["start"]
    end = target["range"]["end"]
    expect(start["line"], end["line"])
    export_line = path.read_text(encoding="utf-8").splitlines()[start["line"]]
    expect(export_line[start["character"]:end["character"]], expression.split(".")[1])
    print(f"Definition: {expression} → {path.relative_to(source.parent)}:{start['line'] + 1}")


async def session(lsp, root, good, bad, shebang, bad_shebang):
    process = await asyncio.create_subprocess_exec(
        lsp, "lsp", "--stdio", "--settings", "lsp-settings.json", *SOLVER,
        cwd=root, stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
    )
    try:
        client = Client(process)
        await client.request("initialize", {
            "processId": os.getpid(), "rootUri": root.as_uri(), "capabilities": {},
            "workspaceFolders": [{"uri": root.as_uri(), "name": root.name}],
        })
        await client.send({"method": "initialized", "params": {}})
        expect(await client.open(good), [])
        modules = root / "definitions"
        await navigate(client, good, "path.join", modules / "path.luau")
        await navigate(client, good, "json.encode", modules / "json.luau")

        expect(await client.open(shebang), [])
        await navigate(client, shebang, "path.join", modules / "path.luau")
        for source, line in [(bad, 7), (bad_shebang, 8)]:
            diagnostics = await client.open(source)
            expect(len(diagnostics), 1)
            error = diagnostics[0]
            expect(error["severity"], 1)
            expect(error["message"], f"TypeError: {TYPE_ERROR}")
            expect(error["range"], {
                "start": {"line": line, "character": 38}, "end": {"line": line, "character": 40},
            })
            print(f"Editor and Fino rejected numeric path argument at {source.name}:{line + 1}:39")
        await client.request("shutdown")
        await client.send({"method": "exit"})
        expect(await process.wait(), 0)
    finally:
        if process.returncode is None:
            with suppress(ProcessLookupError):
                process.kill()
            await process.wait()


def verify_fino(fino, root, good, bad, shebang, bad_shebang):
    for source in (good, shebang):
        report = run([fino, "check", "--json", source], root)
        expect(json.loads(report.stdout), {"ok": True, "diagnostics": []})
        expect(json.loads(run([fino, source], root).stdout), str(Path("jobs") / "queued"))

    for source, line in [(bad, 8), (bad_shebang, 9)]:
        report = run([fino, "check", "--json", source], root, status=1)
        diagnostics = json.loads(report.stdout)["diagnostics"]
        expect(len(diagnostics), 1)
        expect(diagnostics[0]["severity"], "error")
        expect(diagnostics[0]["message"], TYPE_ERROR)
        expect(diagnostics[0]["range"], {
            "start": {"line": line, "column": 39}, "end": {"line": line, "column": 41},
        })


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", type=executable, required=True)
    parser.add_argument("--luau-lsp", type=executable, required=True)
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(prefix="fino-editor-") as temporary:
        root = Path(temporary).resolve()
        expect(run([args.luau_lsp, "--version"], root).stdout.decode().strip(), LSP_VERSION)
        source = (HERE / "main.luau").read_bytes()
        good, bad, shebang, bad_shebang = (
            root / name for name in ("main.luau", "bad.luau", "shebang.luau", "bad-shebang.luau")
        )
        good.write_bytes(source)
        bad_source = source.replace(b'"queued"', b"42")
        bad.write_bytes(bad_source)
        header = b"#!/usr/bin/env fino\n"
        shebang.write_bytes(header + source)
        bad_shebang.write_bytes(header + bad_source)
        verify_fino(args.fino, root, good, bad, shebang, bad_shebang)

        shutil.copytree(STDLIB, root / "definitions")
        (root / ".luaurc").write_text('{"aliases":{"fino":"./definitions"}}\n', encoding="utf-8")
        (root / "lsp-settings.json").write_text('{"luau-lsp.platform.type":"standard"}\n', encoding="utf-8")
        legacy = run([args.luau_lsp, "analyze", "--platform", "standard", good], root, status=1)
        expect(b"read keyword is illegal here" in legacy.stdout + legacy.stderr, True)
        analyze = [args.luau_lsp, "analyze", "--platform", "standard", *SOLVER]
        run([*analyze, good], root)
        rejected = run([*analyze, shebang], root, status=1)
        expect(b"got '#'" in rejected.stdout + rejected.stderr, True)
        print("With the new solver, analyze accepted the marker script but rejected the shebang")
        try:
            asyncio.run(asyncio.wait_for(
                session(args.luau_lsp, root, good, bad, shebang, bad_shebang), timeout=30,
            ))
        except asyncio.TimeoutError:
            raise SystemExit("Luau language server fixture timed out") from None


if __name__ == "__main__":
    main()
