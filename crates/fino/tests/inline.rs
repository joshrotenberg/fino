use std::{
    fs, io,
    path::Path,
    process::{Command, Output},
};

/// Luau's native print and the piped REPL write through text-mode stdout,
/// which ends lines with CRLF on Windows (#213). Compare against LF there.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const SHEBANG: &str = "#!/usr/bin/env fino\n";
const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn cli(dir: &Path) -> Command {
    let mut command = Command::new(FINO);
    command.current_dir(dir);
    command
}

fn assert_success(output: Output, stdout: &[u8]) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), stdout);
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn inline_and_shebang_scripts_run_the_same_file_summary() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let sources = root.join("source files");
    fs::create_dir(&sources)?;
    let sample = root.join("-e café notes.txt");
    fs::write(&sample, "alpha café\r\n\ntwo\twords")?;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/file-summary");
    for file in ["main.luau", "types.luau"] {
        fs::copy(examples.join(file), sources.join(file))?;
    }
    let expected = format!("{}: 23 bytes, 3 lines, 4 words\n", sample.display());

    for (name, flags) in [
        ("summary.luau", [].as_slice()),
        ("summary.luau", &["--lang", "luau"][..]),
    ] {
        let document = fs::read_to_string(examples.join(name))?;
        let body = document.strip_prefix(SHEBANG).expect("example shebang");
        let saved = sources.join(name);
        fs::write(&saved, format!("{SHEBANG}{body}"))?;
        let command = || {
            let mut command = cli(&sources);
            command.args(flags).args(["-e", body]);
            command
        };
        assert_success(command().arg(&sample).output()?, expected.as_bytes());
        assert_success(
            cli(root).arg(&saved).arg(&sample).output()?,
            expected.as_bytes(),
        );
        assert_success(
            cli(&sources)
                .arg("check")
                .args(flags)
                .args(["-e", body])
                .output()?,
            b"",
        );
        assert_success(cli(root).arg("check").arg(&saved).output()?, b"");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};

            let bin = root.join("bin");
            if !bin.exists() {
                fs::create_dir(&bin)?;
                symlink(FINO, bin.join("fino"))?;
            }
            fs::set_permissions(&saved, fs::Permissions::from_mode(0o755))?;
            assert_success(
                Command::new(&saved)
                    .current_dir(root)
                    .env("PATH", &bin)
                    .arg(&sample)
                    .output()?,
                expected.as_bytes(),
            );
        }
    }
    Ok(())
}

#[test]
fn inline_and_saved_scripts_forward_arguments_and_print_the_first_value() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let arguments = ["--", "-e", "", "two words", "café"];
    let extension = "luau";
    let flags = ["--lang", "luau"];
    let expression =
        "local _, argv = ...\nprint('first')\nreturn require('@fino/json').encode(argv), 'ignored'";
    let path = temp.path().join(format!("args.{extension}"));
    fs::write(&path, format!("{SHEBANG}{expression}"))?;
    let expected = "first\n[\"--\",\"-e\",\"\",\"two words\",\"café\"]\n";
    assert_success(
        cli(temp.path())
            .args(flags)
            .args(["-e", expression])
            .args(arguments)
            .output()?,
        expected.as_bytes(),
    );
    assert_success(
        cli(temp.path()).arg(path).args(arguments).output()?,
        expected.as_bytes(),
    );
    assert_success(
        cli(temp.path()).args(["-e", "return 20 + 22"]).output()?,
        b"42\n",
    );
    assert_success(
        cli(temp.path())
            .args(["--lang", "luau", "-e", "return nil, 'ignored'"])
            .output()?,
        b"",
    );
    Ok(())
}

#[test]
fn saved_diagnostics_account_for_the_shebang_line() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let language = "luau";
    let flags = ["--lang", "luau"];
    let rejected =
        "--!strict\nlocal ctx = require('@fino/host').arguments(...)\nreturn ctx.fs.read(42)";
    let fails = "local ctx = ...\nerror('boom')";
    let line = 3;
    let file = temp.path().join(format!("bad.{language}"));
    fs::write(&file, format!("{SHEBANG}{rejected}"))?;
    let inline = cli(temp.path())
        .arg("check")
        .args(flags)
        .args(["-e", rejected])
        .output()?;
    let saved = cli(temp.path()).arg("check").arg(&file).output()?;
    for (output, location) in [
        (inline, format!("<eval>.{language}:{line}:")),
        (saved, format!("bad.{language}:{}:", line + 1)),
    ] {
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{error}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(error.contains(&location) && error.contains("42"), "{error}");
        assert!(
            error.contains("string") && error.contains("number"),
            "{error}"
        );
    }

    fs::write(&file, format!("{SHEBANG}{fails}"))?;
    let line = fails.lines().count();
    let inline = cli(temp.path()).args(flags).args(["-e", fails]).output()?;
    let saved = cli(temp.path()).arg(&file).output()?;
    for (output, location) in [
        (inline, format!("<eval>.{language}:{line}:")),
        (saved, format!("bad.{language}:{}:", line + 1)),
    ] {
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{error}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            error.contains(&location) && error.contains("boom"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn former_lisp_entries_are_rejected() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    for extension in ["clj", "fino"] {
        let path = temp.path().join(format!("archived.{extension}"));
        fs::write(&path, "(+ 20 22)")?;
        let output = cli(temp.path()).arg(path).output()?;
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
    }
    let output = cli(temp.path())
        .args(["--lang", "fino", "-e", "(+ 20 22)"])
        .output()?;
    assert!(!output.status.success(), "{output:?}");
    Ok(())
}
