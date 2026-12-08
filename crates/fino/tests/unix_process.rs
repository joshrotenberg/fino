#![cfg(unix)]

use std::{
    fs, io,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use fino::{InterruptHandle, ProcessError, standard_context};
use mlua::{Function, Lua, Table};
use rustix::process::{Pid, Signal, kill_process, test_kill_process};

#[test]
fn child_exit_is_data_and_spawn_failure_is_a_typed_error() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let run: Function = ctx.get::<Table>("process")?.get("run")?;
    let opts = lua.create_table_from([("cwd", temp.path().to_str().unwrap())])?;

    let args = lua.create_sequence_from(["/bin/sh", "-c", "printf failed >&2; exit 7"])?;
    let result: Table = run.call((args, &opts))?;
    assert_eq!(result.get::<i32>("status")?, 7);
    assert_eq!(result.get::<String>("stderr")?, "failed");

    let missing = lua.create_sequence_from(["./missing"])?;
    let error = run.call::<Table>((missing, opts)).unwrap_err();
    let failure = error.downcast_ref::<ProcessError>().expect("spawn error");
    assert_eq!(failure.kind, "spawn");
    assert!(failure.partial_output().is_none());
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
        let child = wait_for(|| match fs::read_to_string(root.join("child.pid")) {
            Ok(s) => Ok(s.trim().parse().ok().and_then(Pid::from_raw)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        })?;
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
