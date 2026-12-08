"""Qualify automatic imports and publication over real packed MCP stdio."""
import argparse
import os
from pathlib import Path
import tempfile

from verify_code_mode import HERE, server, success
from verify_code_smol import observed_run
from verify_publish import build_source, consumers, failure
from verify_smol import PUBLISHED, engine_output


def verify(binary, engine, pack, work, runtime_pack=None):
    # Packed publication must succeed even when the host analyzer is unavailable.
    # The temporary host-only PATH entry is outside the workspace snapshot.
    path_guard = work.parent / "host-only-bin"
    path_guard.mkdir()
    analyzer = path_guard / "luau-analyze"
    analyzer.write_text("#!/bin/sh\necho unexpected-host-check >&2\nexit 73\n")
    analyzer.chmod(0o755)
    env = dict(os.environ, SMOLVM=str(engine),
               PATH=os.pathsep.join([str(path_guard), str(binary.parent), os.environ["PATH"]]))
    query = {"query": "whitespace delimited document"}
    notes = work / "notes.txt"
    notes.write_text("alpha café\n\ntwo\twords")
    before = set(engine_output(engine, "ls", "--quiet").splitlines())
    with server(binary, work, env, "--smol-pack", pack, timeout=65) as vm:
        [summary] = success(vm, "search", {"query": "bytes lines words"})["matches"]
        source = build_source(summary)
        job = {"language": "luau", "source": source, "files": ["notes.txt"],
               "invoke": {"member": "count", "args": {"directory": ".", "file": "notes.txt"}}}
        good = success(vm, "run", job)
        assert good["value"] == 4, good
        save = {"name": "word-count", "run_id": good["run_id"], "publish": {
            "description": "Count whitespace-delimited words in a text document.",
            "inputs": {"directory": "string", "file": "string"}, "returns": "number"}}
        wider = source.replace("args: Args): number", "args: Args): number | string")
        wide = success(vm, "run", dict(job, source=wider))
        failure(vm, "save", dict(save, run_id=wide["run_id"]), "TypeError")
        assert not (work / PUBLISHED.name).exists()
        receipt = success(vm, "save", save)
        assert Path(receipt["path"]).is_file()
    if runtime_pack:
        with server(binary, work, env, "--smol-pack", runtime_pack, timeout=65) as vm:
            plain = success(vm, "run", job)
            failure(vm, "save", dict(save, name="unchecked", run_id=plain["run_id"]), "could not run luau-analyze")
            assert not (work / "unchecked.tool.luau").exists()
    with server(binary, work, env, "--smol-pack", pack, timeout=65) as vm:
        [tool] = success(vm, "search", query)["matches"]
        assert tool == receipt["binding"]
        folder = work / "facade"
        folder.mkdir()
        (folder / "init.luau").write_text(
            '-- require("./missing-comment")\nlocal text = "require(\'./missing-string\')"\n'
            'local function shadow(require) return require("./missing-shadow") end\n'
            'return require("./adapter")\n')
        (folder / "adapter.clj").write_text('(require "../' + tool["module"][2:] + '")\n')
        for language, source in consumers(dict(tool, module="./facade")).items():
            job = {"language": language, "source": source, "argv": [".", "notes.txt"], "files": ["notes.txt"]}
            data = observed_run(vm, engine, job)["structuredContent"]
            assert (data["value"], data["stdout"], data["stderr"], data["exit_code"]) == (4, "4\n", "", 0)
        notes.write_text("second input")
        assert success(vm, "run", job)["value"] == 2
        (folder / "macros.clj").write_text('{:unwrap (fn [s call] (get call.items 2))}')
        (folder / "expanded.clj").write_text('(require-macros "./macros" [unwrap])\n{:answer (fn [] (unwrap 42))}')
        def luau(source, **kw):
            return {"language": "luau", "source": source, **kw}
        assert success(vm, "run", luau('return require("./facade/expanded").answer()'))["value"] == 42
        (folder / "direct.lua").write_text("return 7")
        dynamic = luau("local name = './facade/direct.lua'; return require(name)")
        assert vm.tool_call("run", dynamic)["result"]["isError"]
        assert success(vm, "run", dict(dynamic, files=["facade/direct.lua"]))["value"] == 7
        (folder / "both.luau").write_text("return 1")
        (folder / "both.lua").write_text("return 2")
        (work / "link").symlink_to(folder, target_is_directory=True)
        for spec, expected in (("./absent", "not found"), ("./facade/both", "ambiguous"),
                               ("../outside", "inside the workspace"), ("./link/direct.lua", "staging"),
                               ("./notes.txt", "unsupported module extension")):
            failure(vm, "run", luau(f'return require("{spec}")'), expected)
        for fn, size, expected in (("large.txt", 16 * 1024**2 + 1, "16 MiB"),
                                   ("large.lua", 1024**2 + 1, "1 MiB")):
            with (work / fn).open("wb") as f:
                f.truncate(size)
            limited = luau("return 1", files=[fn]) if fn.endswith(".txt") else luau(f'return require("./{fn}")')
            failure(vm, "run", limited, expected)
        failure(vm, "run", luau("return 1", files=["notes.txt"]*257), "256 files")
        failure(vm, "run", luau("print(string.rep('x', 1024*1024 + 1))"), "1 MiB")
        assert success(vm, "run", luau("return 9"))["value"] == 9
    assert before == set(engine_output(engine, "ls", "--quiet").splitlines())
    print("Guest publish/reject, fresh search, mixed transitive imports, macro, dynamic opt-in, bounds and cleanup passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, default=HERE/"target/debug/fino")
    parser.add_argument("--pack", type=Path, default=HERE/"target/smol-images/fino-checked.smolmachine")
    parser.add_argument("--runtime-pack", type=Path, help="pack without a checker for a fail-closed test")
    parser.add_argument("--engine", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-staging-") as tmp:
        workspace = Path(tmp) / "workspace"
        workspace.mkdir()
        verify(args.host.resolve(strict=True), args.engine.resolve(strict=True), args.pack.resolve(strict=True), workspace,
               args.runtime_pack.resolve(strict=True) if args.runtime_pack else None)
