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
fn a_large_tcp_write_waits_for_a_slow_reader() -> mlua::Result<()> {
    // 16 MiB is several times what the loopback socket buffers hold, so the
    // writer has to wait for the reader more than once.
    run(r#"
local tcp = require("@fino/tcp")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    local listener = tcp.listen(ctx, scope)
    scope.spawn(function()
        local peer = listener.accept()
        scope.wait(0.5)
        local total = 0
        while true do
            local data = peer.read()
            if data == nil then
                break
            end
            total += #data
        end
        peer.write(tostring(total))
        peer.shutdown_write()
    end)
    local stream = tcp.connect(ctx, scope, "127.0.0.1", listener.address.port)
    local payload = string.rep("0123456789abcdef", 1024 * 1024)
    stream.write(payload)
    stream.shutdown_write()
    local reply = ""
    while true do
        local data = stream.read()
        if data == nil then
            break
        end
        reply ..= data
    end
    assert(reply == tostring(#payload), reply)
end)
"#)?;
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
        local elapsed = scope.wait(0.05)
        assert(elapsed >= 0.05, `a 50 ms timer fired after {elapsed} s`)
        late = math.max(late, elapsed - 0.05)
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
    // Timers never fire early. How late they fire depends on the machine's
    // load, so the bound only rules out a lost wake-up. The CPU bound above
    // is what shows that nothing polls.
    assert!(late < 1.0, "a 50 ms timer fired {late} s late");
    Ok(())
}

/// A script that sleeps is not woken to look for interrupts or events. The
/// script runs in its own process, so nothing else can wake its thread.
#[cfg(target_os = "linux")]
#[test]
fn a_sleeping_script_stays_asleep() -> std::io::Result<()> {
    let script = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("readiness-sleep.luau");
    std::fs::write(
        &script,
        r#"-- fino: script
local host = require("@fino/host")
local task = require("@fino/task")
local ctx = host.arguments(...)
task.scope(ctx, function(scope)
    scope.wait(30)
end)
"#,
    )?;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&script)
        .spawn()?;
    // How often the main thread has gone to sleep, from its start.
    let sleeps = |id: u32| -> std::io::Result<u64> {
        Ok(std::fs::read_to_string(format!("/proc/{id}/status"))?
            .lines()
            .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))
            .and_then(|count| count.trim().parse().ok())
            .unwrap_or(u64::MAX))
    };
    std::thread::sleep(Duration::from_millis(1500));
    let before = sleeps(child.id());
    std::thread::sleep(Duration::from_secs(2));
    let after = sleeps(child.id());
    child.kill()?;
    child.wait()?;
    let count = after? - before?;
    // A check every 50 ms would be 40 sleeps, and a 5 ms poll 400.
    assert!(count <= 4, "two idle seconds held {count} sleeps");
    Ok(())
}

#[test]
fn a_request_from_another_thread_ends_a_sleeping_scope_at_once() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx, started = ...
task.scope(ctx, function(scope)
    started()
    scope.wait(600)
end)
"#,
    )?;
    // The request is made while the scope sleeps with nothing else due. The
    // operation deadline fails the test if nothing wakes the scope.
    let (ready, waiting) = std::sync::mpsc::channel();
    let started = lua.create_function(move |_, ()| {
        let _ = ready.send(());
        Ok(())
    })?;
    let requester = interrupt.clone();
    let requested = std::thread::spawn(move || {
        // The script fails before it reports, if its own check fails.
        waiting.recv_timeout(Duration::from_secs(20)).ok()?;
        std::thread::sleep(Duration::from_millis(200));
        let at = Instant::now();
        assert!(requester.request());
        Some(at)
    });
    let result = interrupt.run_until(Instant::now() + Duration::from_secs(30), || {
        script.call::<()>((ctx, started))
    });
    let error = result.unwrap_err().to_string();
    assert!(error.contains("evaluation interrupted"), "{error}");
    let late = requested.join().unwrap().expect("a request").elapsed();
    assert!(late < Duration::from_secs(5), "noticed after {late:?}");
    Ok(())
}
