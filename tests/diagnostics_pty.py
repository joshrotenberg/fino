"""User-facing diagnostic checks; run after cargo build."""
from terminal_pty import Shell


def check():
    shell = Shell("--color", "never", "--no-history")
    try:
        shell.expect("fnl[1]> ")
        shell.send("(+ 1 missing)\r")
        shell.expect("Compile error: unknown identifier: missing")
        shell.expect(" --> <repl:1>:1:6")
        shell.expect("1 | (+ 1 missing)")
        shell.expect("  |      ^")
        shell.expect("fnl[1]> ")
        shell.send("(fn broken [x]\r")
        shell.send("  (+ 1 x))\r")
        shell.expect("fnl[2]> ")
        shell.send("(broken nil)\r")
        shell.expect("Runtime error:")
        shell.expect(" --> <repl:2>:2")
        shell.expect("2 |   (+ 1 x))")
        shell.expect("Stack trace:")
        shell.expect("<repl:2>:2 in broken")
        shell.expect("fnl[2]> ")
        shell.send("(]\r")
        shell.expect("Parse error: mismatched closing delimiter")
        shell.expect(" --> <repl:4>:1:2")
        shell.expect("  |  ^")
        shell.expect("fnl[2]> ")
        shell.send("(+ 20 22)\r")
        shell.expect("\r\n42\r\n")
        shell.expect("fnl[3]> ")
        shell.close()
    finally:
        shell.cleanup()
    assert b"___replLocals___" not in shell.transcript
    assert b"<repl-chunk:" not in shell.transcript
    print("Diagnostic checks passed: caret, retained function source, readable stack, parse/runtime recovery")


if __name__ == "__main__":
    check()
