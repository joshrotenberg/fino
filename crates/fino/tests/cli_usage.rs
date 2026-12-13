use std::{fs, path::Path, process::Command};

const CHECK_USAGE: &str =
    "Usage: fino check [--json] FILE\n       fino check [--json] [--lang luau] -e SOURCE\n";
const REPL_USAGE: &str = "Usage: fino repl --stdio [--jsonrpc]\n";

fn assert_cli(root: &Path, argv: &[&str], status: i32, stdout: &str, stderr: &str) {
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(argv)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(status), "{argv:?}: {output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        stdout,
        "{argv:?}"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        stderr,
        "{argv:?}"
    );
}

#[test]
fn help_and_usage_errors_select_the_command_and_stream() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    for (command, usage) in [("check", CHECK_USAGE), ("repl", REPL_USAGE)] {
        for flag in ["--help", "-h"] {
            assert_cli(root, &[command, flag], 0, usage, "");
        }
        assert_cli(root, &[command], 1, "", usage);
    }
    for args in [
        &["check", "--json"][..],
        &["check", "a.luau", "b.luau"],
        &["check", "-e"],
        &["check", "--json", "--lang", "luau"],
        &["check", "-e", "return 1", "--help"],
    ] {
        assert_cli(root, args, 1, "", CHECK_USAGE);
    }
    assert_cli(root, &["check", "-e", "--help"], 0, "", "");
    for args in [
        &["repl", "--jsonrpc"][..],
        &["repl", "--stdio", "extra"],
        &["repl", "ordinary"],
    ] {
        assert_cli(root, args, 1, "", REPL_USAGE);
    }
    // A regular extensionless file cannot be loaded as a Fino source entry.
    fs::write(root.join("repl"), "return {}").unwrap();
    assert_cli(root, &["repl"], 1, "", REPL_USAGE);
}

#[cfg(unix)]
#[test]
fn local_repl_alias_preserves_script_arguments_and_explicit_help() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("entry.luau"),
        "-- fino: script\nlocal _, argv = ...\nprint('file:' .. table.concat(argv, '|'))",
    )
    .unwrap();
    symlink("entry.luau", root.join("repl")).unwrap();
    assert_cli(root, &["repl"], 0, "file:\n", "");
    assert_cli(
        root,
        &["repl", "hello", "--help", "--"],
        0,
        "file:hello|--help|--\n",
        "",
    );
    assert_cli(root, &["./repl", "--help"], 0, "file:--help\n", "");
    assert_cli(root, &["repl", "--help"], 0, REPL_USAGE, "");
    assert_cli(root, &["repl", "--stdio"], 0, "", "");
    assert_cli(root, &["repl", "--stdio", "--jsonrpc"], 0, "", "");
}

#[cfg(unix)]
#[test]
fn local_repl_alias_can_stream_its_source_from_a_named_pipe() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    assert!(
        Command::new("mkfifo")
            .arg(root.join("entry.luau"))
            .status()
            .unwrap()
            .success()
    );
    symlink("entry.luau", root.join("repl")).unwrap();
    fs::write(
        root.join("source"),
        "-- fino: script\nlocal _, argv = ...\nprint(table.concat(argv, '|'))",
    )
    .unwrap();
    let mut writer = Command::new("sh")
        .args(["-c", "exec cat source > entry.luau"])
        .current_dir(root)
        .spawn()
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["repl", "stream", "--help"])
        .current_dir(root)
        .output();
    // A failed dispatch can leave the writer waiting for a reader.
    let _ = writer.kill();
    writer.wait().unwrap();
    let output = output.unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"stream|--help\n");
    assert!(output.stderr.is_empty());
}
