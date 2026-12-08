"""Publish from one real code-mode server and use only search from a second one."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from verify_code_mode import HERE, server, success


def failure(client, tool, args, message):
    result = client.tool_call(tool, args)["result"]
    assert result.get("isError"), result
    assert message in result["content"][0]["text"], result


def build_source(summary):
    return f'''--!strict
local mcp = require("@fino/mcp")
local summary = require({json.dumps(summary["module"])})

type Args = {{directory: string, file: string}}

local function count(ctx: mcp.Context, args: Args): number
    return summary.{summary["member"]}(ctx, args.directory, {{file = args.file}}).words
end

local function main(ctx: mcp.Context, argv: {{string}}): number
    return count(ctx, {{directory = argv[1], file = argv[2]}})
end

return {{count = count, main = main}}
'''


def consumers(binding):
    module, member = json.dumps(binding["module"]), binding["member"]
    return {
        "luau": f'''--!strict
local tool = require({module})
local ctx, argv: {{string}} = ...
return tool.{member}(ctx, {{directory = argv[1], file = argv[2]}})
''',
        "fino": f'''(let [tool (require {module})]
  (tool.{member} ctx {{:directory (get argv 1) :file (get argv 2)}}))
''',
    }


def verify(binary, work, data):
    env = dict(os.environ, PATH=str(binary.parent) + os.pathsep + os.environ["PATH"])
    filename = "café notes.txt"
    (data / filename).write_text("alpha café\r\n\ntwo\twords")
    (data / "second.txt").write_text("new input")
    (data / "empty.txt").touch()
    fields = {"directory": str(data), "file": filename}
    contract = {
        "description": "Count whitespace-delimited words in a text document.",
        "inputs": {"directory": "string", "file": "string"},
        "returns": "number",
    }
    query = {"query": "whitespace delimited document"}
    with server(binary, work, env) as first:
        first_pid = first.process.pid
        [summary] = success(first, "search", {"query": "bytes lines words"})["matches"]
        source = build_source(summary)
        invocation = {"language": "luau", "source": source, "invoke": {"member": "count", "args": fields}}
        run = success(first, "run", invocation)
        assert (run["value"], run["stdout"], run["exit_code"]) == (4, "4\n", 0), run
        save = {"run_id": run["run_id"], "name": "word-count", "publish": contract}
        failure(first, "save", dict(save, publish=dict(contract, returns="string")), "does not match")
        # The sample happens to return a number, but the function also allows a string.
        widened = source.split("local function main")[0].replace("args: Args): number", "args: Args): number | string")
        widened += "return {count = count}\n"
        wide = success(first, "run", dict(invocation, source=widened))
        assert wide["value"] == 4
        failure(first, "save", dict(save, run_id=wide["run_id"]), "TypeError")
        assert not list(work.iterdir()), list(work.iterdir())
        receipt = success(first, "save", save)
        path = Path(receipt["path"])
        original_bytes = path.read_bytes()
        assert original_bytes.startswith(source.encode())
        failure(first, "save", save, "exist")
        assert path.read_bytes() == original_bytes
        assert receipt["binding"] in success(first, "search", query)["matches"]
        print(f"Session {first_pid} discovered {summary['module']}, ran count = 4, and published {path.name}.")

    with server(binary, work, env) as fresh:
        assert first_pid != fresh.process.pid
        failure(fresh, "save", save, "unknown run ID")
        [found] = success(fresh, "search", query)["matches"]
        assert found == receipt["binding"], found
        assert found["signature"] == '(ctx: mcp.Context, args: { ["directory"]: string, ["file"]: string }) -> number'
        print(f"Fresh session {fresh.process.pid} found {found['module']} / {found['member']} {found['signature']}")
        for language, body in consumers(found).items():
            for name, expected in [(filename, 4), ("second.txt", 2), ("empty.txt", 0)]:
                result = success(fresh, "run", {"language": language, "source": body, "argv": [str(data), name]})
                assert (result["exit_code"], result["value"], result["stdout"], result["stderr"]) == (0, expected, f"{expected}\n", ""), result
            bad = body.replace("argv[2]" if language == "luau" else "(get argv 2)", "42")
            check = subprocess.run([binary, "check", "--lang", language, "-e", bad], cwd=work,
                                   env=env, capture_output=True, text=True, timeout=10)
            line_no, line = next((n, ln) for n, ln in enumerate(bad.splitlines(), 1) if "42" in ln)
            assert check.returncode == 1 and f":{line_no}:{line.index('42') + 1}:" in check.stderr, check
            assert "Expected this to be 'string', but got 'number'" in check.stderr, check.stderr
            print(f"{language}: fresh calls returned 4, 2, 0; checker pointed at 42 in file.")
    cli = subprocess.run([binary, path, data, "second.txt"], cwd=data, env=env, capture_output=True, timeout=10)
    assert (cli.returncode, cli.stdout, cli.stderr) == (0, b"2\n", b""), cli
    with server(binary, data, env) as separate:
        assert success(separate, "search", query) == {"matches": []}
        # Fino modules follow the same publication path and keep their original syntax.
        lisp = f'''(let [summary (require {json.dumps(summary["module"])})]
  {{:count (fn [ctx args]
            (let [row (summary.{summary["member"]} ctx args.directory {{:file args.file}})] row.words))}})
'''
        run = success(separate, "run", {"language": "fino", "source": lisp,
                                       "invoke": {"member": "count", "args": fields}})
        assert run["value"] == 4
        lisp_receipt = success(separate, "save", dict(save, run_id=run["run_id"]))
        [found] = success(separate, "search", query)["matches"]
        assert found == lisp_receipt["binding"] and found["module"].endswith(".clj"), found
        for language, body in consumers(found).items():
            result = success(separate, "run", {"language": language, "source": body,
                                               "argv": [str(data), "second.txt"]})
            assert result["value"] == 2, result
    print("CLI returned 2. The publication was visible only in its workspace.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--fino", type=Path, default=HERE / "target/debug/fino")
    parser.add_argument("--workspace", type=Path, help="create a new directory and keep the published example")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-publish-") as temp:
        data = Path(temp).resolve()
        work = args.workspace.resolve() if args.workspace else data / "workspace"
        work.mkdir()
        verify(args.fino.resolve(), work, data)
