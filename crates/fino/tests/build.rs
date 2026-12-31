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

#[path = "support/relocation.rs"]
mod relocation;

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

const ENTRY: &str = "line-total/main.luau";
const NO_SOURCE: &str = "no Luau source for 'refresh' (main.luau:5): \
    a --bytecode build leaves it out. Build without --bytecode to keep it.";

fn run(program: &Path, dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    run_with(program, dir, args, &[], stdin)
}

/// Run a built app that opens the prompt after its script.
fn run_prompt(app: &Path, dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    run_with(app, dir, args, &[("FINO_REPL", "1")], stdin)
}

fn run_with(
    program: &Path,
    dir: &Path,
    args: &[&str],
    environment: &[(&str, &str)],
    stdin: &[u8],
) -> Output {
    let mut child = Command::new(program)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "")
        .envs(environment.iter().copied())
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
    relocation::copy_runner(&runner).unwrap();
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
    assert_eq!(lf(&expected[1].stdout), b"coffee 18.00\n");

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
    let lookup = run_prompt(
        &relocated,
        install.path(),
        &["coffee"],
        b":help refresh\n:source refresh\n",
    );
    assert_success(&lookup);
    let mut found = String::from("coffee 18.00\nrefresh (1 parameter)\nmain.luau:5\n");
    let error = String::from_utf8(lookup.stderr).unwrap();
    if options.contains(&"--bytecode") {
        assert!(error.contains(NO_SOURCE), "{error}");
    } else {
        found.push_str(concat!(
            "main.luau:5\nlocal function refresh(row: rows.Row): rows.Row\n",
            "    return rows.discount(10, row)\nend\n",
        ));
        assert!(error.is_empty(), "{error}");
    }
    assert_eq!(String::from_utf8(lookup.stdout).unwrap(), found);
    for (args, expected) in arguments.iter().zip(expected) {
        let actual = run(&relocated, install.path(), args, b"");
        assert_same(&actual, &expected);
    }
    assert_same(
        &run_prompt(&relocated, install.path(), &["coffee"], edit),
        &expected_edit,
    );
    assert_same(
        &run_prompt(&relocated, install.path(), &["coffee"], unfinished),
        &expected_error,
    );
}

#[test]
fn build_error_names_output_when_parent_is_missing() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let project = tempfile::tempdir().unwrap();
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

/// A bytecode app has no text of the script, and its errors are those of a
/// source app.
#[test]
fn bytecode_apps_hold_no_source_and_still_locate_errors() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("main.luau"),
        r#"--!strict
-- fino: script
-- private note on the entry
local _ctx, argv = require("@fino/host").arguments(...)
local path = require("@fino/path")
local helper = require("./helper")

local function show(name: string): string
    return name -- private note on a function
end

if argv[1] then
    helper.fail(argv[1])
end
return {show = show, join = path.join}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("helper.luau"),
        r#"--!strict
-- private note on a module
local function fail(kind: string)
    if kind == "raise" then
        error("raised here")
    end
    local row: any = nil
    print(row.total)
end
return {fail = fail}
"#,
    )
    .unwrap();
    let runner = Path::new(env!("CARGO_BIN_EXE_fino"));
    let [source, bytecode] = [
        ("source", &["build"][..]),
        ("bytecode", &["build", "--bytecode"][..]),
    ]
    .map(|(name, command)| {
        let name = format!("{name}-app{EXE_SUFFIX}");
        let mut args = command.to_vec();
        args.extend(["main.luau", "-o", &name]);
        assert_success(&run(runner, dir, &args, b""));
        dir.join(name)
    });

    // Three comments mark the source, one of them inside a function.
    let marker = regex::bytes::Regex::new("private note on").unwrap();
    for (app, copies) in [(&source, 3), (&bytecode, 0)] {
        let bytes = fs::read(app).unwrap();
        assert_eq!(marker.find_iter(&bytes).count(), copies, "{app:?}");
    }

    for (kind, message) in [
        ("raise", "helper.luau:5: raised here"),
        ("index", "helper.luau:8: attempt to index nil with 'total'"),
    ] {
        let expected = run(&source, dir, &[kind], b"");
        assert_eq!(expected.status.code(), Some(1), "{expected:?}");
        let error = String::from_utf8_lossy(&expected.stderr);
        assert!(error.contains(message), "{error}");
        assert!(error.contains("main.luau:13"), "{error}");
        assert_same(&run(&bytecode, dir, &[kind], b""), &expected);
    }

    // Fino's own modules and functions typed at the prompt keep their source.
    let lookup = run_prompt(
        &bytecode,
        dir,
        &[],
        b":source workspace.show\n\
          :source workspace.join\n\
          function twice(n) return n * 2 end\n\
          :source twice\n",
    );
    assert_success(&lookup);
    let error = String::from_utf8(lookup.stderr).unwrap();
    assert!(
        error.contains("no Luau source for 'workspace.show' (main.luau:8): a --bytecode build"),
        "{error}"
    );
    assert_eq!(error.matches("no Luau source").count(), 1, "{error}");
    let shown = String::from_utf8(lookup.stdout).unwrap();
    assert!(shown.contains("@fino/path.luau:"), "{shown}");
    assert!(
        shown.contains("function twice(n) return n * 2 end"),
        "{shown}"
    );
}

#[cfg(unix)]
#[test]
fn relocated_bundles_resolve_external_tools_at_launch() {
    use std::os::unix::fs::PermissionsExt;

    let project = tempfile::tempdir().unwrap();
    let runner = project.path().join("prebuilt-fino");
    relocation::copy_runner(&runner).unwrap();
    fs::write(
        project.path().join("main.luau"),
        r#"--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")

local ctx, argv = host.arguments(...)
local child = process.run(ctx, {"fino-standalone-peer", argv[1]}, {timeout = 2})
assert(not child.success and child.status == 7 and child.signal == nil)
io.write(ctx, assert(child.stdout))
io.write_error(ctx, assert(child.stderr))
"#,
    )
    .unwrap();

    let check = run(&runner, project.path(), &["check", "main.luau"], b"");
    assert_success(&check);
    let install = tempfile::tempdir().unwrap();
    for (name, options) in [
        ("source-app", &[][..]),
        ("bytecode-app", &["--bytecode"][..]),
    ] {
        let mut args = vec!["build"];
        args.extend_from_slice(options);
        args.extend(["main.luau", "-o", name]);
        let build = run(&runner, project.path(), &args, b"");
        assert_success(&build);
        assert!(
            build.stdout.is_empty() && build.stderr.is_empty(),
            "{build:?}"
        );
        fs::rename(project.path().join(name), install.path().join(name)).unwrap();
    }
    project.close().unwrap();

    let bin = tempfile::tempdir().unwrap();
    let peer = bin.path().join("fino-standalone-peer");
    fs::write(
        &peer,
        r#"#!/bin/sh
printf 'peer-v1|%s|%s\n' "$#" "$1"
printf 'peer-stderr\n' >&2
exit 7
"#,
    )
    .unwrap();
    fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();

    let arg = "two words $HOME *";
    for name in ["source-app", "bytecode-app"] {
        let app = install.path().join(name);
        let available = Command::new(&app)
            .current_dir(install.path())
            .env_clear()
            .env("PATH", bin.path())
            .arg(arg)
            .output()
            .unwrap();
        assert_success(&available);
        assert_eq!(available.stdout, b"peer-v1|1|two words $HOME *\n", "{name}");
        assert_eq!(available.stderr, b"peer-stderr\n", "{name}");

        let missing = run(&app, install.path(), &[arg], b"");
        assert_eq!(missing.status.code(), Some(1), "{name}: {missing:?}");
        assert!(missing.stdout.is_empty(), "{name}: {missing:?}");
        let error = String::from_utf8_lossy(&missing.stderr);
        assert!(
            error.contains("ctx.process.run: spawn: \"fino-standalone-peer\":"),
            "{name}: {error}"
        );
    }
}

#[test]
fn relocated_bundles_preserve_bytes_from_a_static_module() {
    let project = tempfile::tempdir().unwrap();
    let runner = project.path().join(format!("prebuilt-fino{EXE_SUFFIX}"));
    relocation::copy_runner(&runner).unwrap();
    let entry = project.path().join("entry.luau");
    fs::write(
        &entry,
        r#"--!strict
-- fino: script
local ctx = require("@fino/host").arguments(...)
local io = require("@fino/io")
io.write(ctx, require("./asset"))
"#,
    )
    .unwrap();
    let asset = project.path().join("asset.luau");
    fs::write(
        &asset,
        "--!strict\nreturn require(\"@fino/base64\").decode(\"AEZpbm//gA0KAA==\")\n",
    )
    .unwrap();
    let check = run(&runner, project.path(), &["check", "entry.luau"], b"");
    assert_success(&check);
    assert!(
        check.stdout.is_empty() && check.stderr.is_empty(),
        "{check:?}"
    );
    let direct = run(&runner, project.path(), &["entry.luau"], b"");
    assert_success(&direct);
    assert!(direct.stderr.is_empty(), "{direct:?}");
    assert_eq!(direct.stdout, b"\x00Fino\xff\x80\r\n\x00");

    let recipient = tempfile::tempdir().unwrap();
    let mut apps = Vec::new();
    for (name, flags) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let name = format!("{name}-app{EXE_SUFFIX}");
        let mut args = vec!["build"];
        args.extend_from_slice(flags);
        args.extend(["entry.luau", "-o", &name]);
        let build = run(&runner, project.path(), &args, b"");
        assert_success(&build);
        assert!(
            build.stdout.is_empty() && build.stderr.is_empty(),
            "{build:?}"
        );
        let relocated = recipient.path().join(&name);
        fs::rename(project.path().join(name), &relocated).unwrap();
        apps.push(relocated);
    }

    fs::remove_file(asset).unwrap();
    let missing = format!("missing{EXE_SUFFIX}");
    let failure = run(
        &runner,
        project.path(),
        &["build", "entry.luau", "-o", &missing],
        b"",
    );
    assert_eq!(failure.status.code(), Some(1), "{failure:?}");
    let error = String::from_utf8_lossy(&failure.stderr);
    assert!(error.contains("./asset"), "{error}");
    assert!(!project.path().join(missing).exists());
    project.close().unwrap();

    for app in apps {
        let result = run(&app, recipient.path(), &[], b"");
        assert_same(&result, &direct);
    }
}
