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
    scope.spawn((7 :: any) :: () -> ())
end), "invalid argument #1 to 'create' (function expected, got number)")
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

ctx.task.now = nil
located(failure(function(scope)
    scope.wait(0)
end), "attempt to call a nil value")
"#,
    )
}

#[test]
fn a_handle_is_there_for_every_caller_that_takes_it() -> mlua::Result<()> {
    // The scheduler makes no handle for a call whose result is dropped. The
    // interpreter and compiled code tell it so in different ways.
    for native in [true, false] {
        let lua = Lua::new();
        lua.enable_jit(native);
        let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
        fino::load_inline(
            &lua,
            InlineLanguage::Luau,
            r#"
local task = require("@fino/task")
local ctx = ...
local function waits(scope)
    return function() scope.wait(60) end
end
local function count(...)
    return table.pack(...).n
end
assert(task.scope(ctx, function(scope)
    local start = os.clock()
    local handles = {}
    for _, name in {"spawn", "defer"} do
        local make = scope[name]
        make(waits(scope)) -- dropped
        assert(count(make(waits(scope))) == 1)
        local one, two = make(waits(scope))
        assert(two == nil)
        table.insert(handles, one)
        table.insert(handles, (make(waits(scope))))
        table.insert(handles, ({make(waits(scope))})[1])
        table.insert(handles, (function() return make(waits(scope)) end)())
        table.insert(handles, select(2, pcall(make, waits(scope))))
        table.insert(handles, coroutine.wrap(make)(waits(scope)))
        table.insert(handles, setmetatable({}, {__index = function(_, key) return make(key) end})[waits(scope)])
    end
    scope.delay(60, waits(scope))
    local timer, extra = scope.delay(60, waits(scope))
    assert(extra == nil)
    table.insert(handles, timer)
    assert(#handles == 15)
    scope.wait()
    for index, handle in handles do
        assert(table.isfrozen(handle) and handle.cancel() and not handle.cancel(), `handle {index}`)
        local keys = {}
        for key in handle do table.insert(keys, key) end
        assert(#keys == 1 and keys[1] == "cancel")
    end
    assert(os.clock() - start < 30)
    -- Everything whose handle was dropped still belongs to the scope.
    assert(scope.cancel())
end) == "cancelled")
"#,
        )?
        .call::<()>(ctx)?;
    }
    Ok(())
}

#[test]
fn a_clock_and_a_cleanup_may_yield() -> mlua::Result<()> {
    run_inline(
        r#"
local ctx = ...
local task = require("@fino/task")
local time = 0
local waits = 0
local fired, armed = {}, {}
local function pause()
    waits += 1
    assert(coroutine.yield("host") == "go on")
end
local plain = {
    now = function() return time end,
    wait_until = function(deadline)
        pause()
        time = deadline
    end,
}
local evented = {
    now = plain.now,
    wait_until = plain.wait_until,
    with_resources = function(run) return run({}) end,
    events = {
        arm = function(_, event, slot)
            armed[slot] = event
            return false
        end,
        disarm = function(_, _, slot) armed[slot] = nil end,
        pass = function() end,
        wait = function(_, deadline, slots)
            pause()
            time = deadline or time
            local count = #fired
            for index, slot in fired do slots[index] = slot end
            table.clear(fired)
            return count
        end,
    },
}
for _, clock in {plain, evented} do
    local steps = {}
    local script = coroutine.create(function()
        return task.scope({task = clock}, function(scope)
            scope.spawn(function()
                assert(scope.wait(2) == 2)
                table.insert(steps, "late")
            end)
            assert(scope.wait(1) == 1)
            table.insert(steps, "early")
            local event = newproxy()
            local sleeper = scope.spawn(function()
                (scope.wait :: any)(event, function()
                    -- The cleanup runs in the task that cancels.
                    assert(scope.wait(0.25) == 0.25)
                    table.insert(steps, "cleaned")
                end)
            end)
            assert(sleeper.cancel() == true)
            table.insert(steps, "cancelled")
        end)
    end)
    local before = waits
    local ok, result = coroutine.resume(script)
    while coroutine.status(script) == "suspended" do
        assert(ok and result == "host" and task.current_scope() == nil)
        ok, result = coroutine.resume(script, "go on")
    end
    assert(ok and result == "completed", tostring(result))
    assert(waits > before)
    assert(table.concat(steps, " ") == "early cleaned cancelled late", table.concat(steps, " "))
end
"#,
    )
}

#[test]
fn a_custom_clock_is_asked_for_its_functions_each_time() -> mlua::Result<()> {
    run_inline(
        r#"
local task = require("@fino/task")
local time = 0
local clock = {now = function() return time end}
clock.wait_until = function(deadline)
    time = deadline
    clock.wait_until = function(later) time = later + 10 end
    clock.now = function() return time + 100 end
end
assert(task.scope({task = clock}, function(scope)
    assert(scope.wait(1) == 101)
    assert(scope.wait(1) == 111)
end) == "completed")
"#,
    )
}

#[test]
fn a_caught_exit_ends_every_task_on_a_host_without_the_vm_hook() -> mlua::Result<()> {
    for body in [
        "leave()",
        "leave() scope.wait(60)",
        "scope.defer(leave) scope.wait(60)",
        "scope.defer(leave) while true do pcall(scope.wait) end",
        "scope.defer(leave) scope.defer(function() ran = true end)",
        "scope.spawn(function() scope.wait(0.001) leave() end) pcall(scope.wait, 60)",
        "leave() pcall(scope.spawn, function() scope.wait() ran = true end) scope.wait()",
    ] {
        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        let ctx = fino::standard_context(&lua, interrupt.clone())?;
        let script = fino::load_inline(
            &lua,
            InlineLanguage::Luau,
            &format!(
                r#"
local ctx = ...
local process = require("@fino/process")
local task = require("@fino/task")
local ran = false
local function leave() pcall(process.exit, ctx, 6) end
pcall(task.scope, ctx, function(scope) {body} end)
return ran
"#
            ),
        )?;
        let mut ran = true;
        let error = interrupt
            .run(|| {
                ran = script.call::<bool>(&ctx)?;
                Ok(())
            })
            .unwrap_err();
        let exit = fino::ScriptExit::from_error(&error).map(|exit| exit.status());
        assert_eq!((exit, ran), (Some(6), false), "{body}");
    }
    Ok(())
}

#[test]
fn a_scope_survives_running_out_of_memory_anywhere() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, tasks = ...
local task = require("@fino/task")
local finished = 0
return task.scope(ctx, function(scope)
    for index = 1, tasks do
        local handle = scope.spawn(function()
            scope.wait()
            finished += 1
            if index % 3 == 0 then scope.wait(0) end
            if index % 5 == 0 then scope.defer(function() finished += 1 end) end
        end)
        if index % 7 == 0 then handle.cancel() end
    end
end), finished
"#,
    )?;
    let run = |tasks: u32| script.call::<(String, u32)>((&ctx, tasks));
    let whole = run(200)?;
    let mut failures = 0;
    for extra in (0..200_000).step_by(1_000) {
        lua.gc_collect()?;
        lua.set_memory_limit(lua.used_memory() + extra)?;
        let result = run(200);
        lua.set_memory_limit(0)?;
        match result {
            Ok(result) => assert_eq!(result, whole),
            Err(error) => {
                failures += 1;
                let error = error.to_string();
                // Luau says the second when its error handler has no memory.
                let known = ["not enough memory", "error in error handling"];
                assert!(known.iter().any(|text| error.contains(text)), "{error}");
            }
        }
        assert_eq!(run(20)?, run(20)?, "after a failure with {extra} bytes");
    }
    assert!(failures > 50, "{failures} runs hit the limit");
    Ok(())
}

#[test]
fn a_stack_overflow_in_a_task_ends_its_scope_alone() -> mlua::Result<()> {
    run_inline(
        r#"
local ctx = ...
local task = require("@fino/task")
local function deep(n)
    return n == 0 and 0 or 1 + deep(n - 1)
end
for _, fails in {
    function(_) deep(1e7) end,
    -- Each spawn runs its task inside the one before.
    function(scope)
        local function again() scope.spawn(again) end
        again()
    end,
} do
    local sleeper
    local ok, failure = pcall(task.scope, ctx, function(scope)
        scope.spawn(function()
            sleeper = coroutine.running()
            scope.wait(60)
        end)
        scope.defer(function() fails(scope) end)
    end)
    assert(not ok and string.find(tostring(failure), "stack overflow", 1, true), tostring(failure))
    assert(coroutine.status(sleeper) == "dead" and task.current_scope() == nil)
    assert(task.scope(ctx, function(scope) scope.wait() end) == "completed")
end
"#,
    )
}

#[test]
fn rust_callbacks_run_in_the_task_that_calls_them() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let current = lua.create_function(|lua, ()| Ok(lua.current_thread()))?;
    let failing = lua.create_function(|_, ()| -> mlua::Result<()> {
        Err(mlua::Error::external(std::io::Error::other("disk full")))
    })?;
    // Resumes a coroutine through mlua from inside a task.
    let resume = lua.create_function(|_, thread: mlua::Thread| thread.resume::<i32>(()))?;
    let call =
        lua.create_function(|_, function: mlua::Function| function.call::<mlua::Value>(()))?;
    let error = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, current, failing, resume, call = ...
local task = require("@fino/task")
task.scope(ctx, function(scope)
    for _ = 1, 3 do
        scope.spawn(function()
            for _ = 1, 3 do
                assert(current() == coroutine.running())
                assert(task.current_scope() == scope)
                assert(resume(coroutine.create(function()
                    assert(current() == coroutine.running() and task.current_scope() == nil)
                    return 7
                end)) == 7)
                assert(call(function()
                    assert(current() == coroutine.running() and task.current_scope() == scope)
                    local ok, failure = pcall(scope.wait)
                    assert(not ok and string.find(failure, "needs a yieldable callback", 1, true))
                    local handle = scope.spawn(function() scope.wait() end)
                    return handle.cancel()
                end) == true)
                scope.wait()
            end
        end)
    end
    local ok, failure = pcall(scope.spawn, failing)
    assert(not ok and string.find(tostring(failure), "disk full", 1, true))
    scope.wait()
    scope.defer(failing)
end)
"#,
    )?
    .call::<()>((&ctx, current, failing, resume, call))
    .unwrap_err();
    // The typed error reaches the host as it was raised.
    assert!(error.downcast_ref::<std::io::Error>().is_some(), "{error}");
    Ok(())
}

#[test]
fn a_raised_value_leaves_a_scope_unchanged() -> mlua::Result<()> {
    run_inline(
        r#"
local task = require("@fino/task")
local time = 0
local ctx = {task = {
    now = function() return time end,
    wait_until = function(deadline) time = deadline end,
}}
local values = table.pack({code = "x"}, 42, false, newproxy(), buffer.create(1), coroutine.create(print), print, nil)
for index = 1, values.n do
    local value = values[index]
    local function raise() error(value, 0) end
    for name, body in {
        root = function(_) raise() end,
        waited = function(scope) scope.wait(1) raise() end,
        spawned = function(scope) scope.spawn(raise) end,
        resumed = function(scope) scope.spawn(function() scope.wait() raise() end) end,
        deferred = function(scope) scope.defer(raise) end,
        delayed = function(scope) scope.delay(2, raise) end,
        nested = function(_) task.scope(ctx, function(inner) inner.defer(raise) end) end,
    } do
        local ok, failure = pcall(task.scope, ctx, body)
        assert(not ok and rawequal(failure, value), `{name} changed a {type(value)} to a {type(failure)}`)
    end
    assert(task.scope(ctx, function(scope)
        local ok, failure = pcall(scope.spawn, raise)
        assert(not ok and rawequal(failure, value))
    end) == "completed")
end
"#,
    )
}

#[test]
fn a_task_that_runs_outlives_its_scope() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let collect: mlua::Function = lua.globals().get("collectgarbage")?;
    fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local _, collect = ...
local task = require("@fino/task")
local time = 0
local clock = {
    now = function() return time end,
    wait_until = function(deadline) coroutine.yield() time = deadline end,
}
for _, ending in {"ends", "fails"} do
    local shared
    local driver = coroutine.create(function()
        return task.scope({task = clock}, function(scope) shared = scope scope.wait(1) end)
    end)
    assert(coroutine.resume(driver))
    local worker
    local ok, handle = pcall(shared.spawn, function()
        worker = coroutine.running()
        local marker = {"still here"}
        local ok, status = coroutine.resume(driver) -- The scope ends.
        assert(ok and status == "completed" and coroutine.status(driver) == "dead")
        -- Collect from another coroutine, so nothing marks this one's stack
        -- but whatever holds on to it, and then use the memory again.
        coroutine.wrap(function()
            for _ = 1, 3 do collect("collect") end
            local keep = {}
            for index = 1, 5000 do keep[index] = coroutine.create(print) end
        end)()
        assert(marker[1] == "still here" and task.current_scope() == shared)
        assert(not pcall(shared.wait))
        if ending == "fails" then error("late", 0) end
    end)
    assert(ok == (ending ~= "fails"), tostring(handle))
    if ok then
        assert(handle.cancel() == false)
    else
        assert(handle == "late")
    end
    assert(coroutine.status(worker) == "dead")
end
"#,
    )?
    .call::<()>((ctx, collect))
}

#[test]
fn a_scope_that_ends_in_another_task_leaves_that_task_its_own_scope() -> mlua::Result<()> {
    run_inline(
        r#"
local task = require("@fino/task")
local time = 0
local ctx = {task = {
    now = function() return time end,
    wait_until = function(deadline) time = deadline end,
}}
local yielding = {task = {
    now = ctx.task.now,
    wait_until = function(deadline) coroutine.yield() time = deadline end,
}}
assert(task.scope(ctx, function(scope)
    local driver = coroutine.create(function()
        task.scope(yielding, function(inner) inner.wait(1) end)
    end)
    scope.spawn(function() assert(coroutine.resume(driver)) end)
    -- The task that began the inner scope is gone.
    scope.spawn(function()
        assert(coroutine.resume(driver) and coroutine.status(driver) == "dead")
        assert(task.current_scope() == scope)
    end)
end) == "completed")
local ok, failure = pcall(task.scope, ctx, function(scope) (scope.spawn :: any)() end)
assert(not ok and string.find(tostring(failure), "function expected, got nil", 1, true), tostring(failure))
"#,
    )
}

/// A host whose event functions a test can replace. `fire(event, count)` wakes
/// that many of the tasks that wait for it, together.
const EVENT_HOST: &str = r#"
local task = require("@fino/task")
local time = 0
local waiting, fired = {}, {}
local events = {}
function events.arm(_, event, slot)
    table.insert(waiting, {event = event, slot = slot})
    return false
end
function events.disarm(_, _, slot)
    for index, waiter in waiting do
        if waiter.slot == slot then
            table.remove(waiting, index)
            return
        end
    end
end
function events.pass(_) end
function events.wait(_, deadline, slots)
    local count = #fired
    for index, slot in fired do slots[index] = slot end
    table.clear(fired)
    if count == 0 then time = math.max(time, (assert(deadline, "nothing to wait for"))) end
    return count
end
local function fire(event, count)
    for _ = 1, count do
        for index, waiter in waiting do
            if waiter.event == event then
                table.insert(fired, waiter.slot)
                table.remove(waiting, index)
                break
            end
        end
    end
end
local ctx = {task = {
    now = function() return time end,
    wait_until = function(deadline) time = deadline end,
    with_resources = function(run) return run({}) end,
    events = events,
}}
-- Two tasks wake together, and the first runs `strike` with the second's handle.
local function rivals(scope, strike, cleanup, survived)
    local event, victim = newproxy(), nil
    scope.spawn(function() scope.wait(event) strike(victim) end)
    victim = scope.spawn(function() scope.wait(event, cleanup) survived() end)
    fire(event, 2)
end
local function quiet() end
"#;

fn run_with_events(source: &str) -> mlua::Result<()> {
    run_inline(&format!("{EVENT_HOST}{source}"))
}

#[test]
fn a_host_may_wait_while_a_task_is_cancelled() -> mlua::Result<()> {
    run_with_events(
        r#"
local disarm = events.disarm
local steps = {}
local function step(name) table.insert(steps, name) end
local function host_waits(...)
    disarm(...)
    assert(task.current_scope().wait(1) == 1)
    step("host")
end
events.disarm, events.pass = host_waits, host_waits
assert(task.scope(ctx, function(scope)
    local parked = scope.spawn(function() scope.wait(newproxy(), function() step("cleanup") end) end)
    assert(parked.cancel() and not parked.cancel())
    step("cancelled")
    rivals(scope, function(victim)
        assert(victim.cancel() and not victim.cancel())
        step("cancelled")
    end, function() step("cleanup") end, function() step("survived") end)
end) == "completed")
-- The second task ran on while `pass` waited, and ended before the cancel
-- could close it.
assert(table.concat(steps, " ") == "host cleanup cancelled survived host cancelled", table.concat(steps, " "))

-- A task that waits again in the meantime is cancelled where it is.
steps = {}
events.disarm = disarm
assert(task.scope(ctx, function(scope)
    rivals(scope, function(victim)
        assert(victim.cancel() and not victim.cancel())
        step("cancelled")
    end, quiet, function() step("survived") scope.wait(60) step("never") end)
end) == "completed")
assert(table.concat(steps, " ") == "survived host cancelled", table.concat(steps, " "))

-- A host that yields anything else ends the scope, as such a task does.
for name in {disarm = true, pass = true} do
    events.disarm, events.pass = disarm, quiet
    events[name] = function() coroutine.yield() end
    local ok, failure = pcall(task.scope, ctx, function(scope)
        if name == "disarm" then
            scope.spawn(function() scope.wait(newproxy()) end).cancel()
        else
            rivals(scope, function(victim) victim.cancel() end, nil, quiet)
        end
    end)
    assert(not ok and failure == "scheduled tasks must yield through scope.wait", tostring(failure))
    table.clear(waiting)
end
"#,
    )
}

#[test]
fn host_functions_that_must_not_yield_raise_where_they_try() -> mlua::Result<()> {
    run_with_events(
        r#"
local BOUNDARY = "attempt to yield across metamethod/C-call boundary"
local function refused(body)
    local ok, failure = pcall(task.scope, ctx, body)
    assert(not ok and string.find(tostring(failure), BOUNDARY, 1, true), tostring(failure))
end
local arm, now, disarm = events.arm, ctx.task.now, events.disarm
events.arm = function() coroutine.yield() end
refused(function(scope) scope.wait(newproxy()) end)
events.arm = arm

ctx.task.now = function() coroutine.yield() end
refused(function(scope) scope.wait() end)
refused(function(scope) scope.delay(1, quiet) end)
ctx.task.now = now

-- Looking `disarm` up runs a metamethod, which cannot yield either.
events.disarm = nil
setmetatable(events, {__index = function() coroutine.yield() end})
assert(task.scope(ctx, function(scope)
    local handle = scope.spawn(function() scope.wait(newproxy()) end)
    local ok, failure = pcall(handle.cancel)
    assert(not ok and string.find(tostring(failure), BOUNDARY, 1, true), tostring(failure))
    events.disarm = disarm
    assert(handle.cancel() and not handle.cancel())
end) == "completed")
"#,
    )
}

#[test]
fn a_cancel_that_the_host_refuses_leaves_the_task_as_it_was() -> mlua::Result<()> {
    run_with_events(
        r#"
local disarm = events.disarm
local steps = {}
local function step(name) table.insert(steps, name) end
events.pass = function() error("pass failed", 0) end
assert(task.scope(ctx, function(scope)
    rivals(scope, function(victim)
        for _ = 1, 2 do
            local ok, failure = pcall(victim.cancel)
            assert(not ok and failure == "pass failed", tostring(failure))
        end
    end, function() step("cleanup") end, function() step("survived") end)
end) == "completed")

events.disarm = function() error("disarm failed", 0) end
assert(task.scope(ctx, function(scope)
    local handle = scope.spawn(function() scope.wait(newproxy(), function() step("cleanup") end) end)
    local ok, failure = pcall(handle.cancel)
    assert(not ok and failure == "disarm failed", tostring(failure))
    events.disarm = disarm
    assert(handle.cancel() and not handle.cancel())
end) == "completed")
assert(table.concat(steps, " ") == "survived cleanup", table.concat(steps, " "))
"#,
    )
}

#[test]
fn only_the_task_module_reaches_the_scheduler_core() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("main.luau");
    std::fs::write(
        &script,
        "--!strict\n-- fino: script\nlocal core = require(\"@fino/task-core\")\nprint(core)\n",
    )?;
    let app = temp.path().join("app");
    for arguments in [
        vec![script.as_os_str()],
        vec!["check".as_ref(), script.as_os_str()],
        vec![
            "build".as_ref(),
            script.as_os_str(),
            "-o".as_ref(),
            app.as_os_str(),
        ],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(&arguments)
            .output()?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success(), "{arguments:?}: {text}");
        assert!(
            text.contains("unknown standard module \"@fino/task-core\""),
            "{arguments:?}: {text}"
        );
    }
    assert!(!app.exists());

    for module in [
        concat!(env!("CARGO_MANIFEST_DIR"), "/stdlib/task.luau"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/stdlib/task-channel.luau"),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(["check", module])
            .output()?;
        assert!(output.status.success(), "{output:?}");
    }
    Ok(())
}

#[test]
fn the_scheduler_core_is_safe_in_any_hands() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let collect: mlua::Function = lua.globals().get("collectgarbage")?;
    fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local _, collect = ...
local task = require("@fino/task")
-- A script can find the module's own `require`.
local core = getfenv(task.scope).require("@fino/task-core")
local clock = {now = function() return 0 end, wait_until = function() end}
local function refused(...)
    assert(not pcall(...))
end
local function quiet() end
refused(core.new)
refused(core.new, quiet, quiet, nil)
refused(core.new, 1, 2, 3)
local open = core.new(quiet, quiet, quiet)
refused(open)
refused(open, clock)
refused(open, clock, nil, nil, 7)
refused(function() local scope = open(nil, nil, nil, {}) scope.defer(quiet) end)

-- A scope outlives the `open` that made it.
local count = 0
do
    local lone = core.new(quiet, quiet, quiet)
    local scope, run, finish = lone(clock, nil, nil, {})
    lone = nil
    for _ = 1, 5 do
        collect("collect")
        for _ = 1, 200 do newproxy(true) end
    end
    for _ = 1, 100 do scope.spawn(function() count += 1 end) end
    refused(run)
    refused(run, function() end)
    assert(finish() == false and finish() == false)
end
assert(count == 100)

-- Its functions in every order, from inside and outside its tasks.
local modes: {(any, any, any, any) -> ()} = {
    function(_, _, finish) finish() end,
    function(scope, run) pcall(run, function() end) scope.wait() end,
    function(scope, run, finish) finish() pcall(run, 3) scope.wait() end,
    function(scope, _, finish) scope.delay(1, function() end) scope.defer(finish) scope.wait() end,
    function(_, _, finish, handles) finish() for _, handle in handles do handle.cancel() end end,
    function(scope, _, finish) coroutine.wrap(finish)() scope.wait(newproxy()) end,
}
local events = {
    arm = function() return false end,
    disarm = function() end,
    pass = function() end,
    wait = function() return 0 end,
}
for _, mode in modes do
    for _, host in {false, events} do
        for _, answer in {0, 1, -1, 0 / 0, 1e300, "one", {}} :: {any} do
            local fired = {1, 2, "x", 0 / 0, -1, 1e300}
            local scope, run, finish = open(clock, host or nil, {}, table.freeze(fired))
            local handles = {}
            local ok, waiting = pcall(run, function()
                for _ = 1, 3 do
                    table.insert(handles, scope.defer(function() scope.wait(newproxy()) end))
                end
                mode(scope, run, finish, handles)
                coroutine.wrap(collect)("collect")
            end)
            for _ = 1, 3 do
                if ok and waiting then ok, waiting = pcall(run, if answer == 1e300 then 1 else answer) end
            end
            for _, handle in handles do pcall(handle.cancel) end
            pcall(finish)
            collect("collect")
        end
    end
end
assert(task.scope({task = clock}, function(scope) scope.wait() end) == "completed")

-- What a channel gets, with any value and after the scope has closed.
local _, _, listeners = core.new(quiet, quiet, quiet)
for _, value in {1, {}, {wait = quiet}, {wait = print}, false} :: {any} do
    assert(table.pack(listeners(value)).n == 0)
end
for _, closes in {false, true} do
    local scope, run, finish = open(clock, nil, nil, {})
    local listen, rouse, rouse_all, waits = listeners(scope)
    local waiter: any = {}
    local function probe()
        for _, slot in {waiter.slot or 0, -1, 0 / 0, 1e300, 7} do
            for _, order in {waiter.order or 0, -1, 0 / 0, 1e300} do
                waits(slot, order)
                rouse(slot, order)
            end
        end
        rouse_all(waiter)
        rouse_all({slot = "x", order = {}, after = {slot = 1e300}})
        rouse_all(nil)
        refused(rouse)
        refused(waits, {}, 1)
    end
    local woken = 0
    pcall(run, function()
        refused(listen)
        refused(listen, {}, -1, quiet)
        refused(listen, {}, 1, nil)
        for _, limit in {false, 1e9} :: {any} do
            scope.spawn(function()
                listen(waiter, limit or nil, quiet)
                woken += 1
            end)
            if closes then finish() end
            probe()
            collect("collect")
        end
        if not closes then
            scope.spawn(function() listen(table.freeze({}), nil, quiet) end)
        end
    end)
    finish()
    probe()
    refused(listen, {}, nil, quiet)
    assert(woken == 0)
end
"#,
    )?
    .call::<()>((ctx, collect))
}
