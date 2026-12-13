#![cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

const ENTRY: &str = "line-total/main.luau";

fn run(program: &Path, dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(program)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start executable");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn assert_same(actual: &Output, expected: &Output) {
    assert_eq!(actual.status.code(), expected.status.code(), "{actual:?}");
    assert_eq!(actual.stderr, expected.stderr);
    assert_eq!(actual.stdout, expected.stdout);
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn verify_relocation(options: &[&str]) {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let runner = root.join(format!("prebuilt-fino{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_fino"), &runner).unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total");
    let script_dir = root.join("line-total");
    fs::create_dir(&script_dir).unwrap();
    for source in fs::read_dir(example).unwrap() {
        let source = source.unwrap();
        fs::copy(source.path(), script_dir.join(source.file_name())).unwrap();
    }

    let arguments: &[&[&str]] = &[&[], &["coffee"], &["--help"], &["build"], &["task"]];
    let expected: Vec<_> = arguments
        .iter()
        .map(|args| {
            let mut cli_args = vec![ENTRY];
            cli_args.extend_from_slice(args);
            let output = run(&runner, root, &cli_args, b"");
            assert_success(&output);
            output
        })
        .collect();
    assert_eq!(expected[1].stdout, b"coffee 18.00\n");

    let edit = br#"workspace.quantity = 6
rawequal(workspace, refresh(workspace))
workspace.total
rawequal(workspace, require("./rows").discount(20, workspace))
workspace.total
"#;
    let args = ["-i", ENTRY, "coffee"];
    let expected_edit = run(&runner, root, &args, edit);
    assert_success(&expected_edit);
    assert_eq!(expected_edit.stdout, b"coffee 18.00\ntrue\n27\ntrue\n24\n");
    let unfinished = b"do\n";
    let expected_error = run(&runner, root, &args, unfinished);
    assert!(!expected_error.status.success());
    assert!(String::from_utf8_lossy(&expected_error.stderr).contains("incomplete REPL"));
    let rows = script_dir.join("rows.luau");

    let app_name = format!("line-total-app{EXE_SUFFIX}");
    let mut build = vec!["build"];
    build.extend_from_slice(options);
    build.extend([ENTRY, "-o", &app_name]);
    let output = run(&runner, root, &build, b"");
    assert_success(&output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        !stdout.contains("tea 18.00"),
        "build ran the entry: {stdout}"
    );

    let built = root.join(&app_name);
    let last_good = fs::read(&built).unwrap();
    fs::write(&rows, "(").unwrap();
    let failure = run(&runner, root, &build, b"");
    assert!(!failure.status.success());
    let error = String::from_utf8(failure.stderr).unwrap();
    assert!(error.contains("rows.luau:1:"), "{error}");
    assert!(
        fs::read(&built).unwrap() == last_good,
        "failed build changed executable"
    );

    let install = tempfile::tempdir().unwrap();
    let relocated = install.path().join(&app_name);
    fs::rename(built, &relocated).unwrap();
    project.close().unwrap(); // Removes the source tree, original runner and build directory.
    #[cfg(unix)]
    {
        let terminal = Command::new("python3")
            .arg("-I")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/relocated_repl_pty.py"))
            .arg(&relocated)
            .current_dir(install.path())
            .output()
            .expect("start Python PTY harness");
        assert_success(&terminal);
    }
    let lookup = run(
        &relocated,
        install.path(),
        &["-i", "coffee"],
        b":help refresh\n:source refresh\n",
    );
    assert_success(&lookup);
    assert!(lookup.stderr.is_empty(), "{lookup:?}");
    assert_eq!(
        String::from_utf8(lookup.stdout).unwrap(),
        concat!(
            "coffee 18.00\n",
            "refresh (1 parameter)\nmain.luau:5\n",
            "main.luau:5\nlocal function refresh(row: rows.Row): rows.Row\n",
            "    return rows.discount(10, row)\nend\n",
        ),
    );
    for (args, expected) in arguments.iter().zip(expected) {
        let actual = run(&relocated, install.path(), args, b"");
        assert_same(&actual, &expected);
    }
    assert_same(
        &run(&relocated, install.path(), &["-i", "coffee"], edit),
        &expected_edit,
    );
    assert_same(
        &run(&relocated, install.path(), &["-i", "coffee"], unfinished),
        &expected_error,
    );
}

#[test]
fn build_error_names_output_when_parent_is_missing() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let project = tempfile::tempdir_in(crate_dir).unwrap();
    let entry = crate_dir.join("examples").join(ENTRY);
    let output_path = "MISSING_PARENT/app";
    let cause = project
        .path()
        .join("MISSING_PARENT")
        .canonicalize()
        .unwrap_err();
    assert_eq!(cause.kind(), std::io::ErrorKind::NotFound);

    let output = run(
        Path::new(env!("CARGO_BIN_EXE_fino")),
        project.path(),
        &["build", entry.to_str().unwrap(), "-o", output_path],
        b"",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains(output_path), "{error}");
    assert!(error.contains(&cause.to_string()), "{error}");
}

#[test]
fn relocated_source_app_matches_cli() {
    verify_relocation(&[]);
}

#[test]
fn relocated_bytecode_app_matches_cli() {
    verify_relocation(&["--bytecode"]);
}
