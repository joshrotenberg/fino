#![cfg(unix)]

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use fino::{
    InlineLanguage, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table},
};
use rustix::{
    io::Errno,
    process::{Pid, test_kill_process},
};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/live-child.luau")
}

fn assert_reaped(pid: i32) {
    let pid = Pid::from_raw(pid).unwrap();
    assert_eq!(
        test_kill_process(pid),
        Err(Errno::SRCH),
        "child {pid:?} still exists"
    );
}

#[test]
fn cancelled_scope_reaps_a_live_child_before_a_second_run_in_the_same_vm() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let example = fino::load_module(&lua, &example())?;
    let first: Function = example.raw_get("first")?;
    let second: Function = example.raw_get("second")?;
    let observe = lua.create_function(|_, pid: i32| {
        test_kill_process(Pid::from_raw(pid).unwrap()).map_err(mlua::Error::external)
    })?;
    let child: Table = first.call((&ctx, observe))?;
    assert_reaped(child.raw_get("pid")?);
    let read: Function = child.raw_get("read_stdout")?;
    let closed = read.call::<Option<String>>(()).unwrap_err();
    assert!(
        closed.to_string().contains("task scope is closed"),
        "{closed}"
    );

    let child: Table = second.call(&ctx)?;
    assert_reaped(child.raw_get("pid")?);
    Ok(())
}

#[test]
fn checked_cli_fixture_runs_both_exchanges() -> std::io::Result<()> {
    fino::check_file(&example()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(example())
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!(
            "ready\necho:first\nerr:first\nfirst scope cancelled\n",
            "ready\necho:second\nerr:second\ndone\nsecond scope completed with status 7\n",
        )
    );
    Ok(())
}

#[test]
fn live_pipes_preserve_binary_data_and_yield_across_partial_writes() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let fixture = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
local bytes = string.rep(string.char(0, 255, 10, 48), 65537)
return task.scope(ctx, function(scope)
    local deadline = scope.delay(5, function() error("live pipes stalled") end)
    local child = process.spawn(ctx, scope, {"/bin/cat"})
    scope.spawn(function()
        child.write(bytes)
        child.close_stdin()
    end)
    local chunks = {}
    while true do
        local chunk = child.read_stdout(1231)
        if chunk == nil then break end
        assert(#chunk <= 1231)
        table.insert(chunks, chunk)
    end
    assert(table.concat(chunks) == bytes)
    assert(child.wait().success)
    assert(deadline.cancel())
end)
"#,
    )?;
    assert_eq!(fixture.call::<String>(ctx)?, "completed");
    Ok(())
}

#[test]
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn scope_reaps_an_already_exited_child_without_an_explicit_wait() -> mlua::Result<()> {
    use rustix::process::{WaitId, WaitIdOptions, waitid};

    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    lua.globals().raw_set(
        "observe_exit",
        lua.create_function(|_, pid: i32| {
            let pid = Pid::from_raw(pid).unwrap();
            let status = waitid(
                WaitId::Pid(pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            )
            .map_err(mlua::Error::external)?;
            assert!(status.is_some());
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
local pid
local status = task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"/bin/sh", "-c", "exit 0"})
    pid = child.pid
    observe_exit(pid)
end)
return status, pid
"#,
    )?;
    let (status, pid): (String, i32) = script.call(&ctx)?;
    assert_eq!(status, "completed");
    assert_reaped(pid);
    Ok(())
}

#[test]
fn native_scope_reaps_the_child_when_a_host_interrupt_unwinds_luau() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let normal_clock: Table = ctx.raw_get("task")?;
    let waiting_clock = lua.create_table()?;
    waiting_clock.raw_set(
        "with_resources",
        normal_clock.raw_get::<Function>("with_resources")?,
    )?;
    waiting_clock.raw_set("now", lua.create_function(|_, ()| Ok(0.0))?)?;
    let request = interrupt.clone();
    waiting_clock.raw_set(
        "wait_until",
        lua.create_function(move |_, _: f64| {
            assert!(request.request());
            request.check()
        })?,
    )?;
    ctx.raw_set("task", waiting_clock)?;
    let pid = lua.create_table()?;
    let save = pid.clone();
    lua.globals().raw_set(
        "observe_pid",
        lua.create_function(move |_, child: i32| save.raw_set("child", child))?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
return task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"/bin/cat"})
    observe_pid(child.pid)
    child.read_stdout()
end)
"#,
    )?;
    let error = interrupt.run(|| script.call::<String>(&ctx)).unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_reaped(pid.raw_get("child")?);
    ctx.raw_set("task", normal_clock)?;
    let module = fino::load_module(&lua, &example())?;
    let second: Function = module.raw_get("second")?;
    let second: Table = interrupt.run(|| second.call(&ctx))?;
    assert_reaped(second.raw_get("pid")?);
    Ok(())
}
