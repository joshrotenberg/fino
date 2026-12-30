use std::{fs, path::Path, process::Command};

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const CHECK_USAGE: &str =
    "Usage: fino check [--json] FILE\n       fino check [--json] [--lang luau] -e SOURCE\n";
const REPL_USAGE: &str = "Usage: fino repl --stdio [--jsonrpc]\n";
const DEBUG_USAGE: &str = "Usage: fino debug --stdio\n";

fn assert_cli(root: &Path, argv: &[&str], status: i32, stdout: &str, stderr: &str) {
    assert_output(root, argv, status, stdout, stderr, false);
}

/// For stdout that a script wrote with `print` in a file run. Everything else
/// the CLI writes, such as usage text, diagnostics and JSON, is compared exactly.
fn assert_printed(root: &Path, argv: &[&str], status: i32, stdout: &str, stderr: &str) {
    assert_output(root, argv, status, stdout, stderr, true);
}

fn assert_output(
    root: &Path,
    argv: &[&str],
    status: i32,
    stdout: &str,
    stderr: &str,
    printed: bool,
) {
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(argv)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(status), "{argv:?}: {output:?}");
    let actual = if printed {
        lf(&output.stdout)
    } else {
        output.stdout
    };
    assert_eq!(String::from_utf8(actual).unwrap(), stdout, "{argv:?}");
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
    for (command, usage) in [
        ("check", CHECK_USAGE),
        ("repl", REPL_USAGE),
        ("debug", DEBUG_USAGE),
    ] {
        for flag in ["--help", "-h"] {
            assert_cli(root, &[command, flag], 0, usage, "");
        }
        assert_cli(root, &[command], 1, "", usage);
    }
    for flag in ["--help", "-h"] {
        assert_cli(root, &["check", "--json", flag], 0, CHECK_USAGE, "");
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
    assert_cli(
        root,
        &["check", "--json", "-e", "--help"],
        0,
        "{\"ok\":true,\"diagnostics\":[]}\n",
        "",
    );
    for args in [
        &["repl", "--jsonrpc"][..],
        &["repl", "--stdio", "extra"],
        &["repl", "ordinary"],
    ] {
        assert_cli(root, args, 1, "", REPL_USAGE);
    }
    assert_cli(root, &["debug", "--stdio", "extra"], 1, "", DEBUG_USAGE);
    // A regular extensionless file cannot be loaded as a Fino source entry.
    fs::write(root.join("repl"), "return {}").unwrap();
    assert_cli(root, &["repl"], 1, "", REPL_USAGE);
}

#[test]
fn help_prints_top_level_usage_and_leaves_a_path_to_a_local_entry() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let usage = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .arg("--help")
        .output()
        .unwrap();
    let usage = String::from_utf8(usage.stdout).unwrap();
    assert!(usage.starts_with("Usage: fino "));
    assert_cli(root, &["help"], 0, &usage, "");
    #[cfg(feature = "mcp")]
    assert_cli(root, &["--mcp", "help"], 0, &usage, "");

    fs::write(
        root.join("entry.luau"),
        "return {main = function(_ctx: any, _args: {string}) print('local entry') end}",
    )
    .unwrap();
    assert_printed(root, &["entry.luau"], 0, "local entry\n", "");
    // The word itself is reserved even when a local entry has that name.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("entry.luau", root.join("help")).unwrap();
        assert_cli(root, &["help"], 0, &usage, "");
        assert_printed(root, &["./help"], 0, "local entry\n", "");
    }
}

#[test]
fn unclaimed_leading_options_report_the_option_in_the_source_slot() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    for (argv, diagnostic) in [
        (&["-V", "extra"][..], "unknown option: -V\n"),
        (&["--missing"], "unknown option: --missing\n"),
        (&["-i", "--missing"], "unknown option: --missing\n"),
        (&["-i", "--mcp"], "unknown option: --mcp\n"),
        (&["--bad\nname"], "unknown option: --bad\\nname\n"),
    ] {
        assert_cli(root, argv, 1, "", diagnostic);
    }
    #[cfg(feature = "mcp")]
    for args in [&["--mcp", "--missing"][..], &["--mcp", "-i", "--missing"]] {
        assert_cli(root, args, 1, "", "unknown option: --missing\n");
    }
}

#[test]
fn dash_named_sources_receive_their_literal_arguments() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("-entry.luau"),
        "-- fino: script\nlocal _, argv = ...\nprint(table.concat(argv, '|'))",
    )
    .unwrap();
    for args in [
        &["-entry.luau", "--missing", "-V"][..],
        &["./-entry.luau", "--missing", "-V"],
    ] {
        assert_printed(root, args, 0, "--missing|-V\n", "");
    }
    let interactive = ["-i", "-entry.luau", "--missing", "-V"];
    assert_cli(root, &interactive, 0, "--missing|-V\n", "");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("-entry.luau", root.join("-V")).unwrap();
        assert_cli(root, &["-V", "extra"], 0, "extra\n", "");
        assert_cli(
            root,
            &["-V"],
            0,
            concat!("fino ", env!("CARGO_PKG_VERSION"), "\n"),
            "",
        );
    }
}

#[test]
fn task_help_and_missing_operands_preserve_literal_task_names_and_arguments() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let usage = "Usage: fino [-i] task FILE NAME [ARG ...]\n";
    fs::write(
        root.join("entry.luau"),
        r#"return { tasks = { ["--help"] = function(_, argv) print(table.concat(argv, "|")) end } }"#,
    )
    .unwrap();

    for (command, printed) in [(&["task"][..], true), (&["-i", "task"], false)] {
        for flag in ["--help", "-h"] {
            assert_cli(root, &[command, &[flag]].concat(), 0, usage, "");
        }
        assert_cli(root, command, 1, "", usage);
        assert_cli(root, &[command, &["entry.luau"]].concat(), 1, "", usage);
        let operands = ["entry.luau", "--help", "-h", "--", "two words", ""];
        assert_output(
            root,
            &[command, &operands].concat(),
            0,
            "-h|--|two words|\n",
            "",
            printed,
        );
    }
}

#[cfg(unix)]
#[test]
fn local_repl_and_debug_aliases_preserve_script_arguments_and_explicit_help() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::write(
        root.join("entry.luau"),
        "-- fino: script\nlocal _, argv = ...\nprint('file:' .. table.concat(argv, '|'))",
    )
    .unwrap();
    for (command, usage) in [("repl", REPL_USAGE), ("debug", DEBUG_USAGE)] {
        symlink("entry.luau", root.join(command)).unwrap();
        assert_cli(root, &[command], 0, "file:\n", "");
        assert_cli(
            root,
            &[command, "hello", "--help", "--"],
            0,
            "file:hello|--help|--\n",
            "",
        );
        assert_cli(
            root,
            &[&format!("./{command}"), "--help"],
            0,
            "file:--help\n",
            "",
        );
        assert_cli(root, &[command, "--help"], 0, usage, "");
        assert_cli(root, &[command, "--stdio"], 0, "", "");
    }
    assert_cli(root, &["repl", "--stdio", "--jsonrpc"], 0, "", "");
}

#[cfg(unix)]
#[test]
fn local_repl_alias_can_stream_its_source_from_a_named_pipe() -> std::io::Result<()> {
    use rustix::{
        fs::{Mode, OFlags, open},
        io::Errno,
    };
    use std::{
        io::{self, Write},
        os::unix::fs::symlink,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };

    let root = tempfile::tempdir()?;
    let fifo = root.path().join("entry.luau");
    assert!(Command::new("mkfifo").arg(&fifo).status()?.success());
    symlink("entry.luau", root.path().join("repl"))?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["repl", "stream", "--help"])
        .current_dir(root.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let run = (|| -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut sent = false;
        while child.try_wait()?.is_none() {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "streamed repl entry did not exit",
                ));
            }
            if !sent {
                match open(
                    &fifo,
                    OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
                    Mode::empty(),
                ) {
                    Ok(fd) => {
                        fs::File::from(fd).write_all(
                            b"-- fino: script\nlocal _, argv = ...\nprint(table.concat(argv, '|'))",
                        )?;
                        sent = true;
                    }
                    Err(Errno::NXIO) => {} // The reader has not opened the pipe yet.
                    Err(error) => return Err(error.into()),
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    })();
    if run.is_err() {
        let _ = child.kill();
    }
    let output = child.wait_with_output()?;
    run?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"stream|--help\n");
    assert!(output.stderr.is_empty());
    Ok(())
}
