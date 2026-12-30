use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, Interrupted,
    mlua::{self, Lua, Table},
};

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

const EXPECTED: &str =
    "spawn\nbody\ndefer\ntimer\ncancel scope\nsecond timer\nsecond timer again\nsecond done";

#[derive(Default)]
struct Clock {
    now: f64,
    waits: Vec<f64>,
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/task-scope.luau")
}

#[test]
fn two_scopes_share_the_vm_and_fake_clock() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let clock = lua.create_table()?;
    let state = Rc::new(RefCell::new(Clock::default()));
    let reader = state.clone();
    clock.raw_set(
        "now",
        lua.create_function(move |_, ()| Ok(reader.borrow().now))?,
    )?;
    let writer = state.clone();
    clock.raw_set(
        "wait_until",
        lua.create_function(move |_, deadline: f64| {
            let mut time = writer.borrow_mut();
            assert!(
                deadline > time.now,
                "only future deadlines should advance the clock"
            );
            time.waits.push(deadline);
            time.now = deadline;
            Ok(())
        })?,
    )?;
    ctx.raw_set("task", clock)?;
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;

    let Entry::Script(script) = fino::load_entry(&lua, &example())? else {
        panic!("expected a script");
    };
    let args = lua.create_sequence_from(["1"])?;
    let result: Table = script.call((&ctx, args))?;
    assert_eq!(result.raw_get::<String>("transcript")?, EXPECTED);
    // The new timer visits time 3, when the cancelled child would have resumed.
    // Time 4 belonged only to the cancelled scope and must never be visited.
    assert_eq!(state.borrow().waits, [1.0, 2.0, 3.0, 5.0]);
    Ok(())
}

#[test]
fn host_interrupt_closes_a_suspended_scope_and_allows_another_run() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let normal_clock: Table = ctx.raw_get("task")?;
    let clock = lua.create_table()?;
    clock.raw_set("now", lua.create_function(|_, ()| Ok(0))?)?;
    let request = interrupt.clone();
    clock.raw_set(
        "wait_until",
        lua.create_function(move |_, _: f64| {
            assert!(request.request());
            request.check()
        })?,
    )?;
    ctx.raw_set("task", clock)?;
    lua.globals().raw_set("state", lua.create_table()?)?;

    let cancelled = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx = ...
return task.scope(ctx, function(scope)
    state.old = scope
    scope.spawn(function()
        state.suspended = coroutine.running()
        scope.wait(5)
        error("suspended task resumed after interrupt")
    end)
    scope.delay(10, function()
        error("timer fired after interrupt")
    end)
end)
"#,
    )?;
    let error = interrupt
        .run(|| cancelled.call::<String>(&ctx))
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert!(
        lua.load("return coroutine.status(state.suspended) == 'dead' and not state.old.cancel()")
            .eval::<bool>()?
    );

    ctx.raw_set("task", normal_clock)?;
    let next = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx = ...
return task.scope(ctx, function(scope)
    scope.defer(function()
        state.recovered = true
    end)
end)
"#,
    )?;
    assert_eq!(interrupt.run(|| next.call::<String>(&ctx))?, "completed");
    assert!(lua.load("return state.recovered").eval::<bool>()?);
    Ok(())
}

#[test]
fn callback_errors_preserve_values_and_close_waiting_siblings() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx = ...
local problem = {}
assert(task.scope(ctx, function(scope)
    local ok, caught = pcall(scope.spawn, function()
        scope.spawn(function() error(problem) end)
    end)
    assert(not ok and caught == problem)
end) == "completed")

local sleeping
local ok, failure = pcall(task.scope, ctx, function(scope)
    scope.spawn(function()
        sleeping = coroutine.running()
        scope.wait(30)
    end)
    scope.defer(function() error("deferred callback failed") end)
end)
assert(not ok and string.find(tostring(failure), "deferred callback failed", 1, true))
assert(coroutine.status(sleeping) == "dead")
return task.scope(ctx, function() end)
"#,
    )?;
    assert_eq!(script.call::<String>(ctx)?, "completed");
    Ok(())
}

#[test]
fn checked_cli_script_runs_both_scopes_with_the_standard_clock() -> std::io::Result<()> {
    fino::check_file(&example()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(example())
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(lf(&output.stdout)).unwrap().trim_end(),
        EXPECTED
    );
    Ok(())
}
