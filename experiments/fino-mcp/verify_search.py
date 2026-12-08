"""Discover a binding in an empty workspace using only a description, then use it."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from verify_code_mode import HEADER, HERE, server, success


def word_count_sources(match):
    # The client knows its task and both languages. MCP supplies the import and member.
    module = json.dumps(match["module"])
    member = match["member"]
    assert member.isidentifier()
    return {
        "fino": f'''(let [api (require {module})
      row (api.{member} ctx (get argv 1) {{:file (get argv 2)}})]
  row.words)
''',
        "luau": f'''--!strict
local api = require({module})
local ctx, argv: {{string}} = ...
local row = api.{member}(ctx, argv[1], {{file = argv[2]}})
return row.words
''',
    }


def verify(binary, directory):
    workspace = directory / "empty workspace"
    workspace.mkdir()
    bindir = directory / "bin"
    bindir.mkdir()
    (bindir / "fino").symlink_to(binary)
    env = dict(os.environ, PATH=str(bindir) + os.pathsep + os.environ["PATH"])
    name = "café notes.txt"
    (directory / name).write_bytes("alpha café\r\n\ntwo\twords".encode())
    (directory / "other.txt").write_text("one two")
    with server(binary, workspace, env) as client:
        assert success(client, "search", {"query": "resize photos"}) == {"matches": []}
        [match] = success(client, "search", {"query": "COUNT bytes, words and lines"})["matches"]
        assert "words" in match["description"].lower(), match
        assert '["file"]: string' in match["signature"] and '["words"]: number' in match["signature"], match
        print(f"Search returned {match['module']} / {match['member']} {match['signature']}")
        assert not list(workspace.iterdir())
        for language, source in word_count_sources(match).items():
            run = success(client, "run", {"language": language, "source": source, "argv": [str(directory), name]})
            assert (run["value"], run["stdout"], run["stderr"], run["exit_code"]) == (4, "4\n", "", 0), run
            receipt = success(client, "save", {"name": "count-words", "run_id": run["run_id"]})
            path = Path(receipt["path"])
            assert path.read_bytes() == HEADER + source.encode() and os.access(path, os.X_OK)
            subprocess.run([binary, "check", path], check=True, timeout=10)
            for filename, output in [(name, b"4\n"), ("other.txt", b"2\n")]:
                cli = subprocess.run([path, directory, filename], cwd=directory, env=env, capture_output=True, timeout=10)
                assert (cli.returncode, cli.stdout, cli.stderr) == (0, output, b""), cli
            # The displayed file type also applies at the authored call site.
            bad = source.replace("(get argv 2)" if language == "fino" else "argv[2]", "42")
            checked = subprocess.run(
                [binary, "check", "--lang", language, "-e", bad], cwd=workspace, env=env,
                capture_output=True, text=True, timeout=10,
            )
            line_no, line = next((n, line) for n, line in enumerate(bad.splitlines(), 1) if "42" in line)
            assert checked.returncode == 1 and f"<eval>.{language}:{line_no}:{line.index('42') + 1}:" in checked.stderr, checked
            assert "Expected this to be 'string', but got 'number'" in checked.stderr, checked.stderr
            print(f"{language}: checked, ran, saved, and ran the CLI on both inputs.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--fino", type=Path, default=HERE / "target/debug/fino")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-search-") as temp:
        verify(args.fino.resolve(), Path(temp).resolve())
