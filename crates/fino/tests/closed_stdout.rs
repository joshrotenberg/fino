//! What `fino` does when nothing reads its stdout any more, as in
//! `fino FILE | head`. The reader is gone before the command starts, so the
//! first write already fails.
use std::{
    env, fs, io,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use fino::mlua::{Function, Lua};

const FINO: &str = env!("CARGO_BIN_EXE_fino");
const HEADER: &str = r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
"#;

fn run(program: &Path, dir: &Path, args: &[&str]) -> Output {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    Command::new(program)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
        .wait_with_output()
        .unwrap()
}

fn script(dir: &Path, body: &str) -> Output {
    fs::write(dir.join("main.luau"), format!("{HEADER}{body}")).unwrap();
    run(Path::new(FINO), dir, &["main.luau"])
}

#[track_caller]
fn assert_quiet(output: &Output) {
    assert_eq!(output.status.code(), Some(141), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn an_uncaught_write_ends_the_script_quietly() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    for body in [
        r#"io.write(ctx, "x")"#,
        r#"io.write_line(ctx, "x")"#,
        // The same value raised again is still the same error.
        r#"local _, err = pcall(io.write, ctx, "x") error(err, 0)"#,
        r#"coroutine.wrap(function() io.write(ctx, "x") end)()"#,
        r#"task.scope(ctx, function(scope)
            scope.spawn(function() scope.wait(0.01) io.write(ctx, "x") end)
            scope.wait(60)
        end)"#,
    ] {
        assert_quiet(&script(dir, body));
        assert_quiet(&run(Path::new(FINO), dir, &["-i", "main.luau"]));
    }
}

#[test]
fn inline_source_and_command_scripts_end_quietly() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    for source in ["print('x')", "return 1"] {
        assert_quiet(&run(Path::new(FINO), dir, &["-e", source]));
        let name = "command.luau";
        fs::write(dir.join(name), format!("#!/usr/bin/env fino\n{source}")).unwrap();
        assert_quiet(&run(Path::new(FINO), dir, &[name]));
    }
}

#[test]
fn scopes_release_what_they_own_before_the_quiet_end() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("parent")).unwrap();
    let output = script(
        dir,
        r#"task.scope(ctx, function(scope)
            fs.write(ctx, "made", fs.temp_dir(ctx, scope, "parent"))
            io.write(ctx, "x")
        end)"#,
    );
    assert_quiet(&output);
    let made = fs::read_to_string(dir.join("made")).unwrap();
    assert!(!Path::new(&made).exists(), "{made}");
    assert_eq!(fs::read_dir(dir.join("parent")).unwrap().count(), 0);
}

/// The end of a scope cannot remove a temporary directory that has become a file.
#[cfg(unix)]
#[test]
fn a_failed_cleanup_is_still_reported() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("parent")).unwrap();
    let body = |write: &str| {
        format!(
            r#"task.scope(ctx, function(scope)
                local path = fs.temp_dir(ctx, scope, "parent")
                fs.rmdir(ctx, path)
                fs.write(ctx, path, "")
                {write}
            end)"#
        )
    };
    let assert_reported = |output: &Output, context: &str| {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        for text in [
            context,
            "task scope cleanup failed (fs.temp_dir cleanup: ",
            ") after this error",
            // The text of the first error, which the system gives.
            &io::Error::from_raw_os_error(libc::EPIPE).to_string(),
        ] {
            assert!(error.contains(text), "{text:?} is not in {error}");
        }
    };

    let write = body(r#"io.write(ctx, "x")"#);
    assert_reported(&script(dir, &write), "stdout: ");
    // An outer scope that ends well does not hide it.
    let nested = format!("task.scope(ctx, function() {write} end)");
    assert_reported(&script(dir, &nested), "stdout: ");
    // `print` raises an I/O error with `-e`.
    let source = format!("{HEADER}{}", body(r#"print("x")"#));
    assert_reported(&run(Path::new(FINO), dir, &["-e", &source]), "");
    // The name of a project task alone is not a second failure.
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n[tasks.broken]\nfile = 'main.luau'\n[tasks.plain]\nfile = 'plain.luau'\n",
    )
    .unwrap();
    let plain = format!(r#"{HEADER}io.write(ctx, "x")"#);
    fs::write(dir.join("plain.luau"), plain).unwrap();
    let task = |name| run(Path::new(FINO), dir, &["tasks", "run", name]);
    assert_reported(&task("broken"), "project task \"broken\"");
    assert_quiet(&task("plain"));
}

#[test]
fn a_caught_write_and_a_print_let_the_script_go_on() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let output = script(
        dir,
        r#"print("x")
        local ok, err = pcall(io.write_line, ctx, "x")
        fs.write(ctx, "after", `{ok} {err}`)"#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let after = fs::read_to_string(dir.join("after")).unwrap();
    // The rest is the system's text.
    assert!(after.starts_with("false stdout: "), "{after}");
    assert!(!after.contains('\n'), "{after}");
}

#[test]
fn other_errors_still_fail_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let output = script(
        dir,
        r#"local _, err = pcall(io.write, ctx, "x") error(`report: {err}`, 0)"#,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("report: stdout: "), "{error}");

    let output = script(
        dir,
        r#"pcall(io.write, ctx, "x") process.exit(ctx, 3, "chosen")"#,
    );
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(output.stderr, b"chosen\n");
}

/// A closed pipe of a child is an ordinary error, also when stdout is closed.
#[cfg(unix)]
#[test]
fn a_closed_pipe_of_a_child_is_an_ordinary_error() {
    let dir = tempfile::tempdir().unwrap();
    let output = script(
        dir.path(),
        r#"task.scope(ctx, function(scope)
            local child = process.spawn(ctx, scope, {"sh", "-c", "exec <&-; echo closed; sleep 60"})
            child.read_stdout()
            child.write(string.rep("x", 1000000))
        end)"#,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("Broken pipe"), "{error}");
}

#[test]
fn project_tasks_end_quietly_and_stop_the_plan() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n[tasks.write]\nfile = 'write.luau'\n\
         [tasks.later]\nfile = 'later.luau'\ndepends = ['write']\n",
    )
    .unwrap();
    fs::write(
        dir.join("write.luau"),
        format!("{HEADER}io.write(ctx, 'x')"),
    )
    .unwrap();
    fs::write(
        dir.join("later.luau"),
        format!("{HEADER}fs.write(ctx, 'later', '')"),
    )
    .unwrap();
    assert_quiet(&run(Path::new(FINO), dir, &["tasks", "run", "later"]));
    assert!(!dir.join("later").exists());
    // A watcher whose output nobody reads ends too.
    assert_quiet(&run(Path::new(FINO), dir, &["tasks", "watch", "write"]));
}

#[test]
fn finos_own_commands_end_quietly() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("fino.toml"),
        "version = 1\n[tasks.a]\nfile = 'a.luau'",
    )
    .unwrap();
    fs::write(
        dir.join("a.test.luau"),
        "return {passes = function() end, prints = function() print('x') end}",
    )
    .unwrap();
    for args in [
        &["--help"][..],
        &["--version"],
        &["doc"],
        &["doc", "fs"],
        &["doc", "--json"],
        &["tasks"],
        &["check", "--json", "a.test.luau"],
        &["check", "--help"],
        &["test"],
        &["test", "--json"],
    ] {
        let output = run(Path::new(FINO), dir, args);
        assert_eq!(output.status.code(), Some(141), "{args:?}: {output:?}");
        // `test --json` sends the output of the cases to stderr.
        let expected: &[u8] = if args == ["test", "--json"] {
            b"x\n"
        } else {
            b""
        };
        assert_eq!(output.stderr, expected, "{args:?}: {output:?}");
    }
    // The status of a failure that writes nothing to stdout does not change.
    let failed = run(Path::new(FINO), dir, &["check", "missing.luau"]);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(!failed.stderr.is_empty(), "{failed:?}");
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn an_executable_ends_quietly() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("main.luau"), format!("{HEADER}io.write(ctx, 'x')")).unwrap();
    for flags in [&[][..], &["--bytecode"]] {
        let app = dir.join(format!("app{}", env::consts::EXE_SUFFIX));
        let output = app.to_str().unwrap();
        let args = [&["build"][..], flags, &["main.luau", "-o", output]].concat();
        let built = run(Path::new(FINO), dir, &args);
        assert!(built.status.success(), "{built:?}");
        assert_quiet(&run(&app, dir, &[]));
        fs::remove_file(app).unwrap();
    }
}

/// Wait for a file that the other process of a test writes.
fn wait_for(path: &Path) {
    let start = Instant::now();
    while !path.exists() {
        assert!(start.elapsed() < Duration::from_secs(60), "{path:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The part of the test below that runs in a process of its own.
#[test]
fn embedded_host_child() {
    if env::var_os("FINO_TEST_EMBEDDED_HOST").is_none() {
        return;
    }
    // The harness has printed its first lines, so nothing needs the reader.
    fs::write("ready", "").unwrap();
    wait_for(Path::new("closed"));
    let lua = Lua::new();
    let write: Function = fino::standard_io(&lua).unwrap().get("write").unwrap();
    let error = write.call::<()>("x").unwrap_err();
    fs::write("error", error.to_string()).unwrap();
}

#[test]
fn an_embedding_host_keeps_its_error() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "embedded_host_child", "--nocapture"])
        .env("FINO_TEST_EMBEDDED_HOST", "1")
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for(&dir.join("ready"));
    drop(child.stdout.take());
    fs::write(dir.join("closed"), "").unwrap();
    // The harness cannot print its result, so the status says nothing.
    child.wait().unwrap();
    let error = fs::read_to_string(dir.join("error")).unwrap();
    assert!(error.starts_with("runtime error: stdout: "), "{error}");
}
