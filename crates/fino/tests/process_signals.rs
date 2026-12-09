#![cfg(unix)]

use std::{
    cell::{Cell, RefCell},
    io,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle,
    mlua::{self, Lua},
};
use rustix::{
    io::Errno,
    process::{Pid, Signal, test_kill_process},
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/process-signals.luau")
}

fn live_pids(line: &str) -> impl Iterator<Item = Pid> + '_ {
    line.strip_prefix("live ")
        .unwrap()
        .split_ascii_whitespace()
        .map(|part| Pid::from_raw(part.parse().unwrap()).unwrap())
}

fn pipeline_status() -> String {
    format!(
        "pipeline signals {} {}",
        Signal::KILL.as_raw(),
        Signal::TERM.as_raw()
    )
}

#[test]
fn checked_cli_delivers_named_signals_to_a_child_and_pipeline_stages() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let path = fixture();
    let checked = Command::new(cli).arg("check").arg(&path).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let output = Command::new(cli).arg(path).output()?;
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(live_pids(lines.next().unwrap()).count(), 1);
    assert_eq!(lines.next(), Some("TERM handled with status 23"));
    assert_eq!(live_pids(lines.next().unwrap()).count(), 2);
    assert_eq!(lines.next(), Some(pipeline_status().as_str()));
    assert_eq!(lines.next(), Some("follow-up completed"));
    assert_eq!(lines.next(), None);
    Ok(())
}

#[test]
fn embedded_signal_delivery_reaps_owned_children_before_the_next_scope() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let live = Rc::new(RefCell::new(Vec::new()));
    let settled = Rc::new(Cell::new(0));
    let seen = live.clone();
    let closed = settled.clone();
    let pipeline_status = pipeline_status();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            if line.starts_with("live ") {
                let mut active = seen.borrow_mut();
                assert!(active.is_empty());
                for pid in live_pids(&line) {
                    assert_eq!(test_kill_process(pid), Ok(()));
                    active.push(pid);
                }
            } else if line == "TERM handled with status 23" || line == pipeline_status {
                let mut active = seen.borrow_mut();
                assert!(!active.is_empty());
                for pid in active.drain(..) {
                    assert_eq!(test_kill_process(pid), Err(Errno::SRCH), "{pid:?}");
                }
                closed.set(closed.get() + 1);
            } else if line == "follow-up completed" {
                assert_eq!(closed.get(), 2);
            }
            Ok(())
        })?,
    )?;
    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a signal fixture script");
    };
    script.call::<()>((ctx, lua.create_table()?))?;
    assert!(live.borrow().is_empty());
    assert_eq!(settled.get(), 2);
    Ok(())
}

#[test]
fn invalid_signal_names_are_rejected_and_older_providers_still_run() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
local status = task.scope(ctx, function(scope)
    local timer = scope.delay(5, function() error("invalid signal fixture timed out") end)
    local child = process.spawn(ctx, scope, {"/bin/sleep", "30"})
    local unknown, nameError = pcall(child.signal, "NOT_A_SIGNAL")
    assert(not unknown and string.find(tostring(nameError), "unsupported signal", 1, true))
    local numeric, typeError = pcall(child.signal, 9)
    assert(not numeric and string.find(tostring(typeError), "signal name must be a string", 1, true))
    assert(child.signal("KILL"))
    assert(child.wait().signal)
    assert(timer.cancel())
end)
assert(status == "completed")

local custom = {task = ctx.task, process = {spawn = function()
    return {
        pid = 1,
        try_write = function(data, offset) return #data - offset end,
        close_stdin = function() end,
        try_read_stdout = function() return "" end,
        try_read_stderr = function() return "" end,
        try_wait = function() return {status = 0, success = true} end,
    }
end}}
return task.scope(custom, function(scope)
    local child = process.spawn(custom, scope, {"virtual"})
    local sent, failure = pcall(child.signal, "TERM")
    assert(not sent and string.find(tostring(failure), "provider does not support signals", 1, true))
    child.write("still usable")
    child.close_stdin()
    assert(child.read_stdout() == nil and child.wait().success)
end)
"#,
    )?;
    assert_eq!(script.call::<String>(ctx)?, "completed");
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn signalling_an_exited_child_preserves_its_status() -> mlua::Result<()> {
    use rustix::process::{WaitId, WaitIdOptions, waitid};

    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    lua.globals().raw_set(
        "observe_exit",
        lua.create_function(|_, pid: i32| {
            let outcome = waitid(
                WaitId::Pid(Pid::from_raw(pid).unwrap()),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            )
            .map_err(mlua::Error::external)?;
            assert!(outcome.is_some());
            Ok(())
        })?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
return task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"/usr/bin/true"})
    observe_exit(child.pid)
    assert(type(child.signal("TERM")) == "boolean")
    local status = child.wait()
    assert(status.success and status.status == 0 and status.signal == nil)
    assert(not child.signal("TERM"))
end)
"#,
    )?;
    assert_eq!(script.call::<String>(ctx)?, "completed");
    Ok(())
}
