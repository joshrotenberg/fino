//! Tasks that wait for a socket, a pipe, a child or a timer are woken by the
//! event itself. A timed poll would show in the round trips measured here.
#![cfg(unix)]

#[cfg(target_os = "linux")]
use std::io::BufRead;
use std::time::{Duration, Instant};

use fino::{
    InlineLanguage, InterruptHandle,
    mlua::{self, Lua},
};

#[path = "support/cpu.rs"]
#[cfg(target_os = "linux")]
mod cpu;

/// A wait that looks every 5 ms never ends sooner than this. On a busy machine
/// some of the waits in a test take longer, and the quickest tenth do not.
const POLL: f64 = 0.0045;

/// Run a script that returns a time in seconds.
fn run(source: &str) -> mlua::Result<f64> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    fino::install_tcp(&lua, &ctx)?;
    let script = fino::load_inline(&lua, InlineLanguage::Luau, source)?;
    interrupt.run_until(Instant::now() + Duration::from_secs(120), || {
        script.call::<f64>(ctx)
    })
}

#[test]
fn tcp_round_trips_do_not_wait_for_a_poll_interval() -> mlua::Result<()> {
    // Each round trip parks the client and the server at least once.
    let quick = run(r#"
local tcp = require("@fino/tcp")
local task = require("@fino/task")
local ctx = ...
local trips = {}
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
        local before = os.clock()
        stream.write(message)
        assert(stream.read() == message)
        trips[index] = os.clock() - before
    end
    stream.shutdown_write()
    assert(stream.read() == nil)
end)
table.sort(trips)
return trips[#trips // 10]
"#)?;
    assert!(
        quick < POLL,
        "nine in ten TCP round trips took over {quick} s"
    );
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
return 0
"#)?;
    Ok(())
}

#[test]
fn child_pipes_do_not_wait_for_a_poll_interval() -> mlua::Result<()> {
    // The shell counts before each reply, which gives the script the time to
    // go to sleep first. Starting a program instead can take milliseconds.
    let quick = run(r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
local trips = {}
task.scope(ctx, function(scope)
    local echo = "while read -r line; do i=0; while [ $i -lt 500 ]; do i=$((i + 1)); done; echo \"$line\"; done"
    local child = process.spawn(ctx, scope, {"sh", "-c", echo})
    for index = 1, 300 do
        local message = `line {index}\n`
        local before = os.clock()
        child.write(message)
        local received = ""
        while #received < #message do
            received ..= assert(child.read_stdout())
        end
        assert(received == message)
        trips[index] = os.clock() - before
    end
    child.close_stdin()
    assert(child.read_stdout() == nil)
    assert(child.wait().success)
end)
table.sort(trips)
return trips[#trips // 10]
"#)?;
    assert!(
        quick < POLL,
        "nine in ten round trips through a pipe took over {quick} s"
    );
    Ok(())
}

// Other Unix systems poll for a child's exit.
#[cfg(target_os = "linux")]
#[test]
fn a_child_exit_does_not_wait_for_a_poll_interval() -> mlua::Result<()> {
    let quick = run(r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
local exits = {}
task.scope(ctx, function(scope)
    for index = 1, 100 do
        local ending = process.spawn(ctx, scope, {"sleep", "0"})
        local before = os.clock()
        assert(ending.wait().success)
        exits[index] = os.clock() - before
    end
end)
table.sort(exits)
return exits[#exits // 10]
"#)?;
    assert!(
        quick < POLL,
        "nine in ten waits for an exit took over {quick} s"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_scope_waiting_on_sockets_a_child_and_a_timer_uses_no_cpu() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    fino::install_tcp(&lua, &ctx)?;
    lua.globals().raw_set(
        "cpu",
        lua.create_function(|_, ()| Ok(cpu::ThreadClock::current().seconds()))?,
    )?;
    lua.globals().raw_set(
        "sleeps",
        lua.create_function(|_, ()| Ok(cpu::thread_sleeps() as f64))?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local tcp = require("@fino/tcp")
local task = require("@fino/task")
local ctx = ...
local used, slept, worked, late = 0, 0, 0, 0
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
    local before, sleepsBefore = cpu(), sleeps()
    for _ = 1, 20 do
        local elapsed = scope.wait(0.05)
        assert(elapsed >= 0.05, `a 50 ms timer fired after {elapsed} s`)
        late = math.max(late, elapsed - 0.05)
    end
    used = cpu() - before
    slept = sleeps() - sleepsBefore
    -- As long again, and all of it work.
    before = cpu()
    local stop = os.clock() + 1
    while os.clock() < stop do
    end
    worked = cpu() - before
    scope.cancel()
end)
return used, slept, worked, late
"#,
    )?;
    let (used, slept, worked, late): (f64, f64, f64, f64) = interrupt
        .run_until(Instant::now() + Duration::from_secs(60), || {
            script.call(ctx)
        })?;
    // The thread sleeps once or twice for each of the twenty timers. A look
    // every 5 ms would be two hundred sleeps, and a loop that never blocks
    // would use as much of the machine as the busy second did.
    assert!(slept <= 80.0, "one idle second held {slept} sleeps");
    assert!(
        used <= worked / 4.0,
        "one idle second used {used} s of CPU, a busy one {worked} s"
    );
    // Timers never fire early. How late they fire depends on the machine's
    // load, so the bound only rules out a lost wake-up, which nothing but
    // the deadline would end.
    assert!(late < 30.0, "a 50 ms timer fired {late} s late");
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
    print("asleep")
    scope.wait(600)
end)
"#,
    )?;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&script)
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    // However long the script takes to start, it only waits from here on.
    let mut line = String::new();
    let output = child.stdout.take().expect("a pipe");
    std::io::BufReader::new(output).read_line(&mut line)?;
    assert_eq!(line, "asleep\n");
    // How often the main thread has gone to sleep, from its start.
    let sleeps = |id: u32| -> std::io::Result<u64> {
        Ok(std::fs::read_to_string(format!("/proc/{id}/status"))?
            .lines()
            .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))
            .and_then(|count| count.trim().parse().ok())
            .unwrap_or(u64::MAX))
    };
    std::thread::sleep(Duration::from_millis(500));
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
    let result = interrupt.run_until(Instant::now() + Duration::from_secs(60), || {
        script.call::<()>((ctx, started))
    });
    let error = result.unwrap_err().to_string();
    assert!(error.contains("evaluation interrupted"), "{error}");
    let late = requested.join().unwrap().expect("a request").elapsed();
    assert!(late < Duration::from_secs(30), "noticed after {late:?}");
    Ok(())
}
