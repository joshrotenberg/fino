"""Real Tab/help/inspection checks for Rust userdata. Build examples first."""
from terminal_pty import ROOT, Shell


def check():
    shell = Shell(executable=ROOT / "target/debug/examples/objects")
    try:
        shell.expect("fnl[1]> ")
        shell.send("counter\r")
        shell.expect("#<Counter value=0>")
        shell.expect("fnl[2]> ")
        shell.send("(counter:inc\t 7)\r")
        shell.expect("\r\n7\r\n")
        shell.expect("fnl[3]> ")
        shell.send("counter.val\t\r")
        shell.expect("\r\n7\r\n")
        shell.expect("fnl[4]> ")
        shell.send("(local café counter)\r")
        shell.expect("fnl[5]> ")
        shell.send("(h café :increment)\r")
        shell.expect("(Counter:increment amount)")
        shell.expect("Add amount and return the new value.")
        shell.expect("fnl[6]> ")
        shell.send("(café:res\t)\r")
        shell.expect("\r\n0\r\n")
        shell.expect("fnl[7]> ")
        shell.send("(i café)\r")
        shell.expect("Counter\r\n{:value 0}")
        shell.expect("fnl[8]> ")
        shell.close()
    finally:
        shell.cleanup()
    print("Object checks passed: method/field Tab, Unicode alias, member help, live inspection")


if __name__ == "__main__":
    check()
