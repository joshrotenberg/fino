"""Compare an MCP run, the exact source saved by run ID, and a direct CLI execution."""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from verify import Client, HERE, initialize_and_list

HEADER = b"#!/usr/bin/env fino\n"


@contextmanager
def server(binary, workspace, env, *options, timeout=5):
    with tempfile.TemporaryFile() as log, subprocess.Popen(
        [binary, "mcp", "code", "--workspace", workspace, *options],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, bufsize=0, env=env,
    ) as proc:
        try:
            client = Client(proc, timeout=timeout)
            assert set(initialize_and_list(client)) == {"search", "run", "save"}
            yield client
            proc.stdin.close()
            assert proc.wait(timeout=5) == 0
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
            log.seek(0)
            assert not (stderr := log.read()), stderr


def success(client, name, args):
    reply = client.tool_call(name, args)
    assert "result" in reply, reply
    result = reply["result"]
    assert not result.get("isError"), result
    return result["structuredContent"]


def run_and_save(binary, workspace, env, root, filename, stem="saved-file-summary"):
    # Both calls finish before either save. Each receipt must identify its own body.
    runs = {}
    expected = f"{filename}\t23\t3\t4"
    with server(binary, workspace, env) as client:
        for language in ("fino", "luau"):
            sample = (HERE / "scripts" / f"file-summary.{language}").read_bytes()
            assert sample.startswith(HEADER)
            source = sample[len(HEADER):]
            args = {"language": language, "source": source.decode(), "argv": [str(root), filename]}
            result = success(client, "run", args)
            assert result["value"] == expected, result
            assert (result["exit_code"], result["stdout"], result["stderr"]) == (0, expected + "\n", "")
            runs[language] = (result, source)
        assert runs["fino"][0]["run_id"] != runs["luau"][0]["run_id"]

        for language in reversed(runs):
            result, body = runs[language]
            save = {"run_id": result["run_id"], "name": stem}
            receipt = success(client, "save", save)
            path = workspace / f"{stem}.{language}"
            assert receipt == {"run_id": result["run_id"], "language": language, "path": str(path)}
            assert os.access(path, os.X_OK) and path.read_bytes() == HEADER + body
            for command in ([path], [binary, path]):
                cli = subprocess.run([*command, root, filename], cwd=root, env=env, capture_output=True, timeout=10)
                assert (cli.returncode, cli.stdout, cli.stderr) == (
                    result["exit_code"], result["stdout"].encode(), result["stderr"].encode(),
                ), cli
            again = subprocess.run([path, root, "empty.txt"], cwd=root, env=env, capture_output=True, timeout=10)
            assert (again.returncode, again.stdout, again.stderr) == (0, b"empty.txt\t0\t0\t0\n", b""), again
            assert client.tool_call("save", save)["result"]["isError"]
            assert path.read_bytes() == HEADER + body
            print(f"{language}: run {result['run_id']} -> {path.name}; CLI and MCP both returned {expected!r}.")
    return runs["fino"][0]["run_id"]


def verify(binary, directory):
    workspace = directory / "my scripts"
    workspace.mkdir()
    shutil.copy2(HERE / "scripts/summary-cli.luau", workspace)
    wrappers = directory / "clients/typed"
    wrappers.mkdir(parents=True)
    shutil.copy2(HERE / "clients/typed/file-summary-tool.luau", wrappers)
    root = directory / "inputs"
    root.mkdir()
    filename = "-e café notes.txt"
    (root / filename).write_bytes("alpha café\r\n\ntwo\twords".encode())
    (root / "empty.txt").touch()
    bindir = directory / "bin"
    bindir.mkdir()
    (bindir / "fino").symlink_to(binary)
    env = dict(os.environ, PATH=str(bindir) + os.pathsep + os.environ["PATH"])
    previous_id = run_and_save(binary, workspace, env, root, filename)

    with server(binary, workspace, env) as client:
        assert client.tool_call("save", {"run_id": previous_id, "name": "previous"})["result"]["isError"]
        bad = client.tool_call("run", {"language":"fino", "source":'(error "intentional failure")'})["result"]
        assert bad["isError"] and "intentional failure" in bad["structuredContent"]["stderr"], bad
        assert "run_id" not in bad["structuredContent"]
        body = 'local ctx = ...\r\nprint("message")\r\nctx.io["write-error-line"]("café")\r\nctx.set_exit_code(23)\r\nreturn 42'
        result = success(client, "run", {"language":"luau", "source":body})
        assert result["value"] == 42 and result["exit_code"] == 23
        assert (result["stdout"], result["stderr"]) == ("message\n42\n", "café\n")
        assert client.tool_call("save", {"run_id":result["run_id"], "name":"../outside"})["result"]["isError"]
        receipt = success(client, "save", {"run_id":result["run_id"], "name":"status"})
        path = Path(receipt["path"])
        assert path.read_bytes() == HEADER + body.encode()
        proc = subprocess.run([path], env=env, capture_output=True, timeout=10)
        assert (proc.returncode, proc.stdout, proc.stderr) == (23, b"message\n42\n", "café\n".encode())
        print("Verified separate return value and streams, exit 23, CRLF, and no final newline.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--fino", type=Path, default=HERE / "target/debug/fino")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-code-") as temp:
        verify(args.fino.resolve(), Path(temp).resolve())
