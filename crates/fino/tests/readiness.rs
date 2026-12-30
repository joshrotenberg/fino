//! Tasks that wait for a socket, a pipe, a child or a timer are woken by the
//! event itself. A timed poll would fail the round-trip budgets here.
#![cfg(unix)]

use std::time::{Duration, Instant};

use fino::{
    InlineLanguage, InterruptHandle,
    mlua::{self, Lua},
};

/// Seconds of CPU the calling thread has used.
#[cfg(target_os = "linux")]
fn thread_cpu() -> f64 {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap_or_default();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let ticks = |index: usize| {
        fields
            .get(index)
            .and_then(|field| field.parse::<f64>().ok())
    };
    (ticks(11).unwrap_or(0.0) + ticks(12).unwrap_or(0.0)) / 100.0
}

fn run(source: &str) -> mlua::Result<f64> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    fino::install_tcp(&lua, &ctx)?;
    let script = fino::load_inline(&lua, InlineLanguage::Luau, source)?;
    let started = Instant::now();
    interrupt.run_until(started + Duration::from_secs(30), || script.call::<()>(ctx))?;
    Ok(started.elapsed().as_secs_f64())
}

#[test]
fn tcp_round_trips_do_not_wait_for_a_poll_interval() -> mlua::Result<()> {
    // Each round trip parks the client and the server at least once. At one
    // 5 ms poll per park, 2,000 of them would take over ten seconds.
    let elapsed = run(r#"
local tcp = require("@fino/tcp")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    local listener = tcp.listen(ctx, scope)
    scope.spawn(function()
        local peer = listener.accept()
        while true do
            local data = peer.read()
            if data == nil then
                break
            end
            peer.write(data)
        end
        peer.close()
    end)
    local stream = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
    for index = 1, 2000 do
        local message = `ping {index}`
        stream.write(message)
        assert(stream.read() == message)
    end
    stream.shutdown_write()
    assert(stream.read() == nil)
end)
"#)?;
    assert!(elapsed < 5.0, "2,000 TCP round trips took {elapsed:.2} s");
    Ok(())
}

#[test]
fn child_pipes_and_exit_do_not_wait_for_a_poll_interval() -> mlua::Result<()> {
    let elapsed = run(r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"cat"})
    for index = 1, 1000 do
        local message = `line {index}\n`
        child.write(message)
        local received = ""
        while #received < #message do
            received ..= assert(child.read_stdout())
        end
        assert(received == message)
    end
    child.close_stdin()
    assert(child.read_stdout() == nil)
    assert(child.wait().success)
    for _ = 1, 100 do
        assert(process.spawn(ctx, scope, {"true"}).wait().success)
    end
end)
"#)?;
    assert!(elapsed < 5.0, "the pipe and exit waits took {elapsed:.2} s");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_scope_waiting_on_sockets_a_child_and_a_timer_uses_no_cpu() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    fino::install_tcp(&lua, &ctx)?;
    lua.globals()
        .raw_set("cpu", lua.create_function(|_, ()| Ok(thread_cpu()))?)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local tcp = require("@fino/tcp")
local task = require("@fino/task")
local ctx = ...
local used, late = 0, 0
task.scope(ctx, function(scope)
    local listener = tcp.listen(ctx, scope)
    local child = process.spawn(ctx, scope, {"sleep", "30"})
    -- Tasks blocked in accept, in a socket read, in a pipe read and in wait.
    scope.spawn(function()
        local peer = listener.accept()
        peer.read()
    end)
    local stream = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
    scope.spawn(function() stream.read() end)
    scope.spawn(function() listener.accept() end)
    scope.spawn(function() child.read_stdout() end)
    scope.spawn(function() child.wait() end)
    scope.wait(0.05)
    local before = cpu()
    for _ = 1, 20 do
        late = math.max(late, scope.wait(0.05) - 0.05)
    end
    used = cpu() - before
    scope.cancel()
end)
return used, late
"#,
    )?;
    let (used, late): (f64, f64) = interrupt
        .run_until(Instant::now() + Duration::from_secs(30), || {
            script.call(ctx)
        })?;
    assert!(used <= 0.05, "one idle second used {used} s of CPU");
    // A loaded machine can delay a wake-up, so allow far more than the usual
    // fraction of a millisecond. A coarse poll would still exceed this.
    assert!(late < 0.02, "a 50 ms timer fired {late} s late");
    Ok(())
}
