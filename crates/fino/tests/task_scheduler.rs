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
        String::from_utf8(output.stdout).unwrap().trim_end(),
        EXPECTED
    );
    Ok(())
}

fn fake_clock(lua: &Lua) -> mlua::Result<(Table, Rc<RefCell<Clock>>)> {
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
            assert!(deadline > time.now, "the clock only moves forward");
            time.waits.push(deadline);
            time.now = deadline;
            Ok(())
        })?,
    )?;
    Ok((clock, state))
}

#[test]
fn equal_deadlines_keep_insertion_order_among_many_timers_and_cancellations() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    let (clock, state) = fake_clock(&lua)?;
    ctx.raw_set("task", clock)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx = ...
local ran = {}
local expected = {}
local handles = {}
assert(task.scope(ctx, function(scope)
    -- Scrambled deadlines with many ties. Every fifth timer is cancelled.
    for id = 1, 400 do
        local deadline = (id * 7919) % 13
        handles[id] = scope.delay(deadline, function()
            table.insert(ran, id)
            if id % 7 == 0 then
                -- A deferred callback joins the queue behind every timer
                -- that is already due at this reading of the clock.
                scope.defer(function() table.insert(ran, id + 1000) end)
            end
            if id % 11 == 0 then
                assert(scope.wait(2) == 2)
                table.insert(ran, id + 2000)
            end
        end)
    end
    for id = 5, 400, 5 do
        assert(handles[id].cancel() and not handles[id].cancel())
    end
end) == "completed")

-- Model the documented order: deadline first, then arrival.
local queue = {}
local arrival = 0
local function push(deadline, id)
    arrival += 1
    table.insert(queue, {deadline = deadline, arrival = arrival, id = id})
end
for id = 1, 400 do
    if id % 5 ~= 0 then push((id * 7919) % 13, id) else arrival += 1 end
end
while #queue > 0 do
    local best = 1
    for index = 2, #queue do
        local left, right = queue[index], queue[best]
        if left.deadline < right.deadline or (left.deadline == right.deadline and left.arrival < right.arrival) then
            best = index
        end
    end
    local job = table.remove(queue, best)
    table.insert(expected, job.id)
    if job.id <= 400 then
        if job.id % 7 == 0 then push(job.deadline, job.id + 1000) end
        if job.id % 11 == 0 then push(job.deadline + 2, job.id + 2000) end
    end
end
assert(#ran == #expected, `ran {#ran} callbacks, expected {#expected}`)
for index, id in expected do
    assert(ran[index] == id, `callback {index} was {ran[index]}, expected {id}`)
end
return #ran
"#,
    )?;
    assert!(script.call::<usize>(&ctx)? > 320);
    // The clock jumps straight to each distinct deadline that still has work.
    let waits = state.borrow().waits.clone();
    assert_eq!(
        waits,
        (1..=14).map(f64::from).collect::<Vec<_>>(),
        "visited deadlines"
    );
    Ok(())
}

#[test]
fn sixteen_thousand_waiting_tasks_resume_without_rescanning_the_queue() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx = ...
local order = {}
local finished = 0
assert(task.scope(ctx, function(scope)
    for id = 1, 16000 do
        scope.spawn(function()
            scope.wait(0)
            table.insert(order, id)
            scope.wait(0)
            finished += 1
        end)
    end
    -- A later timer still runs while thousands of tasks take turns.
    scope.delay(0.001, function() finished += 1 end)
end) == "completed")
for index, id in order do
    assert(index == id, "tasks that wait for the next turn resume in arrival order")
end
return finished
"#,
    )?;
    let started = std::time::Instant::now();
    assert_eq!(script.call::<usize>(&ctx)?, 16001);
    // Scanning every pending task on each resume took about a minute here.
    // The bound leaves room for a loaded machine and an unoptimized build.
    let elapsed = started.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "16,000 tasks took {elapsed:?}"
    );
    Ok(())
}
