//! `task.channel`: hand-over, filters, limits, closing and cancellation.
use std::time::{Duration, Instant};

use fino::{InlineLanguage, InterruptHandle, load_inline, mlua::Lua, standard_context};

/// Run a script with `ctx`, `task` and a few helpers in reach. `fake` has a
/// clock that jumps to each deadline, so its times are exact and take no time.
fn run(body: &str) {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    // Deadlines also end code that never reads the clock.
    interrupt.install_vm_hook(&lua);
    let ctx = standard_context(&lua, interrupt.clone()).unwrap();
    let source = format!(
        r#"local ctx = ...
local task = require("@fino/task")
local time = 0
local fake: any = {{task = {{
    now = function() return time end,
    wait_until = function(deadline: number) time = math.max(time, deadline) end,
}}}}
local function fails(expected: string, call: (...any) -> ...any, ...: any)
    local ok, message = pcall(call, ...)
    assert(not ok and string.find(tostring(message), expected, 1, true), tostring(message))
end
{body}
"#
    );
    let script = load_inline(&lua, InlineLanguage::Luau, &source).unwrap();
    // A wait that never ends fails here.
    let limit = Instant::now() + Duration::from_secs(20);
    interrupt
        .run_until(limit, || script.call::<()>(ctx))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn values_sent_before_the_first_next_arrive_in_order() {
    run(r#"
task.scope(fake, function(scope)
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
end)
"#);
}

#[test]
fn a_filter_leaves_what_it_refuses_in_order() {
    run(r#"
task.scope(fake, function(scope)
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
    -- The newest one leaves, and the next one goes behind the rest.
    assert(channel.next(0, even) == 6)
    channel.send(7)
    assert(channel.next() == 5)
    channel.close()
    value, reason = channel.next(nil, even)
    assert(value == nil and reason == "closed")
    assert(channel.next() == 7)
    assert(select(2, channel.next(0)) == "closed")
end)
"#);
}

#[test]
fn a_waiting_task_continues_for_the_value_its_filter_takes() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<string>>(scope)
    local looks = 0
    scope.spawn(function()
        for _, value in {"noise", "noise", "exit", "late"} do
            channel.send(value)
            scope.wait(1)
        end
    end)
    assert(channel.next(10, function(value)
        looks += 1
        return value == "exit"
    end) == "exit")
    -- Each value is offered to the filter once.
    assert(looks == 3 and time == 2)
    assert(channel.next() == "noise")
end)
"#);
}

#[test]
fn a_timeout_ends_the_wait_on_time() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local value, reason = channel.next(3)
    assert(value == nil and reason == "timeout" and time == 3)

    -- Values that the filter refuses do not extend the limit.
    local sender = scope.spawn(function()
        while true do
            channel.send(0)
            scope.wait(1)
        end
    end)
    value, reason = channel.next(4.5, function(value) return value > 0 end)
    assert(value == nil and reason == "timeout" and time == 7.5)
    sender.cancel()

    -- A value that is sent when the time is up, before the task ran, counts.
    channel = task.channel(scope)
    scope.delay(2, function() channel.send(9) end)
    assert(channel.next(2) == 9 and time == 9.5)
    -- The wait that timed out takes nothing later.
    channel.next(1)
    channel.send(1)
    assert(channel.next(0) == 1)
end)
"#);
}

/// The scheduler takes host events only when it is idle or every 64 turns. A
/// channel does not wait for that.
#[test]
fn a_value_arrives_on_the_next_turn_beside_busy_tasks() {
    run(r#"
for _, context in {ctx, fake} do
    task.scope(context, function(scope)
        local channel = task.channel<<number>>(scope)
        local got: number? = nil
        scope.spawn(function() got = channel.next() end)
        channel.send(1)
        assert(got == nil)
        scope.wait()
        assert(got == 1)
    end)
end
"#);
}

#[test]
fn waiting_tasks_take_turns_and_get_what_their_filters_take() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local seen: {string} = {}
    for _, name in {"a", "b", "c"} do
        scope.spawn(function()
            while true do
                local value = channel.next()
                if value == nil then
                    break
                end
                table.insert(seen, name .. value)
            end
        end)
    end
    for value = 1, 6 do
        channel.send(value)
        scope.wait(1)
    end
    channel.close()
    assert(table.concat(seen, " ") == "a1 b2 c3 a4 b5 c6", table.concat(seen, " "))

    local kinds = task.channel<<string>>(scope)
    local found: {[string]: string?} = {}
    for _, kind in {"x", "y"} do
        scope.spawn(function()
            found[kind] = kinds.next(10, function(value) return string.sub(value, 1, 1) == kind end)
        end)
    end
    kinds.send("y1")
    kinds.send("x1")
    kinds.send("y2")
    scope.wait()
    assert(found.x == "x1" and found.y == "y1")
    assert(kinds.next(0) == "y2")
end)
"#);
}

#[test]
fn a_task_cancelled_with_a_value_in_hand_gives_it_back() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local function never()
        channel.next()
        error("a cancelled task got the value")
    end
    local first = scope.spawn(never)
    local got: number? = nil
    scope.spawn(function() got = channel.next() end)
    channel.send(1)
    assert(first.cancel())
    scope.wait()
    assert(got == 1)

    -- With nobody waiting it goes back to its place.
    first = scope.spawn(never)
    local second = scope.spawn(never)
    channel.send(2)
    channel.send(3)
    channel.send(4)
    second.cancel()
    first.cancel()
    assert(channel.next(0) == 2 and channel.next(0) == 3 and channel.next(0) == 4)

    -- One that is cancelled while it waits is forgotten.
    first = scope.spawn(never)
    first.cancel()
    channel.send(5)
    assert(channel.next(0) == 5)
end)
"#);
}

#[test]
fn cancelling_the_scope_ends_a_wait() {
    run(r#"
local status = task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    scope.spawn(function()
        channel.next()
        error("the wait returned")
    end)
    scope.spawn(function()
        channel.next(3600)
        error("the wait returned")
    end)
    channel.next(1)
    scope.cancel()
    channel.next()
    error("the wait returned")
end)
assert(status == "cancelled" and time == 1)
"#);
}

/// Something left behind by a wait would keep the scope open until its limit.
#[test]
fn a_scope_ends_when_its_waits_have_ended() {
    run(r#"
local function ends(body: (task.Scope, task.Channel<number>) -> ())
    task.scope(fake, function(scope)
        body(scope, task.channel(scope))
    end)
    assert(time == 0, time)
end
ends(function(scope, channel)
    scope.defer(function() channel.send(1) end)
    assert(channel.next(3600) == 1)
end)
ends(function(scope, channel)
    scope.defer(function() channel.close() end)
    assert(select(2, channel.next(3600)) == "closed")
end)
ends(function(scope, channel)
    local waiting = scope.spawn(function() channel.next(3600) end)
    assert(waiting.cancel())
end)
ends(function(scope, channel)
    -- The filter fails for the task that waits with it, not for the sender.
    scope.defer(function() channel.send(1) end)
    fails("refused", channel.next, 3600, function(): boolean error("refused") end)
    assert(channel.next(0) == 1)
end)
ends(function(scope, channel)
    -- A failure that does not come back does not end or extend the wait.
    local fresh = true
    scope.defer(function() scope.wait(1) channel.send(1) end)
    local value, reason = channel.next(3, function(): boolean
        if fresh then
            fresh = false
            error("only once")
        end
        return false
    end)
    assert(value == nil and reason == "timeout" and time == 3, time)
    assert(channel.next(0) == 1)
    time = 0
end)
ends(function(scope, channel)
    fails("inside task.with_timeout", task.with_timeout, ctx, 10, function() channel.next(3600) end)
end)
"#);
}

#[test]
fn a_filter_cannot_wait_or_use_its_channel() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local waits = {
        function() scope.wait(1) return true end,
        function() coroutine.yield() return true end,
    }
    for _, accept in waits do
        channel.send(1)
        assert(not pcall(channel.next, 5, accept))
        assert(channel.next(0) == 1)
        scope.defer(function() channel.send(2) end)
        assert(not pcall(channel.next, 5, accept))
        assert(channel.next(0) == 2)
    end
    for _, use in {
        function() channel.send(1) end,
        function() channel.next(0) end,
        function() channel.close() end,
    } do
        channel.send(1)
        fails("cannot use the same channel", channel.next, 5, use)
        assert(channel.next(0) == 1)
    end
    assert(time == 0)

    -- It can cancel a task, also the one it was called for.
    local waiting: task.Handle
    waiting = scope.spawn(function()
        channel.next(nil, function() return waiting.cancel() end)
        error("a cancelled task got the value")
    end)
    channel.send(1)
    assert(channel.next(0) == 1)
end)
"#);
}

#[test]
fn an_inner_scope_can_send_and_cannot_wait() {
    run(r#"
task.scope(ctx, function(scope)
    local channel = task.channel<<string>>(scope)
    local got: string? = nil
    scope.spawn(function() got = channel.next() end)
    task.scope(ctx, function(inner)
        fails("a task of the scope that the channel was made with", channel.next, 1)
        channel.send("from inside")
    end)
    scope.wait()
    assert(got == "from inside")
    fails("a task of the scope that the channel was made with", coroutine.wrap(function() channel.next() end))
    channel.send("still in order")
    assert(channel.next(0) == "still in order")
end)
"#);
}

/// Nothing could wake these tasks, so the scope reports it and does not hang.
#[test]
fn a_wait_that_nothing_can_end_is_an_error() {
    run(r#"
for _, context in {ctx, fake} do
    fails("nothing is left that can send to it", task.scope, context, function(scope)
        local channel = task.channel<<number>>(scope)
        scope.spawn(function()
            while channel.next() ~= nil do end
        end)
        channel.send(1)
    end)
end
"#);
}

#[test]
fn misuse_raises_at_the_caller() {
    run(r#"
task.scope(fake, function(scope)
    local channel: any = task.channel(scope)
    -- The message starts with the line of the call in this script.
    local function raises(expected: string, call: () -> ())
        local ok, message = pcall(call)
        assert(not ok and string.find(tostring(message), expected, 1, true), tostring(message))
        assert(not string.find(tostring(message), "@fino/", 1, true), tostring(message))
    end
    raises("a channel cannot carry nil", function() channel.send(nil) end)
    for _, timeout in {-1, math.huge, 0 / 0, "1"} :: {any} do
        raises("channel timeout must be a finite, non-negative number", function() channel.next(timeout) end)
    end
    raises("channel timeout", function() channel.next(function() return true end) end)
    raises("the second argument of channel.next must be a function", function() channel.next(1, 2) end)
    raises("must be the scope from task.scope", function() (task.channel :: any)(ctx) end)
    channel.close()
    raises("channel is closed", function() channel.send(1) end)
end)
"#);
}

/// One refused value at the head must not make each later call walk over the
/// values that are gone. Walking over them would take minutes here.
#[test]
fn values_that_were_taken_cost_nothing_later() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    channel.send(-1)
    for value = 1, 100000 do
        channel.send(value)
        assert(channel.next(0, function(value) return value > 0 end) == value)
    end
    assert(channel.next(0) == -1)
end)
"#);
}

/// Waiting does not turn the scheduler, on a clock with and without events.
#[test]
fn a_waiting_task_does_not_poll() {
    run(r#"
local sleeps = 0
local clock = table.clone(fake.task)
clock.wait_until = function(deadline: number)
    sleeps += 1
    time = math.max(time, deadline)
end
task.scope({task = clock} :: any, function(scope)
    local channel = task.channel<<number>>(scope)
    scope.delay(100, function() channel.send(1) end)
    assert(channel.next(1000) == 1)
end)
assert(sleeps == 1, sleeps)

local turns = 0
local events = table.clone(ctx.task.events)
events.wait = function(...)
    turns += 1
    return ctx.task.events.wait(...)
end
clock = table.clone(ctx.task)
clock.events = events
task.scope({task = clock} :: any, function(scope)
    local channel = task.channel<<number>>(scope)
    assert(select(2, channel.next(0.3)) == "timeout")
end)
-- Polling every 5 ms would take 60.
assert(turns < 30, turns)
"#);
}

/// A deadline of the sender can strike at any call inside `send`.
/// It must not lose a waiting task, and the channel stays usable.
#[test]
fn a_deadline_that_ends_the_sender_leaves_the_channel_whole() {
    run(r#"
for round = 1, 60 do
    task.scope(ctx, function(scope)
        local channel = task.channel<<number>>(scope)
        local waiting = 0
        for index = 1, 300 do
            scope.spawn(function()
                waiting += 1
                channel.next(nil, if index % 3 == 0 then function(value) return value > 50 end else nil)
                waiting -= 1
            end)
        end
        local ok, message = pcall(task.with_timeout, ctx, 0.0001 + round * 0.00001, function()
            for value = 1, math.huge do
                channel.send(value)
            end
        end)
        assert(not ok and string.find(tostring(message), "deadline exceeded", 1, true), tostring(message))
        scope.wait()
        channel.send(1000)
        channel.close()
        scope.wait()
        assert(waiting == 0, `{waiting} tasks were lost in round {round}`)
    end)
end
"#);
}

#[test]
fn a_channel_outlives_the_tasks_of_its_scope() {
    run(r#"
local channel: task.Channel<number>
local status = task.scope(fake, function(scope)
    channel = task.channel(scope)
    scope.spawn(function()
        channel.next()
        error("the wait returned")
    end)
    scope.spawn(function()
        scope.cancel()
        channel.next(1)
        error("the wait returned")
    end)
    channel.send(1)
end)
assert(status == "cancelled")
-- The value that a task had in hand is back, and nobody of that scope takes
-- another one.
channel.send(2)
assert(channel.next(0) == 1)
fails("cannot wait here", channel.next, 1, function() return false end)
local last = channel.next(0, function(value) return value == 2 end)
assert(last == 2)
channel.close()
"#);
}

#[test]
fn a_filter_that_cancels_a_task_can_take_the_value_it_held() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local holder = scope.spawn(function() channel.next() end)
    channel.send(1)
    channel.send(2)
    local value = channel.next(0, function(value)
        holder.cancel()
        return value == 1
    end)
    assert(value == 1)
    assert(channel.next(0) == 2)
end)
"#);
}

/// The same for a deadline that ends the task that cancels.
#[test]
fn a_deadline_that_ends_the_canceller_loses_no_value() {
    run(r#"
for round = 1, 60 do
    task.scope(ctx, function(scope)
        local channel = task.channel<<number>>(scope)
        local handles: {task.Handle} = {}
        for index = 1, 300 do
            handles[index] = scope.spawn(function() channel.next() end)
        end
        for value = 1, 150 do
            channel.send(value)
        end
        pcall(task.with_timeout, ctx, 0.00002 + round * 0.000002, function()
            for _, handle in handles do
                handle.cancel()
            end
        end)
        for _, handle in handles do
            handle.cancel()
        end
        -- Nobody waits now, so these stay.
        channel.send(151)
        for value = 1, 151 do
            local got = channel.next(0)
            assert(got == value, `round {round}: {got} in place of {value}`)
        end
    end)
end
"#);
}

/// A task whose wait never began takes no value and hides nobody behind it.
#[test]
fn a_wait_that_the_clock_refused_is_forgotten() {
    run(r#"
local refuse = false
local clock = table.clone(fake.task)
clock.now = function()
    if refuse then
        refuse = false
        error("interrupted")
    end
    return time
end
task.scope({task = clock} :: any, function(scope)
    local channel = task.channel<<number>>(scope)
    refuse = true
    fails("interrupted", scope.spawn, function() channel.next(5) end)
    channel.send(1)
    assert(channel.next(0) == 1)

    refuse = true
    fails("interrupted", scope.spawn, function() channel.next(5) end)
    local reason: string? = nil
    scope.spawn(function()
        local _, why = channel.next()
        reason = why
    end)
    channel.close()
    scope.wait()
    assert(reason == "closed")
end)
"#);
}

/// While a filter looks at one value, it cancels the task that holds another.
/// That value then goes to the same waiting task or to one behind it.
#[test]
fn a_waiting_task_gets_one_value_when_a_filter_cancels() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local holder = scope.spawn(function() channel.next() end)
    local got: {number} = {}
    scope.spawn(function()
        for _ = 1, 2 do
            local value = channel.next(1, function()
                holder.cancel()
                return true
            end)
            table.insert(got, value or 0)
        end
    end)
    channel.send(1)
    channel.send(2)
    scope.wait(0.5)
    assert(table.concat(got, " ") == "1 2", table.concat(got, " "))
end)

task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local holder = scope.spawn(function() channel.next() end)
    local first: task.Handle
    first = scope.spawn(function()
        channel.next(nil, function()
            first.cancel()
            holder.cancel()
            return true
        end)
    end)
    local got: {[string]: number?} = {}
    scope.spawn(function() got.second = channel.next() end)
    scope.spawn(function() got.third = channel.next() end)
    channel.send(1)
    channel.send(2)
    scope.wait()
    scope.wait()
    assert(got.second == 1 and got.third == 2)
end)
"#);
}

/// The value comes back from a cancelled receiver after `close`.
#[test]
fn a_closed_channel_gives_its_last_values_to_waiting_tasks() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local holder = scope.spawn(function() channel.next() end)
    local seen = {}
    scope.spawn(function()
        for _ = 1, 2 do
            local value, reason = channel.next()
            table.insert(seen, tostring(value or reason))
        end
    end)
    channel.send(1)
    channel.close()
    holder.cancel()
    scope.wait()
    assert(table.concat(seen, " ") == "1 closed", table.concat(seen, " "))
end)
"#);
}

/// A task that waits beside the cancelled one gets the value it held, also when
/// a deadline strikes in the task that cancels.
#[test]
fn a_deadline_that_ends_the_canceller_wakes_those_who_wait() {
    run(r#"
for round = 1, 3000 do
    task.scope(ctx, function(scope)
        local channel = task.channel<<number>>(scope)
        local got: {number} = {}
        local holder = scope.spawn(function() channel.next() end)
        channel.send(1)
        scope.spawn(function() table.insert(got, channel.next() or 0) end)
        scope.spawn(function() table.insert(got, channel.next(5, function(value) return value == 2 end) or 0) end)
        pcall(task.with_timeout, ctx, 0.000002 + round % 100 * 0.0000005, holder.cancel)
        holder.cancel()
        channel.send(2)
        scope.wait()
        scope.wait()
        assert(got[1] == 1 and got[2] == 2, `round {round}: {table.concat(got, " ")}`)
    end)
end
"#);
}

/// `close` either happens whole or not at all.
#[test]
fn a_deadline_that_ends_the_closer_leaves_no_task_behind() {
    run(r#"
for round = 1, 3000 do
    task.scope(ctx, function(scope)
        local channel = task.channel<<number>>(scope)
        local reasons: {string} = {}
        for _ = 1, 3 do
            scope.spawn(function() table.insert(reasons, select(2, channel.next()) or "") end)
        end
        pcall(task.with_timeout, ctx, 0.000002 + round % 100 * 0.0000005, channel.close)
        local open = pcall(channel.send, 1)
        scope.wait()
        scope.wait()
        assert(#reasons == if open then 1 else 3, `round {round}: {table.concat(reasons, " ")}`)
        channel.close()
        scope.wait()
        assert(#reasons == 3)
    end)
end
"#);
}

/// What a cancelled task held goes to the others in the order they began to
/// wait, before newer values and before a task that asks later.
#[test]
fn a_cancelled_receiver_costs_nobody_their_turn() {
    run(r#"
local function two(value: number)
    return value == 2
end
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local got: {string} = {}
    local function wait(name: string, accept: ((number) -> boolean)?): task.Handle
        return scope.spawn(function()
            table.insert(got, `{name}:{channel.next(5, accept)}`)
        end)
    end
    local holder = wait("holder")
    channel.send(1)
    wait("a", two)
    local next = wait("b")
    holder.cancel()
    -- `a` is awake to hand 1 out. It has not run yet.
    next.cancel()
    wait("c")
    channel.send(2)
    wait("d", two)
    channel.send(2)
    scope.wait(6)
    table.sort(got)
    assert(table.concat(got, " ") == "a:2 c:1 d:2", table.concat(got, " "))
end)

-- The task that woke up to hand a value out is cancelled too.
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local holder = scope.spawn(function() channel.next() end)
    channel.send(1)
    local first = scope.spawn(function() channel.next(nil, two) end)
    local got: number? = nil
    scope.spawn(function() got = channel.next() end)
    holder.cancel()
    first.cancel()
    scope.wait()
    scope.wait()
    assert(got == 1)
end)
"#);
}

/// A task that wakes up for nothing goes on waiting until its first deadline.
#[test]
fn a_wake_up_for_nothing_does_not_move_the_deadline() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    channel.send(0)
    local ended: {number} = {}
    for _, limit in {0.11, 0.3, 0.7} do
        scope.spawn(function()
            local _, reason = channel.next(limit, function() return false end)
            assert(reason == "timeout" and time == limit, `{time} for {limit}`)
            table.insert(ended, limit)
        end)
    end
    for value = 1, 70 do
        local holder = scope.spawn(function() channel.next() end)
        channel.send(value)
        holder.cancel()
        scope.wait(0.01)
    end
    scope.wait(1)
    assert(#ended == 3)
end)
"#);
}

/// A deadline ends a task that hands out what cancelled tasks held. The others
/// go on with it.
#[test]
fn a_deadline_that_ends_the_hand_out_leaves_nobody_behind() {
    run(r#"
for round = 1, 2000 do
    task.scope(ctx, function(scope)
        local channel = task.channel<<number>>(scope)
        local handles: {task.Handle} = {}
        for index = 1, 4 do
            handles[index] = scope.spawn(function() channel.next() end)
        end
        for value = 1, 4 do
            channel.send(value)
        end
        local got: {number} = {}
        for index = 1, 4 do
            scope.spawn(function() got[index] = channel.next() or 0 end)
        end
        for _, handle in handles do
            handle.cancel()
        end
        pcall(task.with_timeout, ctx, 0.000002 + round % 100 * 0.0000005, channel.next, 0, function() return false end)
        for _ = 1, 6 do
            scope.wait()
        end
        assert(table.concat(got, " ") == "1 2 3 4", `round {round}: {table.concat(got, " ")}`)
    end)
end
"#);
}

/// A filter that is asked about a freed value frees an older one.
#[test]
fn freed_values_go_out_in_order() {
    run(r#"
task.scope(fake, function(scope)
    local channel = task.channel<<number>>(scope)
    local first = scope.spawn(function() channel.next() end)
    local second = scope.spawn(function() channel.next() end)
    channel.send(1)
    channel.send(2)
    local got: {number} = {}
    scope.spawn(function()
        got[1] = channel.next(nil, function()
            first.cancel()
            return true
        end) or 0
    end)
    scope.spawn(function() got[2] = channel.next() or 0 end)
    second.cancel()
    -- Hands 2 out before `first` has run.
    channel.next(0, function() return false end)
    scope.wait()
    scope.wait()
    assert(got[1] == 1 and got[2] == 2, table.concat(got, " "))
end)
"#);
}
