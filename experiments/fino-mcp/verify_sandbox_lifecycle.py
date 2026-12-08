"""Exercise packed MCP admission, deadlines, and EOF with real machines."""
import argparse
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import time

from verify import Client, initialize_and_list
from verify_code_mode import HERE, server, success
from verify_smol import engine_output


def send_run(client, request_id, source):
    client.send({"id": request_id, "method": "tools/call",
                 "params": {"name": "run", "arguments": {"language": "luau", "source": source}}})


def inventory(engine):
    return {row["name"]: row for row in json.loads(engine_output(engine, "ls", "--json"))}


def spin(seconds):
    return f"local t = os.clock(); while os.clock() - t < {seconds} do end; return 1"


def verify(binary, engine, pack, workspace):
    env = dict(os.environ, SMOLVM=str(engine), PATH=str(binary.parent) + os.pathsep + os.environ["PATH"])
    with server(binary, workspace, env, "--smol-pack", pack, timeout=65) as client:
        for ident in (21, 22, 23):
            send_run(client, ident, spin(2))
        replies, buffer = {}, bytearray()
        deadline = time.monotonic() + 60
        while len(replies) < 3:
            assert select.select([client.process.stdout], [], [], max(0, deadline-time.monotonic()))[0], replies
            chunk = os.read(client.process.stdout.fileno(), 65536)
            assert chunk
            buffer.extend(chunk)
            while b"\n" in buffer:
                line, _, buffer = buffer.partition(b"\n")
                msg = json.loads(line)
                replies[msg["id"]] = msg["result"]
        busy = [r for r in replies.values() if r.get("isError")]
        completed = [r["structuredContent"] for r in replies.values() if not r.get("isError")]
        assert len(busy) == 1 and "slots are busy" in busy[0]["content"][0]["text"], replies
        assert len(completed) == 2 and all(r["value"] == 1 for r in completed)
        assert len({r["execution"]["machine"] for r in completed}) == 2
        assert all(r["execution"]["machine"] not in inventory(engine) for r in completed)
        print("Three simultaneous calls admitted two; both machines were deleted before their replies.", flush=True)

        start = time.monotonic()
        failed = client.tool_call("run", {"language":"luau", "source":spin(90)})["result"]
        elapsed = time.monotonic() - start
        assert failed["isError"] and "timed out" in failed["content"][0]["text"], failed
        assert 30 <= elapsed < 65, elapsed
        assert success(client, "run", {"language":"luau", "source":"return 7"})["value"] == 7
        print(f"Deadline returned in {elapsed:.1f}s; same server accepted another run.", flush=True)

    before = inventory(engine)
    with subprocess.Popen([binary, "mcp", "code", "--workspace", workspace, "--smol-pack", pack],
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env) as proc:
        client = Client(proc)
        initialize_and_list(client)
        send_run(client, 24, spin(2))
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            names = set(inventory(engine)) - before.keys()
            if len(names) == 1:
                break
            time.sleep(.05)
        else:
            raise AssertionError("did not observe requested VM")
        name, = names
        storage = Path(engine_output(engine, "data-dir", "--name", name).strip())
        assert storage.is_dir()
        proc.stdin.close()
        assert proc.wait(timeout=50) == 0, proc.stderr.read()
        assert name not in inventory(engine) and not storage.exists(), name
        print("Closing MCP stdin during a run removed the observed machine and its disk.", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, default=HERE/"target/debug/fino")
    parser.add_argument("--pack", type=Path, default=HERE/"target/smol-images/fino-runtime.smolmachine")
    parser.add_argument("--engine", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-lifecycle-") as tmp:
        verify(args.host.resolve(strict=True), args.engine.resolve(strict=True), args.pack.resolve(strict=True), Path(tmp))
