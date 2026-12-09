#![cfg(unix)]

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use fino::{
    DeadlineExceeded, Entry, InlineLanguage, InterruptHandle, ProcessError,
    mlua::{self, Function, Lua, Table},
};
use rustix::{
    io::Errno,
    process::{Pid, test_kill_process},
};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/shared-deadline.luau")
}

fn assert_reaped(root: &Path, kind: &str) -> io::Result<()> {
    let raw = fs::read_to_string(root.join(format!("{kind}.pid")))?;
    let pid = Pid::from_raw(raw.parse().unwrap()).unwrap();
    assert_eq!(
        test_kill_process(pid),
        Err(Errno::SRCH),
        "{kind} child {pid:?}"
    );
    Ok(())
}

fn assert_temporary_removed(root: &Path) -> io::Result<()> {
    let path = fs::read_to_string(root.join("scope.path"))?;
    assert!(!Path::new(&path).exists(), "{path}");
    Ok(())
}

#[test]
fn cli_and_repl_settle_shared_deadlines() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let script = example();
    let checked = Command::new(cli).arg("check").arg(&script).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let temp = tempfile::tempdir()?;
    let output = Command::new(cli)
        .arg(&script)
        .arg(temp.path())
        .arg("captured")
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("evaluation deadline exceeded"));
    assert_reaped(temp.path(), "captured")?;
    fs::remove_file(temp.path().join("captured.pid"))?;

    let mut repl = Command::new(cli)
        .arg("-i")
        .arg(script)
        .arg(temp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    repl.stdin
        .take()
        .unwrap()
        .write_all(b"(workspace.captured)\n(workspace.scoped)\n(workspace.healthy)\n")?;
    let output = repl.wait_with_output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"\"recovered\"\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("evaluation deadline exceeded").count(),
        2,
        "{stderr}"
    );
    assert_reaped(temp.path(), "captured")?;
    assert_reaped(temp.path(), "scoped")?;
    assert_temporary_removed(temp.path())?;
    Ok(())
}

#[test]
fn an_embedded_deadline_reaps_both_process_kinds_and_closes_scoped_resources() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    ctx.raw_set("fs", fino::disk_filesystem(&lua)?)?;
    ctx.raw_set("path", fino::native_paths(&lua)?)?;
    let Entry::Script(entry) = fino::load_entry(&lua, &example())? else {
        panic!("expected the shared deadline fixture");
    };
    let args = lua.create_sequence_from([temp.path().to_str().unwrap()])?;
    let commands: Table = entry.call((ctx, args))?;
    for kind in ["captured", "scoped"] {
        let f: Function = commands.raw_get(kind)?;
        let error = f.call::<()>(()).unwrap_err();
        assert!(
            error.downcast_ref::<DeadlineExceeded>().is_some(),
            "{error}"
        );
        assert_reaped(temp.path(), kind)?;
        assert_eq!(InterruptHandle::active_deadline(), None);
    }
    assert_temporary_removed(temp.path())?;
    assert_eq!(
        commands
            .raw_get::<Function>("healthy")?
            .call::<String>(())?,
        "recovered"
    );
    Ok(())
}

#[test]
fn a_deadline_reaches_the_vm_hook_again_after_a_caught_error() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt)?;
    let state = lua.create_table()?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx, state = ...
return task.with_timeout(ctx, 0.06, function()
    local untilTime = os.clock() + 0.5
    local ok = pcall(function()
        while os.clock() < untilTime do end
    end)
    state.caught = not ok
    while os.clock() < untilTime do end
    state.finished = true
    return "unexpected success"
end)
"#,
    )?;
    let error = script.call::<String>((ctx, &state)).unwrap_err();
    assert!(
        error.downcast_ref::<DeadlineExceeded>().is_some(),
        "{error}"
    );
    assert!(state.raw_get::<bool>("caught")?);
    assert!(!state.contains_key("finished")?);
    assert_eq!(InterruptHandle::active_deadline(), None);
    assert_eq!(lua.load("return 'next'").eval::<String>()?, "next");
    Ok(())
}

#[test]
fn process_timeouts_and_operation_deadlines_keep_their_error_contracts() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, seconds, milliseconds = ...
return task.with_timeout(ctx, seconds, function()
    return process.shell(ctx, "printf captured; exec /bin/sleep 30", nil, {
        ["timeout-ms"] = milliseconds,
    })
end)
"#,
    )?;
    let command = script.call::<Table>((&ctx, 4, 400)).unwrap_err();
    let command = command.downcast_ref::<ProcessError>().unwrap();
    assert_eq!(command.kind, "timeout");
    assert_eq!(
        command.partial_output(),
        Some((b"captured".as_slice(), b"".as_slice()))
    );
    let operation = script.call::<Table>((&ctx, 0.4, 4000)).unwrap_err();
    assert!(
        operation.downcast_ref::<DeadlineExceeded>().is_some(),
        "{operation}"
    );
    assert_eq!(InterruptHandle::active_deadline(), None);
    Ok(())
}

#[test]
fn scheduled_tasks_can_time_synchronous_work_and_get_a_clear_yield_error() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx = ...
return task.scope(ctx, function(scope)
    local ok, err = pcall(task.with_timeout, ctx, 2, function()
        scope.wait(0)
    end)
    assert(not ok and string.find(tostring(err), "put task.with_timeout around task.scope", 1, true), tostring(err))
    assert(task.with_timeout(ctx, 2, function() return 42 end) == 42)
    scope.wait(0)
end)
"#,
    )?;
    assert_eq!(script.call::<String>(ctx)?, "completed");
    Ok(())
}

#[test]
fn a_deadline_interrupts_a_cli_input_read_while_the_pipe_stays_open() -> io::Result<()> {
    let source = r#"
local task = require("@fino/task")
local ctx = ...
return task.with_timeout(ctx, 0.05, function()
    return ctx.io["read-line"]()
end)
"#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["--lang", "luau", "-e", source])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take().unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    let timed_out = loop {
        if child.try_wait()?.is_some() {
            break true;
        }
        if Instant::now() >= limit {
            child.kill()?;
            break false;
        }
        thread::sleep(Duration::from_millis(10));
    };
    drop(stdin);
    let output = child.wait_with_output()?;
    assert!(timed_out, "{output:?}");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("evaluation deadline exceeded"));
    Ok(())
}
