//! `task.channel`: hand-over, filters, limits, closing and cancellation.
use std::time::Duration;

use fino::{InlineLanguage, InterruptHandle, load_inline, mlua::Lua, standard_context};

/// Run a script with `ctx`, `task` and `scope` in reach. It has 20 seconds.
fn run(body: &str) {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = standard_context(&lua, interrupt.clone()).unwrap();
    let source = format!(
        "local ctx = ...\nlocal task = require(\"@fino/task\")\ntask.scope(ctx, function(scope)\n{body}\nend)\n"
    );
    let script = load_inline(&lua, InlineLanguage::Luau, &source).unwrap();
    let limit = std::time::Instant::now() + Duration::from_secs(20);
    interrupt
        .run_until(limit, || script.call::<()>(ctx))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn values_sent_before_the_first_next_arrive_in_order() {
    run(r#"
local channel = task.channel<<number | boolean>>(scope)
channel.send(1)
channel.send(false)
channel.send(3)
channel.close()
channel.close()
assert(channel.next() == 1)
assert(channel.next() == false)
assert(channel.next(5) == 3)
local value, reason = channel.next()
assert(value == nil and reason == "closed")
"#);
}

#[test]
fn a_filter_leaves_what_it_refuses_in_order() {
    run(r#"
local channel = task.channel<<number>>(scope)
for value = 1, 6 do
    channel.send(value)
end
local function even(value: number): boolean
    return value % 2 == 0
end
assert(channel.next(0, even) == 2)
assert(channel.next(0, even) == 4)
local value, reason = channel.next(0, function(value) return value > 6 end)
assert(value == nil and reason == "timeout")
assert(channel.next() == 1)
assert(channel.next() == 3)
assert(channel.next(0, even) == 6)
assert(channel.next() == 5)
assert(select(2, channel.next(0)) == "timeout")
channel.send(7)
channel.close()
value, reason = channel.next(nil, even)
assert(value == nil and reason == "closed")
assert(channel.next() == 7)
"#);
}

#[test]
fn a_waiting_task_wakes_for_a_value_the_filter_takes() {
    run(r#"
local channel = task.channel<<string>>(scope)
local looks = 0
scope.spawn(function()
    channel.send("noise")
    scope.wait(0.02)
    channel.send("noise")
    scope.wait(0.02)
    channel.send("exit")
end)
assert(channel.next(10, function(value)
    looks += 1
    return value == "exit"
end) == "exit")
-- Each value is offered to the filter once.
assert(looks == 3, looks)
"#);
}

#[test]
fn a_timeout_ends_the_wait_and_leaves_no_timer() {
    run(r#"
local channel = task.channel<<number>>(scope)
local start = ctx.task.now()
local value, reason = channel.next(0.05)
local waited = ctx.task.now() - start
assert(value == nil and reason == "timeout")
assert(waited >= 0.05 and waited < 5, waited)

-- Values that the filter refuses do not extend the limit.
local sender = scope.spawn(function()
    while true do
        channel.send(0)
        scope.wait(0.01)
    end
end)
start = ctx.task.now()
value, reason = channel.next(0.1, function(value) return value > 0 end)
assert(value == nil and reason == "timeout")
assert(ctx.task.now() - start < 5)
sender.cancel()
"#);
}

/// A timer that outlived its `next` would keep each of these scopes open for
/// an hour.
#[test]
fn a_scope_ends_when_its_waits_have_ended() {
    run(r#"
local function ends(body: (task.Scope, task.Channel<number>) -> ())
    task.scope(ctx, function(inner)
        body(inner, task.channel(inner))
    end)
end
ends(function(inner, channel)
    inner.defer(function() channel.send(1) end)
    assert(channel.next(3600) == 1)
end)
ends(function(inner, channel)
    inner.defer(function() channel.close() end)
    assert(select(2, channel.next(3600)) == "closed")
end)
ends(function(inner, channel)
    local waiting = inner.spawn(function() channel.next(3600) end)
    assert(waiting.cancel())
end)
ends(function(inner, channel)
    inner.defer(function() channel.send(1) end)
    local ok, message = pcall(channel.next, 3600, function(): boolean error("refused", 0) end)
    assert(not ok and message == "refused", message)
    assert(channel.next(0) == 1)
end)
ends(function(inner, channel)
    -- `next` cannot wait inside `with_timeout`, and raises before it starts.
    local ok, message = pcall(task.with_timeout, ctx, 10, function() channel.next(3600) end)
    assert(not ok and string.find(tostring(message), "yieldable", 1, true), message)
end)
"#);
}

#[test]
fn two_waiting_tasks_share_the_values() {
    run(r#"
local channel = task.channel<<number>>(scope)
local seen: {string} = {}
for _, name in {"a", "b"} do
    scope.spawn(function()
        while true do
            local value = channel.next(10)
            if value == nil then
                break
            end
            table.insert(seen, name .. value)
        end
    end)
end
channel.send(1)
scope.wait()
channel.send(2)
channel.send(3)
scope.wait(0.01)
channel.close()
scope.wait(0.01)
table.sort(seen, function(left, right) return string.sub(left, 2) < string.sub(right, 2) end)
assert(#seen == 3, table.concat(seen, " "))
for index, entry in seen do
    assert(string.sub(entry, 2) == tostring(index), entry)
end

-- Each task gets what its own filter takes.
local kinds = task.channel<<string>>(scope)
local found: {[string]: string} = {}
for _, kind in {"x", "y"} do
    scope.spawn(function()
        found[kind] = kinds.next(10, function(value) return string.sub(value, 1, 1) == kind end) :: string
    end)
end
kinds.send("y1")
kinds.send("x1")
scope.wait(0.01)
assert(found.x == "x1" and found.y == "y1")
"#);
}

#[test]
fn a_task_cancelled_after_a_send_leaves_the_value_for_another() {
    run(r#"
local channel = task.channel<<number>>(scope)
local first = scope.spawn(function()
    channel.next()
    error("a cancelled task got the value")
end)
local got: number? = nil
scope.spawn(function() got = channel.next() end)
channel.send(1)
assert(first.cancel())
scope.wait(0.01)
assert(got == 1)
"#);
}

#[test]
fn cancelling_the_scope_ends_a_wait() {
    run(r#"
local status = task.scope(ctx, function(inner)
    local channel = task.channel<<number>>(inner)
    inner.spawn(function()
        channel.next()
        error("the wait returned")
    end)
    inner.spawn(function()
        channel.next(3600)
        error("the wait returned")
    end)
    inner.delay(0.01, function() inner.cancel() end)
end)
assert(status == "cancelled")
"#);
}

#[test]
fn an_inner_scope_can_send_and_cannot_wait() {
    run(r#"
local channel = task.channel<<string>>(scope)
local got: string? = nil
scope.spawn(function() got = channel.next(10) end)
task.scope(ctx, function(inner)
    local ok, message = pcall(channel.next, 1)
    assert(not ok and string.find(tostring(message), "owned by this scope", 1, true), message)
    channel.send("from inside")
end)
scope.wait(0.01)
assert(got == "from inside")
"#);
}

#[test]
fn misuse_raises_at_the_caller() {
    run(r#"
local channel: any = task.channel(scope)
local function fails(expected: string, call: (...any) -> ...any, ...: any)
    local ok, message = pcall(call, ...)
    assert(not ok and string.find(tostring(message), expected, 1, true), message)
end
fails("a channel cannot carry nil", channel.send, nil)
for _, timeout in {-1, math.huge, 0 / 0} do
    fails("channel timeout must be finite and non-negative", channel.next, timeout)
end
channel.close()
fails("channel is closed", channel.send, 1)
"#);
}

/// A task that polled every 5 ms would take some 60 turns here.
#[test]
fn a_wait_sleeps_until_something_happens() {
    run(r#"
local waits = 0
local events = table.clone(ctx.task.events)
local wait = events.wait
events.wait = function(...)
    waits += 1
    return wait(...)
end
local clock = table.clone(ctx.task)
clock.events = events
task.scope({task = clock} :: any, function(inner)
    local channel = task.channel<<number>>(inner)
    assert(select(2, channel.next(0.3)) == "timeout")
end)
assert(waits <= 5, waits)
"#);
}

/// A host clock without `events` still works, on a 5 ms timer.
#[test]
fn a_clock_without_host_events_repeats_the_look() {
    run(r#"
local clock = table.clone(ctx.task)
clock.events = nil
task.scope({task = clock} :: any, function(inner)
    local channel = task.channel<<number>>(inner)
    inner.delay(0.02, function() channel.send(1) end)
    assert(channel.next(10) == 1)
    assert(select(2, channel.next(0.02)) == "timeout")
end)
"#);
}
