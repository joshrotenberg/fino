#![cfg(unix)]

use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use fino::{InterruptHandle, ProcessError, standard_context};
use mlua::{Function, Lua, Table, Value};
use rustix::process::{Pid, Signal, kill_process, test_kill_process};

#[test]
fn child_exit_is_data_and_spawn_failure_is_a_typed_error() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let entry = temp.path().join("process.luau");
    fs::write(&entry, "return require('@fino/process')")?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let run: Function = fino::load_module(&lua, &entry)?.raw_get("run")?;
    let opts = lua.create_table_from([("cwd", temp.path().to_str().unwrap())])?;

    let args = lua.create_sequence_from(["/bin/sh", "-c", "printf failed >&2; exit 7"])?;
    let result: Table = run.call((&ctx, args))?;
    assert_eq!(result.get::<i32>("status")?, 7);
    assert!(!result.get::<bool>("success")?);
    assert_eq!(result.get::<String>("stderr")?, "failed");

    let missing = lua.create_sequence_from(["./missing"])?;
    let error = run.call::<Table>((ctx, missing, opts)).unwrap_err();
    let failure = error.downcast_ref::<ProcessError>().expect("spawn error");
    assert_eq!(failure.kind, "spawn");
    assert!(failure.partial_output().is_none());
    Ok(())
}

#[test]
fn timeout_preserves_partial_capture_and_the_provider_can_run_again() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let run: Function = ctx.raw_get::<Table>("process")?.raw_get("run")?;
    let options = lua.create_table_from([("timeout-ms", 700)])?;
    let args = lua.create_sequence_from([
        "/bin/sh",
        "-c",
        "printf before-timeout; printf before-error >&2; exec sleep 5",
    ])?;
    let error = run.call::<Table>((args, &options)).unwrap_err();
    let failure = error.downcast_ref::<ProcessError>().expect("process error");
    assert_eq!(failure.kind, "timeout");
    assert_eq!(
        failure.partial_output(),
        Some((b"before-timeout".as_slice(), b"before-error".as_slice()))
    );

    options.raw_set("timeout-ms", 3000)?;
    let args = lua.create_sequence_from(["/bin/sh", "-c", "printf recovered; exit 7"])?;
    let result: Table = run.call((args, &options))?;
    assert_eq!(result.raw_get::<i32>("status")?, 7);
    assert_eq!(result.raw_get::<String>("stdout")?, "recovered");
    Ok(())
}

#[test]
fn malformed_timeout_is_rejected_before_spawn() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let run: Function = ctx.raw_get::<Table>("process")?.raw_get("run")?;
    let options = lua.create_table_from([("cwd", temp.path().to_str().unwrap())])?;
    let args = lua.create_sequence_from(["/bin/sh", "-c", "printf started > marker"])?;
    for invalid in [
        Value::Integer(0),
        Value::Integer(-1),
        Value::Number(1.5),
        Value::Number(f64::INFINITY),
        Value::String(lua.create_string("50")?),
    ] {
        options.raw_set("timeout-ms", invalid)?;
        let error = run.call::<Table>((&args, &options)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("timeout-ms must be a positive integer")
        );
        assert!(!temp.path().join("marker").exists());
    }
    Ok(())
}

fn wait_for<T>(mut poll: impl FnMut() -> io::Result<Option<T>>) -> io::Result<T> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = poll()? {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_child(path: &Path) -> io::Result<Pid> {
    wait_for(|| match fs::read_to_string(path) {
        Ok(s) => Ok(s.trim().parse().ok().and_then(Pid::from_raw)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    })
}

fn watch_project(mode: &str) -> io::Result<tempfile::TempDir> {
    let project = tempfile::tempdir()?;
    let root = project.path();
    fs::create_dir_all(root.join("src/deep"))?;
    fs::write(root.join("src/deep/message.txt"), format!("{mode}\n"))?;
    fs::write(root.join(format!("{mode}.hold")), "")?;
    fs::write(
        root.join("child.sh"),
        r#"IFS= read -r mode < "$1" || exit 6
printf '%s\n' "$$" > "$mode.pid"
printf 'child %s started\n' "$mode"
printf '%s\000\377' "$mode" >&2
while test -f "$mode.hold"; do sleep 0.02; done
printf 'child %s finished\n' "$mode"
"#,
    )?;
    Ok(project)
}

fn watch_rebuild(root: &Path, timeout: &str, limit: &str) -> io::Result<Child> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/watch-rebuild.luau");
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(script)
        .current_dir(root)
        .args([
            "src",
            timeout,
            limit,
            "/bin/sh",
            "child.sh",
            "src/deep/message.txt",
        ])
        .stdout(fs::File::create(root.join("stdout"))?)
        .stderr(fs::File::create(root.join("stderr"))?)
        .spawn()
}

fn wait_for_output(path: &Path, expected: &[u8]) -> io::Result<()> {
    wait_for(|| {
        Ok(fs::read(path)?
            .windows(expected.len())
            .any(|part| part == expected)
            .then_some(()))
    })
}

fn stop_watch(cli: &mut Child) -> io::Result<()> {
    if cli.try_wait()?.is_none() {
        let _ = kill_process(Pid::from_child(cli), Signal::INT);
        if wait_for(|| cli.try_wait()).is_err() {
            let _ = cli.kill();
        }
    }
    cli.wait()?;
    Ok(())
}

#[test]
fn interrupting_a_test_reaps_its_child_and_emits_no_partial_report() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(
        root.join("cancel.test.luau"),
        r#"
local process = require("@fino/process")
return {
    wait_for_child = function(ctx)
        process.run(ctx, {"/bin/sh", "-c", "echo $$ > child.pid; exec sleep 8"})
    end,
}
"#,
    )?;
    let mut cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(["test", "--json"])
        .stdout(fs::File::create(root.join("stdout"))?)
        .stderr(Stdio::null())
        .spawn()?;
    let observed: io::Result<_> = (|| {
        let pid = wait_for_child(&root.join("child.pid"))?;
        test_kill_process(pid)?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        Ok((wait_for(|| cli.try_wait())?, test_kill_process(pid)))
    })();
    stop_watch(&mut cli)?;
    let (status, child_status) = observed?;
    assert_eq!(status.code(), Some(130));
    assert_eq!(child_status, Err(rustix::io::Errno::SRCH));
    assert!(fs::read(root.join("stdout"))?.is_empty());
    Ok(())
}

fn watch_manifest_task(root: &Path, dir: &Path, args: &[&str]) -> io::Result<Child> {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(["tasks", "watch", "report"])
        .args(args)
        .stdout(fs::File::create(root.join("stdout"))?)
        .stderr(fs::File::create(root.join("stderr"))?)
        .spawn()
}

#[test]
fn manifest_watch_reloads_edited_modules_and_recovers_from_invalid_manifest() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let src = root.join("src");
    fs::create_dir(&src)?;
    let manifest = root.join("fino.toml");
    fs::write(
        &manifest,
        "version = 1\n[tasks.dependency]\nfile = 'dependency.clj'\n\
         [tasks.report]\nfile = 'report.luau'\ndepends = ['dependency']\n",
    )?;
    fs::write(
        root.join("dependency.clj"),
        r#"(let [io (require "@fino/io")]
            {:main (fn [ctx argv]
                     (assert (= (len argv) 0))
                     (io.write-line ctx "dependency"))})"#,
    )?;
    fs::write(
        root.join("report.luau"),
        r#"
-- fino: script
local ctx, argv = ...
local process = require("@fino/process")
local writeLine = require("@fino/io")["write-line"]
local label = require("./src/label").value
writeLine(ctx, label .. ":" .. table.concat(argv, "|"))
ctx.fs.write("artifact.txt", label)
if label == "first" then
    assert(process.run(ctx, {
        "/bin/sh", "-c", "while test -f hold; do sleep 0.02; done",
    }, {["timeout-ms"] = 8000}).success)
end
writeLine(ctx, "finished:" .. label)
"#,
    )?;
    let source = src.join("label.luau");
    fs::write(&source, "return {value = 'first'}")?;
    fs::write(root.join("hold"), "")?;
    let mut cli = watch_manifest_task(root, &src, &["--help", "two words"])?;
    let output = root.join("stdout");
    let errors = root.join("stderr");
    let observed: io::Result<_> = (|| {
        wait_for_output(&output, b"first:--help|two words\n")?;
        fs::write(&source, "error('temporary broken module')")?;
        let saved = src.join("label.tmp");
        fs::write(&saved, "return {value = 'edited'}")?;
        fs::rename(saved, &source)?;
        fs::remove_file(root.join("hold"))?;
        wait_for_output(&output, b"finished:edited\n")?;

        fs::write(&manifest, "version = [")?;
        wait_for_output(&errors, b"TOML parse error")?;
        fs::write(
            root.join("replacement.luau"),
            "-- fino: script\nlocal ctx = ...\nrequire('@fino/io')['write-line'](ctx, 'replacement')",
        )?;
        fs::write(
            &manifest,
            "version = 1\n[tasks.report]\nfile = 'replacement.luau'\n",
        )?;
        wait_for_output(&output, b"replacement\n")?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        wait_for(|| cli.try_wait())
    })();
    stop_watch(&mut cli)?;
    let output_text = fs::read_to_string(output)?;
    let error_text = fs::read_to_string(errors)?;
    let status = observed.unwrap_or_else(|error| {
        panic!("watch did not finish: {error}\nstdout:\n{output_text}\nstderr:\n{error_text}")
    });
    assert_eq!(status.code(), Some(130));
    let (edited_runs, remaining) = output_text
        .strip_prefix("dependency\nfirst:--help|two words\nfinished:first\n")
        .and_then(|rest| rest.split_once("replacement\n"))
        .unwrap_or_else(|| panic!("unexpected task order:\n{output_text}"));
    assert!(remaining.lines().all(|line| line == "replacement"));
    assert!(!edited_runs.is_empty(), "{output_text}");
    let lines: Vec<_> = edited_runs.lines().collect();
    for run in lines.chunks(3) {
        assert_eq!(
            run,
            ["dependency", "edited:--help|two words", "finished:edited"]
        );
    }
    assert!(!error_text.contains("temporary broken module"));
    assert_eq!(fs::read(root.join("artifact.txt"))?, b"edited");
    Ok(())
}

#[test]
fn manifest_watch_interrupt_reaps_the_running_task_child() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(
        root.join("fino.toml"),
        "version = 1\n[tasks.report]\nfile = 'report.luau'\n",
    )?;
    fs::write(
        root.join("report.luau"),
        r#"
-- fino: script
local ctx = ...
local process = require("@fino/process")
process.run(ctx, {
    "/bin/sh", "-c", "echo $$ > child.pid; exec sleep 8",
})
print("continued after interrupt")
"#,
    )?;
    let mut cli = watch_manifest_task(root, root, &[])?;
    let observed: io::Result<_> = (|| {
        let pid = wait_for_child(&root.join("child.pid"))?;
        test_kill_process(pid)?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        Ok((wait_for(|| cli.try_wait())?, test_kill_process(pid)))
    })();
    stop_watch(&mut cli)?;
    let (exit, child_status) = observed?;
    assert_eq!(exit.code(), Some(130));
    assert_eq!(child_status, Err(rustix::io::Errno::SRCH));
    assert!(fs::read(root.join("stdout"))?.is_empty());
    Ok(())
}

#[test]
fn watch_rebuild_streams_then_times_out_and_runs_the_queued_edit_in_the_same_cli() -> io::Result<()>
{
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/watch-rebuild.luau");
    fino::check_file(&script).map_err(io::Error::other)?;
    let temp = watch_project("slow")?;
    let root = temp.path();
    let mut cli = watch_rebuild(root, "3000", "2")?;
    let observed: io::Result<_> = (|| {
        wait_for_output(&root.join("stdout"), b"child slow started\n")?;
        wait_for_output(&root.join("stderr"), b"slow\0\xff")?;
        let slow = wait_for_child(&root.join("slow.pid"))?;
        test_kill_process(slow)?;

        // A rapid edit and an atomic save while the first build still owns its child.
        let source = root.join("src/deep/message.txt");
        fs::write(&source, "intermediate\n")?;
        let saved = root.join("saved.txt");
        fs::write(&saved, "final\n")?;
        fs::rename(saved, source)?;

        wait_for_output(&root.join("stdout"), b"child final started\n")?;
        let slow_at_rebuild = test_kill_process(slow);
        Ok((wait_for(|| cli.try_wait())?, slow_at_rebuild))
    })();
    fs::remove_file(root.join("slow.hold"))?;
    stop_watch(&mut cli)?;
    let (status, slow_at_rebuild) = observed?;
    assert_eq!(slow_at_rebuild, Err(rustix::io::Errno::SRCH));
    assert!(
        status.success(),
        "{}",
        fs::read_to_string(root.join("stdout"))?
    );
    assert_eq!(
        fs::read(root.join("stdout"))?,
        b"watching src\nbuild 1\nchild slow started\nbuild 2\nchild final started\nchild final finished\nbuild 2 exit 0\n"
    );
    assert_eq!(
        fs::read(root.join("stderr"))?,
        b"slow\0\xffbuild 1 timed out\nfinal\0\xff"
    );
    assert_eq!(
        test_kill_process(wait_for_child(&root.join("final.pid"))?),
        Err(rustix::io::Errno::SRCH)
    );
    Ok(())
}

#[test]
fn watch_rebuild_ctrl_c_reaps_the_child_and_a_new_watch_runs() -> io::Result<()> {
    let temp = watch_project("hold")?;
    let root = temp.path();
    let mut cli = watch_rebuild(root, "15000", "0")?;
    let observed: io::Result<_> = (|| {
        wait_for_output(&root.join("stdout"), b"child hold started\n")?;
        let child = wait_for_child(&root.join("hold.pid"))?;
        test_kill_process(child)?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        Ok((wait_for(|| cli.try_wait())?, test_kill_process(child)))
    })();
    fs::remove_file(root.join("hold.hold"))?;
    stop_watch(&mut cli)?;
    let (exit, child_status) = observed?;
    assert_eq!(exit.code(), Some(130));
    assert_eq!(child_status, Err(rustix::io::Errno::SRCH));

    fs::write(root.join("src/deep/message.txt"), "final\n")?;
    let mut cli = watch_rebuild(root, "5000", "0")?;
    let restarted: io::Result<_> = (|| {
        wait_for_output(&root.join("stdout"), b"child final finished\n")?;
        wait_for_output(&root.join("stdout"), b"build 1 exit 0\n")?;
        let child = wait_for_child(&root.join("final.pid"))?;
        let child_status = test_kill_process(child);
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        Ok((wait_for(|| cli.try_wait())?, child_status))
    })();
    stop_watch(&mut cli)?;
    let (exit, child_status) = restarted?;
    assert_eq!(exit.code(), Some(130));
    assert_eq!(child_status, Err(rustix::io::Errno::SRCH));
    Ok(())
}

#[test]
fn interrupted_inline_evaluation_does_not_print_its_return_value() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let transcript = temp.path().join("stdout");
    let mut cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args([
            "--lang",
            "luau",
            "-e",
            "pcall(function() print('ready') while true do end end) return 'success'",
        ])
        .stdout(fs::File::create(&transcript)?)
        .stderr(Stdio::piped())
        .spawn()?;
    let observed = (|| {
        wait_for(|| Ok((fs::read(&transcript)? == b"ready\n").then_some(())))?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        wait_for(|| cli.try_wait())
    })();
    let _ = cli.kill();
    let output = cli.wait_with_output()?;
    assert_eq!(observed?.code(), Some(130), "{output:?}");
    assert_eq!(fs::read(transcript)?, b"ready\n");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("interrupted"),
        "{output:?}"
    );
    Ok(())
}

fn stream_chain(root: &Path, timeout_ms: &str) -> io::Result<Child> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/process-deadline");
    for file in ["fino.toml", "stream.luau", "stream.clj"] {
        fs::copy(source.join(file), root.join(file))?;
    }
    fs::write(
        root.join("child.sh"),
        r#"printf '%s\n' "$$" > "$1.pid"
printf '%s started\n' "$1"
printf '%s stderr\n' "$1" >&2
while test -f "$1.hold"; do sleep 0.05; done
printf '%s finished\n' "$1"
"#,
    )?;
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(["tasks", "run", "stream"])
        .env("FINO_DEMO_TIMEOUT_MS", timeout_ms)
        .stdout(fs::File::create(root.join("stdout"))?)
        .stderr(fs::File::create(root.join("stderr"))?)
        .spawn()
}

#[test]
fn project_streams_both_languages_before_each_child_exits() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    for language in ["luau", "lisp"] {
        fs::write(root.join(format!("{language}.hold")), "")?;
    }
    let mut cli = stream_chain(root, "15000")?;
    let observed = (|| {
        for language in ["luau", "lisp"] {
            wait_for(|| {
                let stdout = fs::read_to_string(root.join("stdout"))?;
                let stderr = fs::read_to_string(root.join("stderr"))?;
                Ok((stdout.contains(&format!("{language} started"))
                    && stderr.contains(&format!("{language} stderr")))
                .then_some(()))
            })?;
            test_kill_process(wait_for_child(&root.join(format!("{language}.pid")))?)?;
            fs::remove_file(root.join(format!("{language}.hold")))?;
        }
        wait_for(|| cli.try_wait())
    })();
    for language in ["luau", "lisp"] {
        let _ = fs::remove_file(root.join(format!("{language}.hold")));
    }
    let _ = cli.kill();
    cli.wait()?;
    assert!(observed?.success());
    assert_eq!(
        fs::read_to_string(root.join("stdout"))?,
        "luau started\nluau finished\nlisp started\nlisp finished\nchain finished\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("stderr"))?,
        "luau stderr\nlisp stderr\n"
    );
    Ok(())
}

#[test]
fn a_timeout_in_either_language_reaps_the_child_and_stops_the_chain() -> io::Result<()> {
    for language in ["luau", "lisp"] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let hold = root.join(format!("{language}.hold"));
        fs::write(&hold, "")?;
        let mut cli = stream_chain(root, "1200")?;
        let observed: io::Result<_> = (|| {
            let child = wait_for_child(&root.join(format!("{language}.pid")))?;
            let status = wait_for(|| cli.try_wait())?;
            Ok((status, test_kill_process(child)))
        })();
        // Keep the child blocked until we have observed its state at CLI exit.
        fs::remove_file(hold)?;
        let _ = cli.kill();
        cli.wait()?;
        let (status, child_at_exit) = observed?;
        let stdout = fs::read_to_string(root.join("stdout"))?;
        let stderr = fs::read_to_string(root.join("stderr"))?;
        assert_eq!(status.code(), Some(1), "{stderr}");
        assert_eq!(child_at_exit, Err(rustix::io::Errno::SRCH));
        assert!(
            stderr.contains(&format!("project task \"{language}\"")),
            "{stderr}"
        );
        assert!(
            stderr.contains("timeout: exceeded 1200 ms deadline"),
            "{stderr}"
        );
        assert_eq!(
            stdout,
            if language == "luau" {
                "luau started\n"
            } else {
                "luau started\nluau finished\nlisp started\n"
            }
        );
    }
    Ok(())
}

#[test]
fn one_shot_sigint_reaps_the_child_and_exits_130() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(
        root.join("main.clj"),
        "{:main (fn [ctx argv] (ctx.process.run argv))}",
    )?;
    let live = root.join("live");
    fs::write(&live, "")?;
    let mut cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args([
            "main.clj",
            "/bin/sh",
            "-c",
            "echo $$ > child.pid; while test -f live; do sleep 0.05; done",
        ])
        .stderr(Stdio::piped())
        .spawn()?;

    let observed: io::Result<_> = (|| {
        let child = wait_for_child(&root.join("child.pid"))?;
        test_kill_process(child)?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        let status = wait_for(|| cli.try_wait())?;
        Ok((status, test_kill_process(child)))
    })();

    // A failing runner might have left its subprocess running. Releasing the
    // sentinel also lets that subprocess exit without signalling a stale PID.
    fs::remove_file(live)?;
    let _ = cli.kill();
    let output = cli.wait_with_output()?;
    let (status, child_at_cli_exit) = observed?;
    assert_eq!(
        status.code(),
        Some(130),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(child_at_cli_exit, Err(rustix::io::Errno::SRCH));
    Ok(())
}

#[test]
fn repl_sigint_reaps_the_child_then_reads_the_edited_workspace() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(
        root.join("main.clj"),
        "{:main (fn [_ctx _argv] {:quantity 4})}",
    )?;
    let live = root.join("live");
    fs::write(&live, "")?;
    let mut cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args([
            "-i",
            "main.clj",
            "/bin/sh",
            "-c",
            "echo $$ > child.pid; while test -f live; do sleep 0.05; done",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let observed: io::Result<_> = (|| {
        cli.stdin.take().unwrap().write_all(
            b"(set! workspace.quantity 6)\n(ctx.process.run argv)\nworkspace.quantity\n",
        )?;
        let child = wait_for_child(&root.join("child.pid"))?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        let status = wait_for(|| cli.try_wait())?;
        Ok((status, test_kill_process(child)))
    })();
    fs::remove_file(live)?;
    let _ = cli.kill();
    let output = cli.wait_with_output()?;
    let (status, child_at_cli_exit) = observed?;
    assert!(status.success(), "{output:?}");
    assert_eq!(child_at_cli_exit, Err(rustix::io::Errno::SRCH));
    assert_eq!(output.stdout, b"nil\n6\n");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("interrupted"),
        "{output:?}"
    );
    Ok(())
}

#[test]
fn sigint_in_a_nested_macro_vm_keeps_the_installed_function_and_row() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(
        root.join("main.clj"),
        r#"(require-macros "./outer" [outer])
           {:main (fn [_ctx _argv] (print "ready") {:quantity 4})
            :refresh (fn [row] (outer row.quantity))}"#,
    )?;
    fs::write(
        root.join("outer.clj"),
        r#"(require-macros "./inner" [body])
           {:outer (fn [_ call] (body (get call.items 2)))}"#,
    )?;
    let inner = root.join("inner.clj");
    fs::write(&inner, "{:body (fn [_ call] (get call.items 2))}")?;
    let transcript = root.join("stdout");
    let mut cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(root)
        .args(["-i", "main.clj"])
        .stdin(Stdio::piped())
        .stdout(fs::File::create(&transcript)?)
        .stderr(Stdio::piped())
        .spawn()?;
    let observed: io::Result<_> = (|| {
        wait_for(|| {
            Ok(fs::read_to_string(&transcript)?
                .contains("ready")
                .then_some(()))
        })?;
        // The fresh macro VM writes to C stdout. Exceed its stdio buffer so
        // the parent can observe the loop beginning before sending SIGINT.
        fs::write(
            &inner,
            r#"{:body (fn [_ _call]
            (print (string.rep "inside-macro" 8192)) (while true nil))}"#,
        )?;
        cli.stdin.take().unwrap().write_all(
            b"(set! workspace.quantity 6)\n(reload refresh)\n(print (str \"retained=\" (refresh workspace)))\n",
        )?;
        wait_for(|| {
            Ok(fs::read_to_string(&transcript)?
                .contains("inside-macro")
                .then_some(()))
        })?;
        kill_process(Pid::from_child(&cli), Signal::INT)?;
        wait_for(|| cli.try_wait())
    })();
    let _ = cli.kill();
    let output = cli.wait_with_output()?;
    assert!(observed?.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("interrupted"),
        "{output:?}"
    );
    let printed = fs::read_to_string(transcript)?;
    assert!(printed.contains("retained=6"));
    assert!(!printed.contains("reloaded refresh"));
    Ok(())
}
