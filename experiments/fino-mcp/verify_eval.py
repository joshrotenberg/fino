"""Run the same authored source inline, by path, and through the Unix shebang."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
SHEBANG = "#!/usr/bin/env fino\n"


def save(path, body):
    path.write_bytes((SHEBANG + body).encode())
    path.chmod(0o755)
    return path


def verify(binary, directory):
    # env(1) and the child MCP server must both find this particular playground build.
    bin_dir = directory / "bin"
    bin_dir.mkdir()
    (bin_dir / "fino").symlink_to(binary)
    env = dict(os.environ, PATH=str(bin_dir) + os.pathsep + os.environ["PATH"])
    root = directory / "input rows"
    root.mkdir()
    name = "-e café notes.txt"
    (root / name).write_bytes("alpha café\r\n\ntwo\twords".encode())
    scripts = directory / "my scripts"
    scripts.mkdir()
    shutil.copy2(HERE / "scripts/summary-cli.luau", scripts)
    wrappers = directory / "clients/typed"
    wrappers.mkdir(parents=True)
    shutil.copy2(HERE / "clients/typed/file-summary-tool.luau", wrappers)

    def run(command, cwd):
        p = subprocess.run(command, cwd=cwd, env=env, capture_output=True, timeout=15)
        return p.returncode, p.stdout, p.stderr

    for lang in ("fino", "luau"):
        flags = [] if lang == "fino" else ["--lang", "luau"]
        quick = "(+ 20 22)" if lang == "fino" else "return 20 + 22"
        assert run([binary, *flags, "-e", quick], directory) == (0, b"42\n", b"")
        assert run([binary, "check", *flags, "-e", quick], directory) == (0, b"", b"")
        original = HERE / "scripts" / f"file-summary.{lang}"
        header, body = original.read_bytes().decode().split("\n", 1)
        assert header + "\n" == SHEBANG and os.access(original, os.X_OK)
        saved = save(scripts / original.name, body)
        assert saved.read_bytes() == original.read_bytes()

        def modes(source, path, args):
            return [
                run([binary, *flags, "-e", source, *args], scripts),
                run([binary, path, *args], directory),
                run([path, *args], directory),
            ]

        expected = (0, f"{name}\t23\t3\t4\n".encode(), b"")
        assert modes(body, saved, [root, name]) == [expected] * 3
        assert run([binary, "check", *flags, "-e", body], scripts) == (0, b"", b"")
        assert run([binary, "check", saved], directory) == (0, b"", b"")

        invalid = body.replace("(get argv 2)" if lang == "fino" else "argv[2]", "42")
        bad_path = save(scripts / f"bad-field.{lang}", invalid)
        source_lines = invalid.splitlines()
        line, text = next((n, text) for n, text in enumerate(source_lines, 1) if "42" in text)
        col = text.index("42") + 1
        for command, cwd, label, physical in [
            ([binary, "check", *flags, "-e", invalid], scripts, f"<eval>.{lang}", line),
            ([binary, "check", bad_path], directory, bad_path, line + 1),
        ]:
            rc, out, err = run(command, cwd)
            expected_diag = [
                f"{label}:{physical}:{col}: TypeError: Expected this to be 'string', but got 'number'",
                text, " " * (col - 1) + ("^^" if lang == "fino" else "^"),
            ]
            assert (rc, out, err.decode().splitlines()) == (1, b"", expected_diag), err

        assertion_line = next(n for n, line_text in enumerate(body.splitlines(), 1) if "expected DIRECTORY" in line_text)
        for i, (rc, out, err) in enumerate(modes(body, saved, [root])):
            location = f"<eval>.{lang}:{assertion_line}" if i == 0 else f"{saved.resolve()}:{assertion_line + 1}"
            assert rc == 1 and out == b"" and (location + ": expected DIRECTORY FILENAME").encode() in err, err

        argv = ["--", "-e", "", "two words", "café"]
        echo = ('(let [json (require "@fino/json")] (json.encode argv))' if lang == "fino" else
                'local _, argv = ...\nreturn require("@fino/json").encode(argv)')
        for rc, out, err in modes(echo, save(scripts / f"args.{lang}", echo), argv):
            assert (rc, json.loads(out), err) == (0, argv, b"")

        status = ('(do (print "first") (ctx.io.write-error-line "warning") (ctx.set_exit_code 23) "last")'
                  if lang == "fino" else
                  'local ctx = ...\nprint("first")\nctx.io["write-error-line"]("warning")\nctx.set_exit_code(23)\nreturn "last"')
        assert modes(status, save(scripts / f"status.{lang}", status), []) == [(23, b"first\nlast\n", b"warning\n")] * 3
        print(f"{lang}: args and streams matched in all three modes; statuses 0, 1, 23; "
              f"bad file field at inline {line}:{col}, saved {line + 1}:{col}.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--fino", type=Path, default=HERE / "target/debug/fino")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fino-eval-") as temp:
        verify(args.fino.resolve(), Path(temp).resolve())
