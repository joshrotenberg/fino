"""Compare both file-summary tools using newline-delimited MCP stdio."""

import argparse
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
TOOLS = ("file_summary_lisp", "file_summary_luau")


class Client:
    def __init__(self, process, timeout=5):
        self.timeout = timeout
        self.process = process
        self.next_id = 1
        self.pending = bytearray()

    def send(self, message):
        message["jsonrpc"] = "2.0"
        self.process.stdin.write(json.dumps(message).encode() + b"\n")
        self.process.stdin.flush()

    def request(self, method, params=None):
        request_id = self.next_id
        self.next_id += 1
        message = {"id": request_id, "method": method}
        if params is not None:
            message["params"] = params
        self.send(message)
        deadline = time.monotonic() + self.timeout
        while b"\n" not in self.pending:
            timeout = max(0, deadline - time.monotonic())
            if not select.select([self.process.stdout], [], [], timeout)[0]:
                raise TimeoutError(f"no MCP response to {method}")
            chunk = os.read(self.process.stdout.fileno(), 65536)
            if not chunk:
                raise RuntimeError(f"MCP server closed while handling {method}")
            self.pending.extend(chunk)
        end = self.pending.index(b"\n")
        reply = json.loads(self.pending[:end])
        del self.pending[:end + 1]
        assert reply["jsonrpc"] == "2.0" and reply["id"] == request_id, reply
        return reply

    def tool_call(self, name, arguments):
        return self.request("tools/call", {"name": name, "arguments": arguments})


def initialize_and_list(client):
    init = client.request("initialize", {
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": "fino-mcp-playground-check", "version": "0.1.0"},
    })["result"]
    assert init["protocolVersion"] == "2025-11-25", init
    assert "tools" in init["capabilities"], init
    client.send({"method": "notifications/initialized"})

    return {item["name"]: item for item in client.request("tools/list")["result"]["tools"]}


def verify(client, count):
    tools = initialize_and_list(client)
    assert set(tools) == set(TOOLS), tools
    lisp, luau = ({key: value for key, value in tools[name].items() if key != "name"} for name in TOOLS)
    assert lisp == luau, tools
    for name in TOOLS:
        definition = tools[name]
        assert definition["inputSchema"]["required"] == ["file"], definition
        assert definition["inputSchema"]["properties"]["file"]["type"] == "string", definition
        assert set(definition["outputSchema"]["required"]) == {"file", "bytes", "lines", "words"}, definition
        assert definition["annotations"]["readOnlyHint"] is True
    print("tools/list returned identical input/output schemas, description, and read-only annotations.")

    for filename, expected in [
        ("notes.txt", {"file": "notes.txt", "bytes": count, "lines": 3, "words": 4}),
        ("empty.txt", {"file": "empty.txt", "bytes": 0, "lines": 0, "words": 0}),
    ]:
        results = [client.tool_call(name, {"file": filename})["result"] for name in TOOLS]
        for result in results:
            assert not result.get("isError", False), result
            assert result["structuredContent"] == expected, result
            assert json.loads(result["content"][0]["text"]) == expected, result
        print(f"{filename} matched from both tools: {json.dumps(expected, sort_keys=True)}")

    for arguments in (
        {"file": 42}, {"file": "notes.txt", "extra": True},
        {"file": "../outside.txt"}, {"file": "link.txt"}, {"file": "folder"},
    ):
        for name in TOOLS:
            reply = client.tool_call(name, arguments)
            result = reply.get("result", {})
            assert "error" in reply or result.get("isError"), reply
            assert "structuredContent" not in result, reply
    print("Both tools rejected invalid arguments, directory reads, traversal, and symlinks.")
    return tools


def verify_bad_argument(binary, bad, expected_type):
    diagnostic = subprocess.run([binary, "check", bad], capture_output=True, text=True, timeout=15)
    lines = bad.read_text().splitlines()
    number, source = next((i, line) for i, line in enumerate(lines, 1) if "42" in line)
    column = source.index("42") + 1
    expected_error = f"{bad}:{number}:{column}: TypeError: Expected this to be '{expected_type}', but got 'number'"
    underline = " " * (column - 1) + ("^^" if bad.suffix == ".clj" else "^")
    assert diagnostic.returncode == 1, diagnostic
    assert diagnostic.stderr.splitlines() == [expected_error, source, underline], diagnostic.stderr
    print(f"{bad.name} pointed to 42 at {number}:{column}, expected {expected_type}.")


def verify_scripts(binary, directory, root, definitions, expected):
    # exec keeps the PID so we can detect leaked children as soon as the script exits.
    runner = directory / "record-server"
    runner.write_text('#!/bin/sh\nprintf "%s\\n" "$$" >> "$MCP_PID_FILE"\nexec "$MCP_RUNNER" "$@"\n')
    runner.chmod(0o700)
    pid_file = directory / "children"
    env = dict(os.environ, MCP_RUNNER=str(binary), MCP_PID_FILE=str(pid_file))

    def run(script, filename):
        pid_file.write_text("")
        result = subprocess.run(
            [binary, "run", script, runner, root, filename],
            env=env, capture_output=True, text=True, timeout=15,
        )
        pids = pid_file.read_text().splitlines()
        assert len(pids) == 1, (script, pids, result.stderr)
        try:
            os.kill(int(pids[0]), 0)
        except ProcessLookupError:
            pass
        else:
            raise AssertionError(f"server {pids[0]} still alive after {script}")
        return result

    for suffix in ("clj", "luau"):
        entry = HERE / "clients" / f"file-summary.{suffix}"
        subprocess.run([binary, "check", entry], check=True, timeout=15)
        verify_bad_argument(binary, entry.with_name(f"bad-call.{suffix}"), "Object")
        for filename in ("notes.txt", "missing.txt"):
            result = run(entry, filename)
            assert result.returncode == 0, result.stderr
            report = json.loads(result.stdout)
            assert {tool["name"]: tool for tool in report["tools"]} == definitions
            assert set(report["results"]) == set(TOOLS)
            for response in report["results"].values():
                if filename == "missing.txt":
                    assert response["isError"] and response["content"][0]["text"], response
                else:
                    assert not response.get("isError"), response
                    assert response["structuredContent"] == expected, response
                    assert json.loads(response["content"][0]["text"]) == expected, response
        print(f"{entry.name} listed both tools, got both summaries and both missing-file errors.")

    generator = HERE / "generate-wrapper.luau"
    subprocess.run([binary, "check", generator], check=True, timeout=15)
    typed = HERE / "clients" / "typed"
    for suffix in ("clj", "luau"):
        verify_bad_argument(binary, typed / f"bad-field.{suffix}", "string")

    for tool in TOOLS:
        generated = run(generator, tool)
        assert generated.returncode == 0, generated.stderr
        if tool == "file_summary_lisp":
            clients = typed
            assert (typed / "file-summary-tool.luau").read_text() == generated.stdout, "regenerate the wrapper"
        else:
            clients = directory / tool
            shutil.copytree(typed, clients)
            (clients / "file-summary-tool.luau").write_text(generated.stdout)
        for suffix in ("clj", "luau"):
            entry = clients / f"file-summary.{suffix}"
            subprocess.run([binary, "check", entry], check=True, timeout=15)
            response = run(entry, "notes.txt")
            assert response.returncode == 0, response.stderr
            assert json.loads(response.stdout) == expected, response.stdout
        print(f"Generated {tool} wrapper from tools/list. Both typed clients returned {expected}.")

    failing = directory / "callback-error.luau"
    failing.write_text('''-- fino: script
local mcp = require("@fino/mcp")
local ctx, args = ...
return mcp.with_stdio(ctx, {command = args[1], args = {"mcp", "serve", "--root", args[2]}}, function(c)
    assert(#c.list_tools() == 2)
    error("intentional callback failure")
end)
''')
    result = run(failing, "notes.txt")
    assert result.returncode != 0 and "intentional callback failure" in result.stderr, result
    print("Each script used one server process per invocation and reaped it, including on callback error.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--fino", type=Path, default=HERE / "target/debug/fino")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-mcp-") as temp, tempfile.TemporaryFile() as log:
        directory = Path(temp)
        root = directory / "files"
        root.mkdir()
        notes = "alpha café\r\n\ntwo\twords".encode()
        (root / "notes.txt").write_bytes(notes)
        (root / "empty.txt").touch()
        (root / "folder").mkdir()
        (directory / "outside.txt").write_text("outside the configured root")
        (root / "link.txt").symlink_to(directory / "outside.txt")
        with subprocess.Popen(
            [args.fino, "mcp", "serve", "--root", root],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, bufsize=0,
        ) as process:
            try:
                definitions = verify(Client(process), len(notes))
                assert (root / "notes.txt").read_bytes() == notes
                assert (root / "empty.txt").stat().st_size == 0
                process.stdin.close()
                assert process.wait(timeout=5) == 0
            except BaseException:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                log.seek(0)
                if error := log.read():
                    print(error.decode(errors="replace"))
                raise
        expected = {"file": "notes.txt", "bytes": len(notes), "lines": 3, "words": 4}
        verify_scripts(args.fino.resolve(), directory, root, definitions, expected)
        assert (root / "notes.txt").read_bytes() == notes


if __name__ == "__main__":
    main()
