"""Debug the reference project's shared Luau module with a pinned Lute DAP server."""

import argparse
import asyncio
from contextlib import asynccontextmanager, suppress
from itertools import count
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
PROJECT = HERE.parent / "reference-project"
LUTE_VERSION = "1.0.1-nightly.20261209"
EXPECTED_OUTPUT = "sample.txt: 2 lines\n"


def executable(value):
    path = shutil.which(value)
    if path is None:
        raise argparse.ArgumentTypeError(f"executable not found: {value}")
    return Path(path).absolute()


def expect(actual, expected):
    if actual != expected:
        raise SystemExit(f"expected {expected!r}, got {actual!r}")


def run(argv, root):
    try:
        result = subprocess.run(argv, cwd=root, capture_output=True, timeout=30)
    except subprocess.TimeoutExpired as error:
        raise SystemExit(f"{argv!r} timed out after {error.timeout} seconds") from None
    if result.returncode:
        raise SystemExit(
            f"{argv!r}: exited with status {result.returncode}\n"
            f"{result.stdout!r}\n{result.stderr!r}"
        )
    return result


class Adapter:
    def __init__(self, process):
        self.input = process.stdin
        self.output = process.stdout
        self.sequence = count(1)
        self.events = []

    async def receive(self):
        headers = await self.output.readuntil(b"\r\n\r\n")
        length = next(
            int(line.split(b":", 1)[1])
            for line in headers.split(b"\r\n")
            if line.lower().startswith(b"content-length:")
        )
        return json.loads(await self.output.readexactly(length))

    async def request(self, command, **arguments):
        sequence = next(self.sequence)
        message = json.dumps({
            "type": "request", "seq": sequence, "command": command, "arguments": arguments,
        }).encode("utf-8")
        self.input.write(f"Content-Length: {len(message)}\r\n\r\n".encode() + message)
        await self.input.drain()
        while True:
            reply = await self.receive()
            if reply["type"] == "event":
                self.events.append(reply)
                continue
            if reply.get("request_seq") != sequence or not reply.get("success"):
                raise SystemExit(f"{command}: unexpected DAP response {reply!r}")
            return reply.get("body", {})

    async def event(self, *names):
        for index, message in enumerate(self.events):
            if message["event"] in names:
                return self.events.pop(index)
        while True:
            message = await self.receive()
            if message["type"] != "event":
                raise SystemExit(f"expected DAP event {names!r}, got {message!r}")
            if message["event"] in names:
                return message
            self.events.append(message)


@asynccontextmanager
async def dap_session(lute, root):
    process = await asyncio.create_subprocess_exec(
        lute, "debug", "serve", cwd=root, stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
    )
    try:
        adapter = Adapter(process)
        capabilities = await adapter.request(
            "initialize", adapterID="lute", linesStartAt1=True, columnsStartAt1=True,
        )
        expect(capabilities["supportsConfigurationDoneRequest"], True)
        await adapter.event("initialized")
        yield adapter
        await adapter.request("disconnect")
        expect(await process.wait(), 0)
    finally:
        if process.returncode is None:
            with suppress(ProcessLookupError):
                process.kill()
            await process.wait()


async def verify_dap(lute, root):
    project_module = root / "src" / "lines.luau"
    breakpoint_line = 5
    async with dap_session(lute, root) as adapter:
        response = await adapter.request(
            "setBreakpoints", source={"path": str(project_module)},
            breakpoints=[{"line": breakpoint_line}],
        )
        initial = response["breakpoints"][0]
        expect(initial["verified"], False)
        expect(initial["reason"], "pending")
        # Lute can delay the launch response until configurationDone arrives.
        await adapter.request("configurationDone")
        await adapter.request("launch", program=str(root / "debug-entry.luau"))

        verified = await adapter.event("breakpoint", "terminated")
        expect(verified["event"], "breakpoint")
        installed = verified["body"]["breakpoint"]
        expect(installed["verified"], True)
        expect(installed["line"], breakpoint_line)
        stopped = await adapter.event("stopped", "terminated")
        expect(stopped["event"], "stopped")
        expect(stopped["body"]["reason"], "breakpoint")
        expect(stopped["body"]["hitBreakpointIds"], [installed["id"]])
        thread = stopped["body"]["threadId"]
        stack = (await adapter.request("stackTrace", threadId=thread))["stackFrames"]
        frame = stack[0]
        expect(Path(frame["source"]["path"]).resolve(), project_module)
        expect(frame["line"], breakpoint_line)
        scopes = (await adapter.request("scopes", frameId=frame["id"]))["scopes"]
        locals_ref = next(scope["variablesReference"] for scope in scopes
                          if scope.get("presentationHint") == "locals")
        variables = (await adapter.request("variables", variablesReference=locals_ref))["variables"]
        breaks = next(variable for variable in variables if variable["name"] == "breaks")
        expect((breaks["type"], breaks["value"]), ("number", "2"))
        print(f"Breakpoint: src/lines.luau:{breakpoint_line}, local breaks = {breaks['value']}")

        await adapter.request("continue", threadId=thread)
        exited = await adapter.event("exited")
        expect(exited["body"]["exitCode"], 0)
        await adapter.event("terminated")
        output = "".join(event["body"]["output"] for event in adapter.events
                         if event["event"] == "output" and event["body"]["category"] == "stdout")
        expect(output, EXPECTED_OUTPUT)
        print("Continue: DAP reported exit 0 and the same output as Fino")

    async with dap_session(lute, root) as adapter:
        await adapter.request("setExceptionBreakpoints", filters=["uncaught"])
        await adapter.request("configurationDone")
        await adapter.request("launch", program=str(root / "main.luau"))
        stopped = await adapter.event("stopped", "exited", "terminated")
        expect(stopped["event"], "stopped")
        expect(stopped["body"]["reason"], "exception")
        expect('error requiring module "@fino/host"' in stopped["body"]["text"], True)
        print("Original Fino entry: Lute DAP stopped at the missing @fino/host import")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", type=executable, required=True)
    parser.add_argument("--lute", type=executable, required=True)
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(prefix="fino-lute-debugger-") as temporary:
        root = Path(temporary).resolve()
        expect(run([args.lute, "--version"], root).stdout.decode().strip(), LUTE_VERSION)
        shutil.copytree(PROJECT, root, dirs_exist_ok=True)
        shutil.copyfile(HERE / "debug-entry.luau", root / "debug-entry.luau")

        report = run([args.fino, "check", "--json", "main.luau"], root)
        expect(json.loads(report.stdout), {"ok": True, "diagnostics": []})
        tests = json.loads(run([args.fino, "test", "--json"], root).stdout)
        expect((tests["passed"], tests["failed"]), (2, 0))
        expect(run([args.fino, "tasks", "run", "report"], root).stdout.decode(), EXPECTED_OUTPUT)
        print("Fino: project check, two tests, and the report task passed")

        run([args.lute, "check", "debug-entry.luau"], root)
        try:
            asyncio.run(asyncio.wait_for(verify_dap(args.lute, root), timeout=30))
        except asyncio.TimeoutError:
            raise SystemExit("Lute DAP fixture timed out") from None


if __name__ == "__main__":
    main()
