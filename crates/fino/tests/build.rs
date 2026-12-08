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

const ENTRY: &str = "line-total/main.clj";
const MACRO_CALL: &str = "Fino test: expanded thread-last";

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

    let edit = br#"(set! workspace.quantity 6)
(rawequal workspace (refresh workspace))
workspace.total
(rawequal workspace ((:discount (require "./rows")) 20 workspace))
workspace.total
"#;
    let args = ["-i", ENTRY, "coffee"];
    let expected_edit = run(&runner, root, &args, edit);
    assert_success(&expected_edit);
    assert_eq!(
        expected_edit.stdout,
        b"coffee 18.00\nnil\ntrue\n27\ntrue\n24\n"
    );
    let unfinished = b"(let [\n";
    let expected_error = run(&runner, root, &args, unfinished);
    assert!(!expected_error.status.success());
    assert!(String::from_utf8_lossy(&expected_error.stderr).contains("incomplete REPL form"));

    // Instrument the actual transformer call, not macro module initialization.
    let flow = script_dir.join("flow.clj");
    let source = fs::read_to_string(&flow).unwrap();
    let insertion = "  (let [append-stage";
    assert!(source.contains(insertion));
    fs::write(
        &flow,
        source.replacen(
            insertion,
            &format!("  (print \"{MACRO_CALL}\")\n{insertion}"),
            1,
        ),
    )
    .unwrap();

    let app_name = format!("line-total-app{EXE_SUFFIX}");
    let mut build = vec!["build"];
    build.extend_from_slice(options);
    build.extend([ENTRY, "-o", &app_name]);
    let output = run(&runner, root, &build, b"");
    assert_success(&output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.lines().filter(|line| *line == MACRO_CALL).count(),
        1,
        "{stdout}"
    );
    assert!(
        !stdout.contains("tea 18.00"),
        "build ran the entry: {stdout}"
    );

    let built = root.join(&app_name);
    let last_good = fs::read(&built).unwrap();
    fs::write(&flow, "(").unwrap();
    let failure = run(&runner, root, &build, b"");
    assert!(!failure.status.success());
    let error = String::from_utf8(failure.stderr).unwrap();
    assert!(error.contains("flow.clj:1:1:"), "{error}");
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
        b"(h refresh)\n(s refresh)\n",
    );
    assert_success(&lookup);
    assert!(lookup.stderr.is_empty(), "{lookup:?}");
    assert_eq!(
        String::from_utf8(lookup.stdout).unwrap(),
        concat!(
            "coffee 18.00\n",
            "refresh [^rows.Row row]\nmain.clj:5:15\n",
            "main.clj:5:15\n(fn [^rows.Row row]\n",
            "                (->> row (rows.discount 10)))\n",
        ),
    );
    for (args, expected) in arguments.iter().zip(expected) {
        let actual = run(&relocated, install.path(), args, b"");
        // Byte-identical output includes zero transformer invocations at launch.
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
    let unavailable = run(
        &relocated,
        install.path(),
        &["-i", "coffee"],
        b"(reload refresh)\n(rawequal workspace (refresh workspace))\n",
    );
    assert_success(&unavailable);
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("source-backed"));
    assert_eq!(unavailable.stdout, b"coffee 18.00\ntrue\n");
}

#[test]
fn relocated_expanded_source_app_matches_cli() {
    verify_relocation(&[]);
}

#[test]
fn relocated_bytecode_app_matches_cli() {
    verify_relocation(&["--bytecode"]);
}
