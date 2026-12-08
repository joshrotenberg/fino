"""Discover a binding over MCP, then compare host and offline packed runs."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import tempfile
import time

from build_smol_image import HERE, PACK
from verify_code_mode import HEADER, server, success
from verify_publish import consumers
from verify_smol import PUBLISHED, engine_output


def observed_run(client, engine, job):
    # Observe the engine independently of the MCP response.
    seen = {}
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(client.tool_call, "run", job)
        while not pending.done():
            for row in json.loads(engine_output(engine, "ls", "--json")):
                seen[row["name"]] = row
            time.sleep(0.025)
        result = pending.result()["result"]
    data = result["structuredContent"]
    execution = data["execution"]
    name = execution["machine"]
    assert execution == {"backend": "smol", "network": False, "machine": name}
    assert name in seen and seen[name]["network"] is False, seen
    assert name not in engine_output(engine, "ls", "--quiet").splitlines()
    return result


def verify(binary, pack, engine, workspace):
    env = dict(os.environ, SMOLVM=str(engine), PATH=str(binary.parent) + os.pathsep + os.environ["PATH"])
    (workspace / "docs").mkdir()
    filename = "café notes.txt"
    notes = workspace / "docs" / filename
    notes.write_bytes("alpha café\r\n\ntwo\twords".encode())
    shutil.copyfile(PUBLISHED, workspace / PUBLISHED.name)
    with server(binary, workspace, env) as host, server(
        binary, workspace, env, "--smol-pack", pack, timeout=60
    ) as vm:
        tools = vm.request("tools/list")["result"]["tools"]
        run = next(t for t in tools if t["name"] == "run")
        assert "files" in run["inputSchema"]["properties"] and "offline" in run["description"]
        [match] = success(vm, "search", {"query": "whitespace delimited document"})["matches"]
        assert match["member"] == "count" and '["file"]: string' in match["signature"]
        print(f"search found {match['module']} / {match['member']} {match['signature']}")
        machines = set()
        for language, source in consumers(match).items():
            job = {"language": language, "source": source, "argv": ["docs", filename]}
            baseline = success(host, "run", job)
            job["files"] = [f"docs/{filename}"]
            result = observed_run(vm, engine, job)
            data = result["structuredContent"]
            assert not result.get("isError") and data["run_id"]
            fields = ["value", "stdout", "stderr", "exit_code"]
            assert [data[k] for k in fields] == [baseline[k] for k in fields] == [4, "4\n", "", 0], data
            assert type(data["value"]) is int
            machine = data["execution"]["machine"]
            assert machine not in machines
            machines.add(machine)
            print(f"{language}: value 4, stdout '4\\n', exit 0; observed offline VM {machine} and its removal.")
            receipt = success(vm, "save", {"name": "consumer", "run_id": data["run_id"]})
            assert Path(receipt["path"]).read_bytes() == HEADER + source.encode()

        # Same source, same workspace, but the input wasn't selected for transfer.
        result = observed_run(vm, engine, dict(job, files=[]))
        data = result["structuredContent"]
        assert result["isError"] and data["exit_code"] != 0 and "run_id" not in data, result
        assert filename in data["stderr"] or "No such file" in data["stderr"], data

        # Exercise the guest module invocation protocol and keep exit status, value
        # and both output streams independent of each other.
        module = """return {check = function(ctx, args)
    print('message'); ctx.io['write-error-line']('detail'); ctx.set_exit_code(23)
    return {value = args.n}
end}"""
        result = observed_run(vm, engine, {"language":"luau", "source":module,
                                           "invoke":{"member":"check", "args":{"n":7}}})
        data = result["structuredContent"]
        assert not result.get("isError") and data["value"] == {"value":7} and data["exit_code"] == 23, result
        assert data["stdout"].startswith("message\n") and data["stderr"] == "detail\n", data

        outside = workspace.parent / "other.txt"
        outside.write_text("private fixture")
        (workspace / "link.txt").symlink_to(outside)
        for path in ("../other.txt", str(outside), "link.txt", "docs"):
            result = vm.tool_call("run", dict(job, files=[path]))["result"]
            assert result["isError"] and "staging" in result["content"][0]["text"], result
        print("Save, module invocation, separate streams, missing input and workspace file bounds passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, default=HERE / "target/debug/fino")
    parser.add_argument("--pack", type=Path, default=PACK)
    parser.add_argument("--engine", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-code-smol-") as directory:
        work = Path(directory) / "workspace"
        work.mkdir()
        verify(args.host.resolve(strict=True), args.pack.resolve(strict=True), args.engine.resolve(strict=True), work)
