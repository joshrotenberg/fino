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
local ctx, tasks = ...
local order = {}
local finished = 0
local started = os.clock()
assert(task.scope(ctx, function(scope)
    for id = 1, tasks do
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
return finished, os.clock() - started
"#,
    )?;
    // The best of a few runs, so that a pause of the machine does not count.
    let time = |tasks: usize, runs: usize| -> mlua::Result<f64> {
        let mut best = f64::INFINITY;
        for _ in 0..runs {
            let (finished, seconds): (usize, f64) = script.call((&ctx, tasks))?;
            assert_eq!(finished, tasks + 1);
            best = best.min(seconds);
        }
        Ok(best)
    };
    // Eight times the tasks take about eight times as long. Scanning every
    // pending task on each resume makes it about sixty-four times.
    let few = time(2_000, 8)?;
    let many = time(16_000, 3)?;
    assert!(
        many < few * 30.0,
        "16,000 tasks took {many} s, and 2,000 took {few} s"
    );
    Ok(())
}

/// Run a Luau chunk that builds its own clocks. It receives the standard
/// context only to reach `@fino/task`.
fn run_inline(source: &str) -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::load_inline(&lua, InlineLanguage::Luau, source)?.call::<()>(ctx)
}

#[test]
fn the_driver_reads_the_clock_after_a_task_that_ran_on() -> mlua::Result<()> {
    // A task can read the clock, through `defer` or `delay`, and then keep
    // running. The next job must not be timed by that earlier reading.
    run_inline(
        r#"
local task = require("@fino/task")
local now = 0
local waits = {}
local clock = {
    now = function()
        return now
    end,
    wait_until = function(deadline: number)
        assert(deadline > now, `wait_until({deadline}) with the clock at {now}`)
        table.insert(waits, deadline)
        now = deadline
    end,
}
local ctx: any = {task = clock}

local elapsed, ran
task.scope(ctx, function(scope)
    scope.spawn(function()
        elapsed = scope.wait(0)
    end)
    scope.defer(function() end)
    -- Half a second of work after the scheduler last read the clock.
    now += 0.5
end)
assert(elapsed == 0.5, `wait(0) reported {elapsed} s`)

now = 0
task.scope(ctx, function(scope)
    scope.delay(1, function()
        ran = now
    end)
    -- The clock passes the deadline while the body is still running.
    now = 5
end)
assert(ran == 5, `the timer ran at {ran}`)
assert(now == 5 and #waits == 0, `the scheduler waited for {table.concat(waits, ", ")}`)
"#,
    )
}

#[test]
fn a_host_that_cancels_the_selected_task_during_a_fairness_wait_leaves_the_queue_intact()
-> mlua::Result<()> {
    // With host events the driver lets the host deliver them every 64 turns
    // even when tasks are due. The host may cancel anything during that call.
    run_inline(
        r#"
local task = require("@fino/task")
for _, timed in {false, true} do
    local now = 0
    local handles = {}
    local calls = 0
    local resumed = 0
    local survivor = 0
    local clock = {
        now = function()
            return now
        end,
        wait_until = function()
            error("a clock with events waits through them")
        end,
        with_resources = function(body)
            return body({})
        end,
        events = {
            arm = function()
                return false
            end,
            disarm = function() end,
            pass = function() end,
            wait = function(_owner, deadline: number?, _fired)
                if deadline ~= nil and deadline > now then
                    now = deadline
                elseif deadline ~= nil then
                    calls += 1
                    for _, handle in handles do
                        handle.cancel()
                    end
                end
                return 0
            end,
        },
    }
    local status = task.scope({task = clock} :: any, function(scope)
        for index = 1, 200 do
            handles[index] = scope.delay(if timed then 1 else 0, function()
                while true do
                    resumed += 1
                    scope.wait(if timed then 1 else 0)
                end
            end)
        end
        scope.delay(if timed then 1 else 0, function()
            for _ = 1, 5 do
                scope.wait(if timed then 0.5 else 0)
                survivor += 1
            end
        end)
        scope.delay(3, function()
            survivor += 10
        end)
        if timed then
            -- Every timer is already due when the driver reaches it.
            now = 2
        end
    end)
    assert(status == "completed", status)
    assert(calls >= 1, "the host was never given a turn")
    assert(resumed == 63, `{resumed} cancelled tasks were resumed`)
    assert(survivor == 15, `the surviving tasks reached {survivor}`)
end
"#,
    )
}

#[test]
fn the_current_scope_is_that_of_the_innermost_running_task() -> mlua::Result<()> {
    run_inline(
        r#"
local task = require("@fino/task")
local now = 0
local ctx: any = {task = {
    now = function()
        return now
    end,
    wait_until = function(deadline: number)
        now = deadline
    end,
}}

assert(task.current_scope() == nil)
local seen = 0
task.scope(ctx, function(outer)
    assert(task.current_scope() == outer)
    outer.spawn(function()
        assert(task.current_scope() == outer)
        outer.wait()
        assert(task.current_scope() == outer)
        seen += 1
    end)
    -- A coroutine the task made is not a task of the scope.
    local inside = coroutine.wrap(function()
        return task.current_scope()
    end)
    assert(inside() == nil)
    assert(task.current_scope() == outer)

    task.scope(ctx, function(inner)
        assert(task.current_scope() == inner)
        inner.spawn(function()
            inner.wait(1)
            assert(task.current_scope() == inner)
            -- The task belongs to the inner scope alone.
            local ok, reason = pcall(outer.wait)
            assert(not ok and string.find(tostring(reason), "requires a task owned by this scope", 1, true), reason)
            assert(inner.wait() >= 0)
            seen += 1
        end)
    end)
    assert(task.current_scope() == outer)
    assert(outer.wait() >= 0)

    -- A scope that fails hands the running task back as well.
    local ok = pcall(task.scope, ctx, function(inner)
        inner.spawn(function()
            inner.wait()
            error("inner task failed")
        end)
        assert(task.current_scope() == inner)
    end)
    assert(not ok)
    assert(task.current_scope() == outer)
    assert(outer.wait() >= 0)
    seen += 1
end)
assert(seen == 3, `{seen} of 3 checks ran`)
assert(task.current_scope() == nil)
"#,
    )
}

#[test]
fn scheduler_errors_name_their_module_and_foreign_yields_are_rejected() -> mlua::Result<()> {
    run_inline(
        r#"
local task = require("@fino/task")
local now = 0
local polls = 0
local ctx: any = {task = {
    now = function()
        return now
    end,
    wait_until = function(deadline: number)
        polls += 1
        now = deadline
    end,
}}
local function failure(body): string
    local ok, reason = pcall(task.scope, ctx, body)
    assert(not ok, "the scope should have failed")
    return tostring(reason)
end
local function located(message: string, text: string)
    assert(string.match(message, "^@fino/task%.luau:%d+: ") and string.find(message, text, 1, true), message)
end

located(failure(function(scope)
    scope.wait(-1)
end), "task duration must be finite and non-negative")
located(failure(function(scope)
    scope.resource_owner()
end), "task scope has no host resource owner")
located(failure(function(scope)
    scope.cancel()
    scope.spawn(function() end)
end), "task scope is closed")
located(failure(function(scope)
    local _, reason = coroutine.resume(coroutine.create(scope.wait))
    error(reason, 0)
end), "scope.wait requires a task owned by this scope")

-- Only `scope.wait` may suspend a task. A value yielded directly is refused,
-- userdata included, instead of being polled as a host event.
for _, value in {newproxy(), "text", 1} :: {any} do
    local message = failure(function(scope)
        scope.spawn(function()
            coroutine.yield(value)
        end)
    end)
    assert(string.find(message, "scheduled tasks must yield through scope.wait", 1, true), message)
end
assert(polls == 0, "a rejected yield must not be polled")
"#,
    )
}
