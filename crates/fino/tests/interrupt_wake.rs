//! Interrupts and operation deadlines reach a script wherever it waits:
//! asleep in its event loop, parked in `accept`, busy in native code inside
//! a request handler, or writing to a TLS peer that reads nothing.
//!
//! The scripts run under the `fino` command, whose VM has frozen builtins
//! and sets its interrupt callback only when one is due. The listener they
//! use hands requests to Luau through the raw C API, and a module they
//! require is bound to the builtins while it loads, on whichever task asks.
#![cfg(unix)]

use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    InlineLanguage, InterruptHandle, Interrupted,
    mlua::{self, Lua},
};
use rustix::process::{Pid, Signal, kill_process};
use rustls::{ServerConnection, version};

#[path = "http_loopback/certificates.rs"]
mod certificates;
#[path = "support/loopback.rs"]
mod loopback;

const TIMEOUT: Duration = Duration::from_secs(20);

const HEADER: &str = r#"-- fino: script
--!native
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local ctx, args = host.arguments(...)
local limit = tonumber(args[2])
-- Run `body` plainly, or under an operation deadline when one was given.
local function bounded(body)
    if limit then
        return task.with_timeout(ctx, limit, body)
    end
    return body()
end
"#;

const SLEEP: &str = r#"
bounded(function()
    task.scope(ctx, function(scope)
        print("ready")
        scope.wait(600)
    end)
end)
"#;

const ACCEPT: &str = r#"
bounded(function()
    task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        print("ready")
        server.accept()
    end)
end)
"#;

// The deadline starts in the handler, once the peer's request has arrived.
const BUSY_HANDLER: &str = r#"
local function spin()
    local total = 0
    while true do
        total += 1
    end
end
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    print(server.url)
    local exchange = server.accept()
    assert(exchange.target == "/busy")
    print("ready")
    bounded(spin)
end)
"#;

const TLS_WRITE: &str = r#"
bounded(function()
    task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, "localhost", tonumber(args[1]), {tls = true})
        local payload = string.rep("0123456789abcdef", 4 * 1024 * 1024)
        print("ready")
        stream.write(payload)
        print("written")
    end)
end)
"#;

struct Script {
    _temp: tempfile::TempDir,
    child: Child,
    lines: mpsc::Receiver<String>,
    started: Instant,
}

impl Script {
    fn start(body: &str, port: u16, limit: Option<f64>, ca: Option<&str>) -> io::Result<Self> {
        Self::start_with(body, port, limit, ca, &[])
    }

    /// Start `body` beside the module files it requires.
    fn start_with(
        body: &str,
        port: u16,
        limit: Option<f64>,
        ca: Option<&str>,
        modules: &[(&str, &str)],
    ) -> io::Result<Self> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("waiting.luau");
        fs::write(&path, format!("{HEADER}{body}"))?;
        for (name, source) in modules {
            fs::write(temp.path().join(name), source)?;
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
        command.arg(&path).arg(port.to_string());
        if let Some(limit) = limit {
            command.arg(limit.to_string());
        }
        if let Some(ca) = ca {
            let roots = temp.path().join("roots.pem");
            fs::write(&roots, ca)?;
            command.env("FINO_TCP_CA_FILE", roots);
        }
        let started = Instant::now();
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            _temp: temp,
            child,
            lines,
            started,
        })
    }

    /// The script's next line of output. `None` once it has ended.
    fn line(&self) -> Option<String> {
        self.lines.recv_timeout(TIMEOUT).ok()
    }

    /// Wait for the script to end. Returns its exit code, what it wrote to
    /// standard error, and how long it ran. The code is `None` if it had to
    /// be killed.
    fn finish(mut self) -> io::Result<(Option<i32>, String, Duration)> {
        let waiting = Instant::now();
        let mut code = None;
        while waiting.elapsed() < TIMEOUT {
            if let Some(status) = self.child.try_wait()? {
                code = status.code();
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        let ran = self.started.elapsed();
        let _ = self.child.kill();
        let mut errors = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            stderr.read_to_string(&mut errors)?;
        }
        self.child.wait()?;
        Ok((code, errors, ran))
    }
}

/// A TLS server that completes the handshake and then reads nothing until
/// the returned sender is dropped.
fn stalled_tls_peer() -> io::Result<(u16, String, mpsc::Sender<()>)> {
    let certificates = certificates::Certificates::new("localhost", &version::TLS13);
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let config = certificates.server.clone();
    let (release, released) = mpsc::channel::<()>();
    thread::spawn(move || -> io::Result<()> {
        let mut socket = loopback::accept(&listener)?;
        socket.set_nonblocking(false)?;
        let mut session = ServerConnection::new(config).map_err(io::Error::other)?;
        session.complete_io(&mut socket)?;
        let _ = released.recv();
        Ok(())
    });
    Ok((port, certificates.root_pem, release))
}

/// Start `body` and bring it to the state it reports with `ready`. The
/// returned values keep its peer alive.
fn waiting(
    body: &str,
    limit: Option<f64>,
) -> io::Result<(Script, Option<TcpStream>, Option<mpsc::Sender<()>>)> {
    let (port, ca, release) = if body == TLS_WRITE {
        let (port, ca, release) = stalled_tls_peer()?;
        (port, Some(ca), Some(release))
    } else {
        (0, None, None)
    };
    let script = Script::start(body, port, limit, ca.as_deref())?;
    let mut client = None;
    if body == BUSY_HANDLER {
        let url = script.line().expect("the listener's URL");
        let addr = url.strip_prefix("http://").expect("a URL");
        let mut stream = TcpStream::connect(addr)?;
        stream.write_all(b"GET /busy HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
        client = Some(stream);
    }
    Ok((script, client, release))
}

const STATES: [(&str, &str); 4] = [
    ("asleep in scope.wait", SLEEP),
    ("parked in accept", ACCEPT),
    ("busy in a request handler", BUSY_HANDLER),
    ("writing to a stalled TLS peer", TLS_WRITE),
];

#[test]
fn sigint_ends_a_script_in_each_waiting_state() -> io::Result<()> {
    for (state, body) in STATES {
        let (script, _client, _release) = waiting(body, None)?;
        assert_eq!(script.line().as_deref(), Some("ready"), "{state}");
        // Let the script go from its report into the wait itself.
        thread::sleep(Duration::from_millis(150));
        let sent = Instant::now();
        kill_process(Pid::from_child(&script.child), Signal::INT)?;
        let (code, errors, _) = script.finish()?;
        let took = sent.elapsed();
        assert_eq!(code, Some(130), "{state}: {errors}");
        assert!(
            errors.contains("evaluation interrupted"),
            "{state}: {errors}"
        );
        assert!(took < Duration::from_secs(5), "{state}: exit took {took:?}");
    }
    Ok(())
}

#[test]
fn sigint_at_the_moment_a_script_falls_asleep_is_not_lost() -> io::Result<()> {
    // The signal lands before, during or just after the script's move from
    // its report into the wait. A lost request would leave it asleep.
    for (trial, delay) in [0, 1, 2, 3, 5, 8, 13, 21].into_iter().enumerate() {
        for body in [SLEEP, ACCEPT] {
            let (script, _client, _release) = waiting(body, None)?;
            assert_eq!(script.line().as_deref(), Some("ready"));
            thread::sleep(Duration::from_micros(delay * 100));
            kill_process(Pid::from_child(&script.child), Signal::INT)?;
            let (code, errors, _) = script.finish()?;
            assert_eq!(code, Some(130), "trial {trial}: {errors}");
        }
    }
    Ok(())
}

#[test]
fn an_operation_deadline_ends_a_script_in_each_waiting_state() -> io::Result<()> {
    for (state, body) in STATES {
        let (script, _client, _release) = waiting(body, Some(0.5))?;
        let (code, errors, ran) = script.finish()?;
        assert_eq!(code, Some(1), "{state}: {errors}");
        assert!(
            errors.contains("evaluation deadline exceeded"),
            "{state}: {errors}"
        );
        assert!(ran >= Duration::from_millis(500), "{state}: ran {ran:?}");
        assert!(ran < Duration::from_secs(10), "{state}: ran {ran:?}");
    }
    Ok(())
}

/// A listener under the `fino` command: frozen builtins, modules in their
/// own environments, and request tables built by the raw C API.
#[test]
fn the_listener_serves_requests_in_a_vm_with_frozen_builtins() -> io::Result<()> {
    let body = r#"
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    print(server.url)
    for round = 1, 3 do
        local exchange = server.accept()
        assert(table.isfrozen(exchange), "the exchange is read-only")
        assert(table.isfrozen(string) and table.isfrozen(table) and table.isfrozen(math))
        local changed = pcall(function()
            (string :: any).rep = nil
        end)
        local fields = {}
        for index, header in exchange.headers do
            fields[index] = `{string.lower(header.name)}={header.value}`
        end
        table.sort(fields)
        -- A handler may reuse a name the libraries hold.
        local math = {floor = function(value: number): number
            return math.floor(value) + round
        end}
        local writer = exchange.respond(200, {
            {name = "content-type", value = "text/plain"},
            {name = "x-round", value = tostring(round)},
        })
        local half = math.floor(#exchange.body / 2)
        writer.write(`{exchange.method} {exchange.target} {half} {table.concat(fields, ",")}`)
        writer.write(` frozen={not changed}`)
        writer.close()
    end
end)
"#;
    let script = Script::start(body, 0, None, None)?;
    let url = script.line().expect("the listener's URL");
    let mut stream = TcpStream::connect(url.strip_prefix("http://").expect("a URL"))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    for round in 1..=3 {
        let payload = "x".repeat(round * 10);
        write!(
            stream,
            "POST /round/{round} HTTP/1.1\r\nHost: localhost\r\nX-Probe: {round}\r\nContent-Length: {}\r\n\r\n{payload}",
            payload.len()
        )?;
        let mut length = None;
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line)?, 0, "the response ended early");
            let line = line.trim_end().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("content-length:") {
                length = value.trim().parse::<usize>().ok();
            }
            head.push(line);
        }
        assert_eq!(head[0], "http/1.1 200 ok", "{head:?}");
        assert!(head.contains(&format!("x-round: {round}")), "{head:?}");
        // The body is framed by its length or in chunks, as the listener chose.
        let text = match length {
            Some(length) => {
                let mut text = vec![0; length];
                reader.read_exact(&mut text)?;
                String::from_utf8(text).unwrap()
            }
            None => {
                let mut text = String::new();
                loop {
                    let mut size = String::new();
                    reader.read_line(&mut size)?;
                    let size = usize::from_str_radix(size.trim(), 16).unwrap();
                    let mut chunk = vec![0; size + 2];
                    reader.read_exact(&mut chunk)?;
                    if size == 0 {
                        break;
                    }
                    text.push_str(std::str::from_utf8(&chunk[..size]).unwrap());
                }
                text
            }
        };
        assert_eq!(
            text,
            format!(
                "POST /round/{round} {} content-length={},host=localhost,x-probe={round} frozen=true",
                round * 5 + round,
                round * 10
            )
        );
    }
    drop(stream);
    let (code, errors, _) = script.finish()?;
    assert_eq!(code, Some(0), "{errors}");
    Ok(())
}

/// A module is bound to the builtins while it loads, on the thread that
/// loads it. Here the first load of several modules happens on task
/// coroutines: inside a scope that a module runs while it is itself being
/// required, and inside request handlers. Each module must see the builtins,
/// its own globals and the script's globals, and leave them as they were.
#[test]
fn modules_load_on_task_coroutines_while_another_require_runs() -> io::Result<()> {
    let outer = r#"
local task = require("@fino/task")
local seen = {}
-- The script shares its context through the global table.
task.scope(shared_ctx, function(scope)
    scope.spawn(function()
        scope.wait(0.01)
        local first = require("./first")
        seen.first = first.label
        scope.wait()
        local json = require("@fino/json")
        seen.json = json.encode({whole = first.whole(7.9)})
    end)
    scope.spawn(function()
        scope.wait()
        local second = require("./second")
        seen.second = second.join({"x", "y"})
        scope.wait(0.02)
        seen.again = require("./first") == require("./first")
    end)
end)
loaded_outer = true
return seen
"#;
    let first = r#"
assert(shared_ctx ~= nil, "a script global is visible while a module loads")
return {
    label = string.rep("a", 3),
    whole = function(value: number): number
        return math.floor(value)
    end,
}
"#;
    let second = r#"
local huge = math.huge
return {
    join = function(parts: {string}): string
        assert(huge == math.huge)
        return table.concat(parts, "+")
    end,
}
"#;
    let handler = r#"
return function(target: string): string
    return `{string.upper(target)} {math.max(1, 2)} {table.pack(1, 2, 3).n}`
end
"#;
    let body = r#"
_G.shared_ctx = ctx
local outer = require("./outer")
assert(outer.first == "aaa" and outer.second == "x+y" and outer.again, "modules loaded in tasks")
assert(outer.json == '{"whole":7}', outer.json)
-- A module's own global stays in its environment.
assert(loaded_outer == nil and rawget(_G, "loaded_outer") == nil)
-- The global table is the script's again after every load.
assert(_G.math == math and _G.shared_ctx == ctx and type(require) == "function")
assert(coroutine.wrap(function()
    return math.floor(2.5) + #string.rep("b", 2)
end)() == 4)
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    print(server.url)
    for _ = 1, 2 do
        local exchange = server.accept()
        scope.spawn(function()
            -- The first of these loads `@fino/toml` and `./handler`.
            local toml = require("@fino/toml")
            local describe = require("./handler")
            local writer = exchange.respond(200)
            writer.write(describe(exchange.target) .. " " .. type(toml.decode))
            writer.close()
        end)
    end
end)
assert(_G.math == math and type(print) == "function")
"#;
    let script = Script::start_with(
        body,
        0,
        None,
        None,
        &[
            ("outer.luau", outer),
            ("first.luau", first),
            ("second.luau", second),
            ("handler.luau", handler),
        ],
    )?;
    let url = script.line().expect("the listener's URL");
    let addr = url.strip_prefix("http://").expect("a URL").to_owned();
    for target in ["/one", "/two"] {
        let mut stream = TcpStream::connect(&addr)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        let expected = format!("{} 2 3 function", target.to_uppercase());
        assert!(response.contains(&expected), "{response}");
    }
    let (code, errors, _) = script.finish()?;
    assert_eq!(code, Some(0), "{errors}");
    Ok(())
}

fn sleeper(lua: &Lua, interrupt: &InterruptHandle) -> mlua::Result<(mlua::Function, mlua::Table)> {
    let ctx = fino::standard_context(lua, interrupt.clone())?;
    let script = fino::load_inline(
        lua,
        InlineLanguage::Luau,
        r#"
local task = require("@fino/task")
local ctx, seconds, started = ...
task.scope(ctx, function(scope)
    if started then
        started()
    end
    scope.wait(seconds)
end)
"#,
    )?;
    Ok((script, ctx))
}

/// Two VMs sleep on two threads, each with its own handle and loop. A
/// request ends the sleep of its own VM and leaves the other asleep.
#[test]
fn a_request_wakes_only_the_loop_of_its_own_handle() {
    let (reports, ended) = mpsc::channel();
    let (announce, asleep) = mpsc::channel();
    let handles: Vec<InterruptHandle> = (0..2).map(|_| InterruptHandle::default()).collect();
    let threads: Vec<_> = handles
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, interrupt)| {
            let (reports, announce) = (reports.clone(), announce.clone());
            thread::spawn(move || {
                let lua = Lua::new();
                interrupt.install_vm_hook(&lua);
                let (script, ctx) = sleeper(&lua, &interrupt).unwrap();
                let started = lua
                    .create_function(move |_, ()| {
                        let _ = announce.send(());
                        Ok(())
                    })
                    .unwrap();
                let result = interrupt.run(|| script.call::<()>((ctx, 600, started)));
                let interrupted = result
                    .err()
                    .is_some_and(|error| error.downcast_ref::<Interrupted>().is_some());
                let _ = reports.send((index, interrupted));
            })
        })
        .collect();
    for _ in 0..2 {
        asleep.recv_timeout(TIMEOUT).expect("a scope that started");
    }
    thread::sleep(Duration::from_millis(100));
    assert!(handles[1].request());
    assert_eq!(ended.recv_timeout(TIMEOUT), Ok((1, true)));
    // The other VM was not woken into an error, and is still asleep.
    assert!(ended.recv_timeout(Duration::from_millis(300)).is_err());
    assert!(handles[0].request());
    assert_eq!(ended.recv_timeout(TIMEOUT), Ok((0, true)));
    for thread in threads {
        thread.join().unwrap();
    }
}

/// Every VM that sleeps takes descriptors for its handle and its clock. They
/// are returned when the VM and its handle go, so a host that makes many VMs
/// on one thread does not run out.
#[cfg(target_os = "linux")]
#[test]
fn vms_that_slept_return_their_wake_descriptors() -> mlua::Result<()> {
    let open = || fs::read_dir("/proc/self/fd").map(Iterator::count);
    let sleep_once = || -> mlua::Result<()> {
        let lua = Lua::new();
        let interrupt = InterruptHandle::default();
        interrupt.install_vm_hook(&lua);
        let (script, ctx) = sleeper(&lua, &interrupt)?;
        interrupt.run(|| script.call::<()>((ctx, 0.001)))
    };
    // The first VM makes the thread's loop, which stays.
    sleep_once()?;
    let before = open()?;
    for _ in 0..400 {
        sleep_once()?;
    }
    let after = open()?;
    // Other tests in this process open and close descriptors of their own.
    // Three kept per VM would be 1,200.
    assert!(
        after < before + 100,
        "{before} descriptors before and {after} after"
    );
    Ok(())
}

/// A child process started while a loop watches its handle inherits none of
/// the descriptors behind the watch.
#[cfg(target_os = "linux")]
#[test]
fn a_child_process_inherits_no_wake_descriptor() -> mlua::Result<()> {
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let (script, ctx) = sleeper(&lua, &interrupt)?;
    interrupt.run(|| script.call::<()>((ctx, 0.001)))?;
    let listing = Command::new("ls")
        .args(["-l", "/proc/self/fd"])
        .stdin(Stdio::null())
        .output()?;
    let listing = String::from_utf8_lossy(&listing.stdout);
    // The child's own descriptors are the null device, two pipes and the
    // directory it lists. The watch is made of sockets, and the loop of an
    // event queue and its waker.
    assert!(listing.contains("/dev/null"), "{listing}");
    assert!(
        !listing.contains("socket:") && !listing.contains("anon_inode:"),
        "the child holds {listing}"
    );
    Ok(())
}
